//! The edited picture and what can be done to it, without widgets.

use std::sync::Arc;
use std::time::{Duration, Instant};

use relm4::gtk::cairo::{Context, Error, Format, ImageSurface, Matrix, Operator};
use relm4::gtk::gdk;

use super::handles::{self, Handle};
use super::model::{
    Arrow, Edit, Form, Kind, Mark, Pen, Point, Shape, Stroke, Text, crop_matrix, cropped_size,
    inverse, whole,
};
use super::pixels::Pixels;
use super::{adjust, paint};
use crate::components::crop::Crop;

/// Around the picture in the widget.
const MARGIN: f64 = 16.0;
pub const ZOOM_MAX: f64 = 4.0;
/// Changes of the same thing within this time are undone together.
const SAME_CHANGE: Duration = Duration::from_millis(900);
/// Nearer to the middle than this, in pixels of the screen, a dragged mark goes there.
const SNAP: f64 = 7.0;
const UNDO_MAX: usize = 100;

/// What a press beside all marks does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Draw,
    Text,
    Select,
}

/// A pen's color, and its size from 0 to 1.
#[derive(Clone, Copy, Debug)]
pub struct PenStyle {
    pub color: gdk::RGBA,
    pub level: f64,
}

#[derive(Clone, Debug, Default)]
pub enum Drag {
    #[default]
    None,
    Stroke(Stroke),
    Move {
        original: Mark,
        was_selected: bool,
        is_moved: bool,
    },
    Handle(Handle, Mark),
}

/// Where the picture is: `matrix` leads from the picked picture to the widget.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub matrix: Matrix,
    pub scale: f64,
    /// The top left corner and the size of the cropped picture in the widget.
    pub area: (Point, Point),
}

pub struct State {
    pub edit: Edit,
    /// Of the picked picture.
    pub size: Point,
    /// A copy that is large enough for the screen, as it was picked.
    pub picked: Arc<Pixels>,
    /// The same after the adjustments.
    pub adjusted: Arc<Pixels>,
    /// The adjustments in it, which lag behind those of `edit`.
    pub look: adjust::Look,
    pub picture: gdk::Texture,
    blurred: Option<ImageSurface>,
    /// The finished strokes.
    layer: Option<ImageSurface>,
    /// With the stroke that is being drawn; `None` when it has to be made again.
    layer_texture: Option<gdk::Texture>,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
    last_change: Option<(&'static str, Instant)>,
    pub selected: Option<u32>,
    pub is_typing: bool,
    next_id: u32,
    pub tool: Tool,
    pub pen: Pen,
    pub pens: [PenStyle; Pen::ALL.len()],
    /// What a new text looks like. Its size is a level from 0 to 1.
    pub text: Text,
    pub drag: Drag,
    pub zoom: f64,
    pub pan: Point,
    /// Whether the dragged mark is in the middle, across and down.
    pub snapped: (bool, bool),
}

impl State {
    pub fn new(
        picked: Pixels,
        size: Point,
        edit: Edit,
        pens: [PenStyle; 6],
        pen: Pen,
        text: Text,
    ) -> Self {
        let picked = Arc::new(picked);
        let next_id = edit.marks.iter().map(|mark| mark.id).max().unwrap_or(0) + 1;
        Self {
            size,
            picture: picked.texture(),
            blurred: paint::blurred(&picked),
            adjusted: picked.clone(),
            look: adjust::Look::default(),
            picked,
            layer: None,
            layer_texture: None,
            undo: Vec::new(),
            redo: Vec::new(),
            last_change: None,
            selected: None,
            is_typing: false,
            next_id,
            tool: Tool::default(),
            pen,
            pens,
            text,
            drag: Drag::None,
            zoom: 1.0,
            pan: (0.0, 0.0),
            snapped: (false, false),
            edit,
        }
    }

    pub fn crop(&self) -> Crop {
        self.edit.crop.unwrap_or_else(|| whole(self.size))
    }

    /// The long side of what is left of the picture: sizes are parts of it.
    pub fn long(&self) -> f64 {
        let (width, height) = cropped_size(self.size, self.crop());
        width.max(height)
    }

