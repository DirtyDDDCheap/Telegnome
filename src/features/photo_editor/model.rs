//! What was done to a picture, kept so that every part of it can still be changed. All places and
//! lengths are pixels of the picked picture, before it is turned, mirrored and cropped.

use std::f64::consts::FRAC_PI_2;
use std::sync::Arc;

use relm4::gtk::cairo::Matrix;
use relm4::gtk::gdk;

use super::adjust::Look;
use super::pixels::Pixels;
use crate::components::crop::Crop;

pub type Point = (f64, f64);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edit {
    pub crop: Option<Crop>,
    pub strokes: Vec<Arc<Stroke>>,
    pub marks: Vec<Mark>,
    pub look: Look,
}

impl Edit {
    pub fn is_painted(&self) -> bool {
        !self.strokes.is_empty() || !self.marks.is_empty() || self.look != Look::default()
    }

    /// Telegram offers the sets of these to who sees the photo.
    pub fn sticker_files(&self) -> Vec<i32> {
        let stickers = self.marks.iter().filter_map(|mark| match &mark.kind {
            Kind::Sticker(sticker) => sticker.file,
            _ => None,
        });
        let mut files: Vec<i32> = stickers.collect();
        files.sort_unstable();
        files.dedup();
        files
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pen {
    Line,
    Arrow,
    Marker,
    Neon,
    Blur,
    Eraser,
}

impl Pen {
    pub const ALL: [Pen; 6] = [
        Pen::Line,
        Pen::Arrow,
        Pen::Marker,
        Pen::Neon,
        Pen::Blur,
        Pen::Eraser,
    ];

    pub fn has_color(self) -> bool {
        !matches!(self, Pen::Blur | Pen::Eraser)
    }

    /// The thinnest and the thickest line on a picture with this long side.
    pub fn widths(self, long: f64) -> (f64, f64) {
        match self {
            Pen::Marker => (long * 0.01, long * 0.09),
            _ => (long * 0.002, long * 0.07),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub pen: Pen,
    pub points: Vec<Point>,
    pub width: f64,
    pub color: gdk::RGBA,
}

/// Something that lies on the picture and can be moved.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub id: u32,
    pub kind: Kind,
    pub center: Point,
    /// Clockwise, in radians.
    pub angle: f64,
    pub is_mirrored: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Text(Text),
    Sticker(Sticker),
    Shape(Shape),
    Arrow(Arrow),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Text {
    pub text: String,
    pub family: String,
    pub size: f64,
    pub style: TextStyle,
    pub align: Align,
    pub color: gdk::RGBA,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextStyle {
    #[default]
    Plain,
    /// On a box of its color.
    Filled,
    /// On a translucent light or dark box.
    Soft,
}

impl TextStyle {
    pub fn next(self) -> Self {
        match self {
            Self::Plain => Self::Filled,
            Self::Filled => Self::Soft,
            Self::Soft => Self::Plain,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    Left,
    #[default]
    Center,
    Right,
}

impl Align {
    pub fn next(self) -> Self {
        match self {
            Self::Left => Self::Center,
            Self::Center => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Sticker {
    pub picture: Arc<Pixels>,
    /// Emoji have none.
    pub file: Option<i32>,
    pub width: f64,
    pub height: f64,
}

impl PartialEq for Sticker {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.picture, &other.picture)
            && (self.width, self.height) == (other.width, other.height)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Form {
    Rectangle,
    Ellipse,
    Star,
    /// The tip of its tail, from the middle.
    Bubble(Point),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub form: Form,
    pub is_filled: bool,
    pub color: gdk::RGBA,
    pub line: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arrow {
    /// None is a line, two point both ways.
    pub heads: u8,
    pub color: gdk::RGBA,
    pub line: f64,
    /// From the mark's center.
    pub start: Point,
    pub end: Point,
    /// How far the middle is off the straight line, in parts of its length.
    pub bend: f64,
}

impl Arrow {
    pub fn middle(&self) -> Point {
        let (dx, dy) = (self.end.0 - self.start.0, self.end.1 - self.start.1);
        (
            f64::midpoint(self.start.0, self.end.0) - dy * self.bend,
            f64::midpoint(self.start.1, self.end.1) + dx * self.bend,
        )
    }

    /// Puts the middle as near to `at` as an even curve can.
    pub fn bend_to(&mut self, at: Point) {
        let (dx, dy) = (self.end.0 - self.start.0, self.end.1 - self.start.1);
        let length = (dx * dx + dy * dy).max(1.0);
        let off = (
            at.0 - f64::midpoint(self.start.0, self.end.0),
            at.1 - f64::midpoint(self.start.1, self.end.1),
        );
        self.bend = (off.1 * dx - off.0 * dy) / length;
    }

    /// The control point of the curve through the middle.
    pub fn control(&self) -> Point {
        let middle = self.middle();
        (
            2.0 * middle.0 - f64::midpoint(self.start.0, self.end.0),
            2.0 * middle.1 - f64::midpoint(self.start.1, self.end.1),
        )
    }
}

impl Mark {
    /// From the mark's own space, where its center is the origin, to the picture.
    pub fn matrix(&self) -> Matrix {
        let mut matrix = Matrix::identity();
        matrix.translate(self.center.0, self.center.1);
        matrix.rotate(self.angle);
        if self.is_mirrored {
            matrix.scale(-1.0, 1.0);
        }
        matrix
    }

    /// Lies straight on the cropped picture, however the picture was turned.
    pub fn upright(id: u32, kind: Kind, center: Point, crop: Crop) -> Self {
        Self {
            id,
            kind,
            center,
            angle: -f64::from(crop.turns) * FRAC_PI_2,
            is_mirrored: crop.is_mirrored,
        }
    }

    pub fn color(&self) -> Option<gdk::RGBA> {
        match &self.kind {
            Kind::Text(text) => Some(text.color),
            Kind::Shape(shape) => Some(shape.color),
            Kind::Arrow(arrow) => Some(arrow.color),
            Kind::Sticker(_) => None,
        }
    }

    pub fn set_color(&mut self, color: gdk::RGBA) {
        match &mut self.kind {
            Kind::Text(text) => text.color = color,
            Kind::Shape(shape) => shape.color = color,
            Kind::Arrow(arrow) => arrow.color = color,
            Kind::Sticker(_) => {}
        }
    }

    /// What the size slider changes, and its limits on a picture with this long side.
    pub fn sizes(&self, long: f64) -> (f64, (f64, f64)) {
        match &self.kind {
            Kind::Text(text) => (text.size, (long * 0.015, long * 0.25)),
            Kind::Sticker(sticker) => {
                (sticker.width.max(sticker.height), (long * 0.03, long * 1.2))
            }
            Kind::Shape(shape) => (shape.line, (long * 0.002, long * 0.05)),
            Kind::Arrow(arrow) => (arrow.line, (long * 0.002, long * 0.05)),
        }
    }

    pub fn set_size(&mut self, size: f64) {
        match &mut self.kind {
            Kind::Text(text) => text.size = size,
            Kind::Sticker(sticker) => {
                let by = size / sticker.width.max(sticker.height);
                sticker.width *= by;
                sticker.height *= by;
            }
            Kind::Shape(shape) => shape.line = size,
            Kind::Arrow(arrow) => arrow.line = size,
        }
    }

    /// Makes all of it larger or smaller.
    pub fn scale(&mut self, by: f64) {
        match &mut self.kind {
            Kind::Text(text) => text.size *= by,
            Kind::Sticker(sticker) => {
                sticker.width *= by;
                sticker.height *= by;
            }
            Kind::Shape(shape) => {
                shape.width *= by;
                shape.height *= by;
                if let Form::Bubble(tip) = &mut shape.form {
                    *tip = (tip.0 * by, tip.1 * by);
                }
            }
            Kind::Arrow(arrow) => {
                for point in [&mut arrow.start, &mut arrow.end] {
                    *point = (point.0 * by, point.1 * by);
                }
            }
        }
    }
}

/// From the picked picture to the cropped one, in pixels of the first.
pub fn crop_matrix(size: Point, crop: Crop) -> Matrix {
    let shown = turned_size(size, crop);
    let mut matrix = Matrix::identity();
    // Whole pixels, or cropping alone would soften the picture.
    let start = (crop.frame.x * shown.0, crop.frame.y * shown.0);
    matrix.translate(-start.0.round(), -start.1.round());
    matrix.translate(shown.0 / 2.0, shown.1 / 2.0);
    if crop.is_mirrored {
        matrix.scale(-1.0, 1.0);
    }
    matrix.rotate(f64::from(crop.turns) * FRAC_PI_2);
    matrix.translate(-size.0 / 2.0, -size.1 / 2.0);
    matrix
}

pub fn cropped_size(size: Point, crop: Crop) -> Point {
    let width = turned_size(size, crop).0;
    (crop.frame.width * width, crop.frame.height * width)
}

/// The crop that leaves the picture whole.
pub fn whole(size: Point) -> Crop {
    let mut crop = Crop::default();
    crop.frame.width = 1.0;
    crop.frame.height = size.1 / size.0;
    crop
}

fn turned_size(size: Point, crop: Crop) -> Point {
    if crop.turns % 2 == 1 {
        (size.1, size.0)
    } else {
        size
    }
}

pub fn inverse(matrix: Matrix) -> Matrix {
    // Only a scale of zero has none, and nothing here gets that small.
    matrix.try_invert().unwrap_or_else(|_| Matrix::identity())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: Point = (400.0, 300.0);

    fn near(a: Point, b: Point) {
        assert!(
            (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6,
            "{a:?} {b:?}"
        );
    }

    #[test]
    fn a_turn_brings_the_bottom_left_corner_to_the_top_left() {
        let mut crop = whole((SIZE.1, SIZE.0));
        crop.turns = 1;
        let matrix = crop_matrix(SIZE, crop);
        near(matrix.transform_point(0.0, 300.0), (0.0, 0.0));
        near(cropped_size(SIZE, crop), (300.0, 400.0));
        crop.is_mirrored = true;
        let matrix = crop_matrix(SIZE, crop);
        near(matrix.transform_point(0.0, 300.0), (300.0, 0.0));
    }

    #[test]
    fn a_new_mark_is_upright_whatever_the_crop() {
        let color = gdk::RGBA::WHITE;
        for turns in 0..4 {
            for is_mirrored in [false, true] {
                let mut crop = whole(SIZE);
                (crop.turns, crop.is_mirrored) = (turns, is_mirrored);
                let arrow = Arrow {
                    heads: 1,
                    color,
                    line: 1.0,
                    start: (0.0, 0.0),
                    end: (1.0, 0.0),
                    bend: 0.0,
                };
                let mark = Mark::upright(1, Kind::Arrow(arrow), (10.0, 10.0), crop);
                let to_shown = Matrix::multiply(&mark.matrix(), &crop_matrix(SIZE, crop));
                near(to_shown.transform_distance(1.0, 0.0), (1.0, 0.0));
                near(to_shown.transform_distance(0.0, 1.0), (0.0, 1.0));
            }
        }
    }

    #[test]
    fn an_arrow_bends_to_where_its_middle_is_dragged() {
        let mut arrow = Arrow {
            heads: 1,
            color: gdk::RGBA::WHITE,
            line: 1.0,
            start: (-50.0, 0.0),
            end: (50.0, 0.0),
            bend: 0.0,
        };
        arrow.bend_to((0.0, 30.0));
        near(arrow.middle(), (0.0, 30.0));
        near(arrow.control(), (0.0, 60.0));
    }
}