    pub fn place(&self, widget: Point) -> Place {
        let size = cropped_size(self.size, self.crop());
        let room = |side: f64| (side - 2.0 * MARGIN).max(1.0);
        let scale = (room(widget.0) / size.0).min(room(widget.1) / size.1) * self.zoom;
        let shown = (size.0 * scale, size.1 * scale);
        let start = (
            (widget.0 - shown.0) / 2.0 + self.pan.0,
            (widget.1 - shown.1) / 2.0 + self.pan.1,
        );
        let mut to_widget = Matrix::identity();
        to_widget.translate(start.0, start.1);
        to_widget.scale(scale, scale);
        Place {
            matrix: Matrix::multiply(&crop_matrix(self.size, self.crop()), &to_widget),
            scale,
            area: (start, shown),
        }
    }

    /// Zooms so that the picture stays put at `at`.
    pub fn zoom_to(&mut self, zoom: f64, at: Point, widget: Point) {
        let before = self.place(widget);
        let zoom = zoom.clamp(1.0, ZOOM_MAX);
        let by = zoom / self.zoom;
        let middle = (
            before.area.0.0 + before.area.1.0 / 2.0,
            before.area.0.1 + before.area.1.1 / 2.0,
        );
        let moved = |at: f64, middle: f64| (at - middle) * (1.0 - by);
        self.pan.0 += moved(at.0, middle.0);
        self.pan.1 += moved(at.1, middle.1);
        self.zoom = zoom;
        self.limit_pan(widget);
    }

    pub fn limit_pan(&mut self, widget: Point) {
        let shown = self.place(widget).area.1;
        let most = |shown: f64, room: f64| ((shown - room) / 2.0 + MARGIN).max(0.0);
        let (x, y) = (most(shown.0, widget.0), most(shown.1, widget.1));
        let limit = |pan: f64, most: f64, shown: f64, room: f64| {
            if shown + 2.0 * MARGIN <= room + 0.5 {
                0.0
            } else {
                pan.clamp(-most, most)
            }
        };
        self.pan = (
            limit(self.pan.0, x, shown.0, widget.0),
            limit(self.pan.1, y, shown.1, widget.1),
        );
    }

    // Changes

    /// Before a change. Changes with the same name that follow at once are one step.
    pub fn record(&mut self, change: &'static str) {
        let now = Instant::now();
        let is_same = self
            .last_change
            .is_some_and(|(last, at)| last == change && now - at < SAME_CHANGE);
        self.last_change = Some((change, now));
        if is_same && !change.is_empty() {
            return;
        }
        self.redo.clear();
        self.undo.push(self.edit.clone());
        if self.undo.len() > UNDO_MAX {
            self.undo.remove(0);
        }
    }

    pub fn undo_steps(&self) -> usize {
        self.undo.len()
    }

    /// Drops the steps since `steps` when they led back to where they began.
    pub fn forget_unchanged(&mut self, steps: usize) {
        if self.undo.get(steps) == Some(&self.edit) {
            self.undo.truncate(steps);
            self.last_change = None;
        }
    }

    pub fn drop_empty_texts(&mut self) {
        let is_empty =
            |mark: &Mark| matches!(&mark.kind, Kind::Text(text) if text.text.trim().is_empty());
        if self.selected_mark().is_some_and(is_empty) {
            self.deselect();
        }
        self.edit.marks.retain(|mark| !is_empty(mark));
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Returns whether the adjustments changed.
    pub fn step(&mut self, is_undo: bool) -> bool {
        let from = if is_undo {
            &mut self.undo
        } else {
            &mut self.redo
        };
        let Some(mut edit) = from.pop() else {
            return false;
        };
        // The crop has a reset of its own.
        edit.crop = self.edit.crop;
        let old = std::mem::replace(&mut self.edit, edit);
        let is_look_changed = old.look != self.edit.look;
        if is_undo {
            self.redo.push(old);
        } else {
            self.undo.push(old);
        }
        self.last_change = None;
        self.deselect();
        self.forget_layer();
        is_look_changed
    }

    pub fn clear(&mut self) {
        self.record("");
        self.edit.strokes.clear();
        self.edit.marks.clear();
        self.deselect();
        self.forget_layer();
    }

    pub fn set_adjusted(&mut self, adjusted: Pixels, look: adjust::Look) {
        self.look = look;
        self.picture = adjusted.texture();
        self.blurred = paint::blurred(&adjusted);
        self.adjusted = Arc::new(adjusted);
        self.forget_layer();
    }

    pub fn selected_mark(&self) -> Option<&Mark> {
        let id = self.selected?;
        self.edit.marks.iter().find(|mark| mark.id == id)
    }

    pub fn selected_mark_mut(&mut self) -> Option<&mut Mark> {
        let id = self.selected?;
        self.edit.marks.iter_mut().find(|mark| mark.id == id)
    }

    pub fn deselect(&mut self) {
        self.selected = None;
        self.is_typing = false;
    }

    /// Puts a new mark on the picture and selects it.
    pub fn add(&mut self, kind: Kind, at: Point) {
        self.record("");
        let mark = Mark::upright(self.next_id, kind, at, self.crop());
        self.selected = Some(mark.id);
        self.next_id += 1;
        self.edit.marks.push(mark);
    }

    /// The middle of what is seen of the picture.
    pub fn middle(&self, widget: Point) -> Point {
        let place = self.place(widget);
        inverse(place.matrix).transform_point(widget.0 / 2.0, widget.1 / 2.0)
    }

    pub fn new_shape(&self, form: Form) -> Kind {
        let side = self.long() * 0.25;
        let (width, height) = match form {
            Form::Bubble(_) => (side * 1.5, side * 0.8),
            _ => (side, side),
        };
        let form = match form {
            Form::Bubble(_) => Form::Bubble((-width * 0.35, height * 0.95)),
            other => other,
        };
        Kind::Shape(Shape {
            form,
            is_filled: false,
            color: self.color(),
            line: self.long() * 0.008,
            width,
            height,
        })
    }

    pub fn new_arrow(&self) -> Kind {
        let half = self.long() * 0.15;
        Kind::Arrow(Arrow {
            heads: 1,
            color: self.color(),
            line: self.long() * 0.01,
            start: (-half, 0.0),
            end: (half, 0.0),
            bend: 0.0,
        })
    }

    pub fn new_text(&self) -> Kind {
        let long = self.long();
        let (least, most) = (long * 0.015, long * 0.25);
        Kind::Text(Text {
            size: least + (most - least) * self.text.size,
            color: self.color(),
            text: String::new(),
            ..self.text.clone()
        })
    }

    pub fn duplicate(&mut self) {
        let Some(mut copy) = self.selected_mark().cloned() else {
            return;
        };
        self.record("");
        let off = self.long() * 0.04;
        let mut turn = Mark::upright(0, copy.kind.clone(), (0.0, 0.0), self.crop()).matrix();
        turn.translate(off, off);
        let off = turn.transform_point(0.0, 0.0);
        copy.id = self.next_id;
        copy.center = (copy.center.0 + off.0, copy.center.1 + off.1);
        self.next_id += 1;
        self.selected = Some(copy.id);
        self.edit.marks.push(copy);
    }

    pub fn delete(&mut self) {
        if let Some(id) = self.selected {
            self.record("");
            self.edit.marks.retain(|mark| mark.id != id);
            self.deselect();
        }
    }

    /// Across, as the picture is seen.
    pub fn flip(&mut self) {
        self.record("");
        if let Some(mark) = self.selected_mark_mut() {
            mark.is_mirrored = !mark.is_mirrored;
            mark.angle = -mark.angle;
        }
    }

    /// Another look of the same thing: a box behind a text, a shape filled or not, an arrow with
    /// more or fewer heads.
    pub fn next_style(&mut self) {
        if self.selected.is_none() {
            self.text.style = self.text.style.next();
            return;
        }
        self.record("");
        let Some(mark) = self.selected_mark_mut() else {
            return;
        };
        match &mut mark.kind {
            Kind::Text(text) => {
                text.style = text.style.next();
                self.text.style = text.style;
            }
            Kind::Shape(shape) => shape.is_filled = !shape.is_filled,
            Kind::Arrow(arrow) => arrow.heads = (arrow.heads + 1) % 3,
            Kind::Sticker(_) => {}
        }
    }

    /// The selected text, else what a new one looks like.
    pub fn current_text(&self) -> &Text {
        match self.selected_mark().map(|mark| &mark.kind) {
            Some(Kind::Text(text)) => text,
            _ => &self.text,
        }
    }

    pub fn next_align(&mut self) {
        let align = self.current_text().align.next();
        self.text.align = align;
        self.change_text(|text| text.align = align);
    }

    pub fn set_family(&mut self, family: &str) {
        family.clone_into(&mut self.text.family);
        self.change_text(|text| family.clone_into(&mut text.family));
    }

    fn change_text(&mut self, change: impl FnOnce(&mut Text)) {
        let is_text = |mark: &Mark| matches!(mark.kind, Kind::Text(_));
        if self.selected_mark().is_some_and(is_text) {
            self.record("");
            if let Some(Kind::Text(text)) = self.selected_mark_mut().map(|mark| &mut mark.kind) {
                change(text);
            }
        }
    }

    pub fn raise(&mut self) {
        let Some(id) = self.selected else { return };
        self.record("");
        let marks = &mut self.edit.marks;
        if let Some(index) = marks.iter().position(|mark| mark.id == id) {
            let mark = marks.remove(index);
            marks.push(mark);
        }
    }

    /// Selects the next or the previous mark, for the keyboard.
    pub fn select_next(&mut self, is_back: bool) {
        let marks = &self.edit.marks;
        let count = marks.len();
        if count == 0 {
            return;
        }
        let now = marks.iter().position(|mark| Some(mark.id) == self.selected);
        let next = match (now, is_back) {
            (None, true) => count - 1,
            (None, false) => 0,
            (Some(at), true) => (at + count - 1) % count,
            (Some(at), false) => (at + 1) % count,
        };
        self.selected = Some(marks[next].id);
        self.is_typing = false;
    }

    /// The selected mark's, else the pen's.
    pub fn color(&self) -> gdk::RGBA {
        let selected = self.selected_mark().and_then(Mark::color);
        selected.unwrap_or_else(|| {
            let pen = if self.pen.has_color() {
                self.pen
            } else {
                Pen::Line
            };
            self.pens[pen as usize].color
        })
    }

    pub fn set_color(&mut self, color: gdk::RGBA) {
        if self
            .selected_mark()
            .is_some_and(|mark| mark.color().is_some())
        {
            self.record("color");
            if let Some(mark) = self.selected_mark_mut() {
                mark.set_color(color);
            }
        }
        if self.pen.has_color() {
            self.pens[self.pen as usize].color = color;
        } else {
            self.pens[Pen::Line as usize].color = color;
        }
    }

    /// From 0 to 1.
    pub fn level(&self) -> f64 {
        match self.selected_mark() {
            Some(mark) => {
                let (size, (least, most)) = mark.sizes(self.long());
                ((size - least) / (most - least)).clamp(0.0, 1.0)
            }
            None if self.tool == Tool::Text => self.text.size,
            None => self.pens[self.pen as usize].level,
        }
    }

    pub fn set_level(&mut self, level: f64) {
        let long = self.long();
        if self.selected.is_some() {
            self.record("size");
            if let Some(mark) = self.selected_mark_mut() {
                let (_, (least, most)) = mark.sizes(long);
                mark.set_size(least + (most - least) * level);
            }
        }
        match (self.selected_mark().map(|mark| &mark.kind), self.tool) {
            (Some(Kind::Text(_)), _) | (None, Tool::Text) => self.text.size = level,
            (None, _) => self.pens[self.pen as usize].level = level,
            _ => {}
        }
    }

    // Pointer

    pub fn mark_at(&self, at: Point, place: &Place) -> Option<&Mark> {
        // Small ones stay easy to hit.
        let slack = 6.0 / place.scale;
        let mut marks = self.edit.marks.iter().rev();
        marks.find(|mark| handles::is_on(mark, at, slack))
    }

    /// Finer when zoomed in.
    pub fn stroke_width(&self) -> f64 {
        let (least, most) = self.pen.widths(self.long());
        (least + (most - least) * self.pens[self.pen as usize].level) / self.zoom
    }

    /// `at` is on the picked picture.
    pub fn begin_stroke(&mut self, at: Point) {
        let style = self.pens[self.pen as usize];
        let width = self.stroke_width();
        self.drag = Drag::Stroke(Stroke {
            pen: self.pen,
            points: vec![at],
            width,
            color: style.color,
        });
        self.layer_texture = None;
    }

    pub fn extend_stroke(&mut self, to: Point, place: &Place) {
        if let Drag::Stroke(stroke) = &mut self.drag {
            let last = stroke.points[stroke.points.len() - 1];
            if (to.0 - last.0).hypot(to.1 - last.1) * place.scale >= 2.0 {
                stroke.points.push(to);
                self.layer_texture = None;
            }
        }
    }

    pub fn drop_stroke(&mut self) {
        if matches!(self.drag, Drag::Stroke(_)) {
            self.drag = Drag::None;
            self.layer_texture = None;
        }
    }

    pub fn end_stroke(&mut self) {
        if let Drag::Stroke(stroke) = std::mem::take(&mut self.drag) {
            self.record("");
            if let Some(layer) = &self.layer {
                let _ = self.paint_on(layer, &stroke);
            }
            self.edit.strokes.push(Arc::new(stroke));
            self.layer_texture = None;
        }
    }

    /// The pen covers the whole picture, when it is held in one place.
    pub fn fill(&mut self) -> bool {
        let far = self.size.0.hypot(self.size.1) * 3.0;
        let Drag::Stroke(stroke) = &mut self.drag else {
            return false;
        };
        if stroke.points.len() > 1 {
            return false;
        }
        stroke.width = far;
        if matches!(stroke.pen, Pen::Arrow | Pen::Neon) {
            stroke.pen = Pen::Line;
        }
        self.end_stroke();
        true
    }

    pub fn drag_mark(&mut self, from: Point, to: Point, place: &Place) {
        let by = (to.0 - from.0, to.1 - from.1);
        match self.drag.clone() {
            Drag::Move {
                original,
                is_moved,
                was_selected,
            } => {
                if !is_moved && by.0.hypot(by.1) * place.scale < 3.0 {
                    return;
                }
                if !is_moved {
                    self.record("");
                    self.drag = Drag::Move {
                        original: original.clone(),
                        was_selected,
                        is_moved: true,
                    };
                }
                let center = (original.center.0 + by.0, original.center.1 + by.1);
                let center = self.snap(center, place);
                if let Some(mark) = self.selected_mark_mut() {
                    mark.center = center;
                }
            }
            Drag::Handle(handle, original) => {
                let changed = handles::dragged(handle, &original, from, to);
                if let Some(mark) = self.selected_mark_mut() {
                    *mark = changed;
                }
            }
            Drag::None | Drag::Stroke(_) => {}
        }
    }

    /// To the middle lines of the cropped picture.
    fn snap(&mut self, center: Point, place: &Place) -> Point {
        let mut at = place.matrix.transform_point(center.0, center.1);
        let (start, size) = place.area;
        let middle = (start.0 + size.0 / 2.0, start.1 + size.1 / 2.0);
        self.snapped = (
            (at.0 - middle.0).abs() < SNAP,
            (at.1 - middle.1).abs() < SNAP,
        );
        if self.snapped.0 {
            at.0 = middle.0;
        }
        if self.snapped.1 {
            at.1 = middle.1;
        }
        inverse(place.matrix).transform_point(at.0, at.1)
    }

    // The strokes' layer

    fn forget_layer(&mut self) {
        self.layer = None;
        self.layer_texture = None;
    }

    pub fn layer(&mut self) -> Option<gdk::Texture> {
        let is_empty = self.edit.strokes.is_empty() && !matches!(self.drag, Drag::Stroke(_));
        if is_empty {
            return None;
        }
        if self.layer_texture.is_none() {
            self.layer_texture = self.draw_layer().ok().flatten();
        }
        self.layer_texture.clone()
    }

    fn new_surface(&self) -> Result<ImageSurface, Error> {
        let (width, height) = (self.picked.width as i32, self.picked.height as i32);
        ImageSurface::create(Format::ARgb32, width, height)
    }

    fn draw_layer(&mut self) -> Result<Option<gdk::Texture>, Error> {
        if self.layer.is_none() {
            let layer = self.new_surface()?;
            for stroke in &self.edit.strokes {
                self.paint_on(&layer, stroke)?;
            }
            self.layer = Some(layer);
        }
        let shown = self.new_surface()?;
        if let Some(layer) = &self.layer {
            let cr = Context::new(&shown)?;
            cr.set_source_surface(layer, 0.0, 0.0)?;
            cr.set_operator(Operator::Source);
            cr.paint()?;
        }
        if let Drag::Stroke(stroke) = &self.drag {
            self.paint_on(&shown, stroke)?;
        }
        Ok(Pixels::of_surface(shown).map(|pixels| pixels.texture()))
    }

    fn paint_on(&self, surface: &ImageSurface, stroke: &Stroke) -> Result<(), Error> {
        let cr = Context::new(surface)?;
        let scale = self.picked.width as f64 / self.size.0;
        cr.scale(scale, scale);
        paint::stroke(&cr, stroke, self.blurred.as_ref(), self.size)
    }

    /// The color of the picture and its strokes at a point.
    pub fn color_at(&mut self, at: Point) -> gdk::RGBA {
        let scale = self.picked.width as f64 / self.size.0;
        let (x, y) = (at.0 * scale, at.1 * scale);
        let under = self.adjusted.color_at(x, y);
        let _ = self.layer();
        let Some(layer) = self.layer.as_ref().and_then(Pixels::of_shared) else {
            return under;
        };
        let (over, alpha) = (layer.color_at(x, y), layer.alpha_at(x, y));
        let mixed = |over: f32, under: f32| over * alpha + under * (1.0 - alpha);
        gdk::RGBA::new(
            mixed(over.red(), under.red()),
            mixed(over.green(), under.green()),
            mixed(over.blue(), under.blue()),
            1.0,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::super::model::{Align, TextStyle};
    use super::*;

    const WIDGET: Point = (432.0, 232.0);

    fn state() -> State {
        let picture = Pixels {
            width: 40,
            height: 20,
            data: vec![255; 40 * 20 * 4],
        };
        let style = PenStyle {
            color: gdk::RGBA::RED,
            level: 0.5,
        };
        let text = Text {
            text: String::new(),
            family: "Sans".into(),
            size: 0.3,
            style: TextStyle::Plain,
            align: Align::Center,
            color: gdk::RGBA::RED,
        };
        State::new(
            picture,
            (400.0, 200.0),
            Edit::default(),
            [style; 6],
            Pen::Line,
            text,
        )
    }

    #[test]
    fn a_stroke_can_be_undone_and_redone() {
        let mut state = state();
        let place = state.place(WIDGET);
        state.begin_stroke((10.0, 10.0));
        state.extend_stroke((300.0, 100.0), &place);
        state.end_stroke();
        assert_eq!(state.edit.strokes.len(), 1);
        state.step(true);
        assert!(state.edit.strokes.is_empty() && state.can_redo());
        state.step(false);
        assert_eq!(state.edit.strokes[0].points.len(), 2);
    }

    #[test]
    fn the_steps_of_a_slider_are_undone_together() {
        let mut state = state();
        state.add(state.new_shape(Form::Star), (200.0, 100.0));
        let before = state.edit.clone();
        for level in [0.2, 0.4, 0.6] {
            state.set_level(level);
        }
        state.step(true);
        assert_eq!(state.edit, before);
    }

    #[test]
    fn a_mark_snaps_to_the_middle() {
        let mut state = state();
        state.add(state.new_shape(Form::Star), (100.0, 100.0));
        let place = state.place(WIDGET);
        assert!((place.scale - 1.0).abs() < 1e-9);
        state.drag = Drag::Move {
            original: state.selected_mark().unwrap().clone(),
            was_selected: true,
            is_moved: false,
        };
        state.drag_mark((100.0, 100.0), (197.0, 130.0), &place);
        let center = state.selected_mark().unwrap().center;
        assert!((center.0 - 200.0).abs() < 1e-6 && (center.1 - 130.0).abs() < 1e-6);
    }

    #[test]
    fn zooming_keeps_the_place_under_the_pointer() {
        let mut state = state();
        let at = (120.0, 90.0);
        let under = |state: &State| inverse(state.place(WIDGET).matrix).transform_point(at.0, at.1);
        let before = under(&state);
        state.zoom_to(2.0, at, WIDGET);
        let after = under(&state);
        assert!((before.0 - after.0).abs() < 1e-6 && (before.1 - after.1).abs() < 1e-6);
    }
}
