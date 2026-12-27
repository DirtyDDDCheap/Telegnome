//! Writes the edited picture in its full size. Blocks.

use std::path::{Path, PathBuf};

use relm4::gtk::cairo::{Context, Error, Format, ImageSurface};

use super::adjust;
use super::model::{Edit, Point, crop_matrix, cropped_size, whole};
use super::paint;
use super::pixels::Pixels;
use crate::components::crop;
use crate::libs::paths;

const JPEG_QUALITY: &str = "95";

pub fn save(source: &Path, edit: &Edit) -> Option<PathBuf> {
    let picture = Pixels::read(source, None)?;
    let size = (picture.width as f64, picture.height as f64);
    let picture = render(&picture, size, edit)?.into_pixbuf()?;
    let (kind, extension, options): (_, _, &[(&str, &str)]) = if picture.has_alpha() {
        ("png", "png", &[])
    } else {
        ("jpeg", "jpg", &[("quality", JPEG_QUALITY)])
    };
    let path = paths::new_cache_file(crop::DIRECTORY, extension).ok()?;
    picture.savev(&path, kind, options).ok()?;
    Some(path)
}

/// `picture` may be a smaller copy of the picked one, whose size is `size`.
pub fn render(picture: &Pixels, size: Point, edit: &Edit) -> Option<Pixels> {
    let scale = picture.width as f64 / size.0;
    let crop = edit.crop.unwrap_or_else(|| whole(size));
    let picture = adjust::apply(picture, &edit.look);
    let layer = strokes_layer(&picture, size, edit).ok()?;

    let (width, height) = cropped_size(size, crop);
    let side = |side: f64| ((side * scale).round() as i32).max(1);
    let surface = ImageSurface::create(Format::ARgb32, side(width), side(height)).ok()?;
    let cr = Context::new(&surface).ok()?;
    cr.scale(scale, scale);
    cr.transform(crop_matrix(size, crop));
    let is_done = (|| {
        cr.save()?;
        cr.scale(1.0 / scale, 1.0 / scale);
        for layer in [picture.into_surface(), layer].into_iter().flatten() {
            cr.set_source_surface(&layer, 0.0, 0.0)?;
            cr.paint()?;
        }
        cr.restore()?;
        edit.marks
            .iter()
            .try_for_each(|mark| paint::mark(&cr, mark, false))
    })();
    is_done.ok()?;
    drop(cr);
    Pixels::of_surface(surface)
}

/// On a layer of their own, so that the eraser leaves the picture alone.
fn strokes_layer(
    picture: &Pixels,
    size: Point,
    edit: &Edit,
) -> Result<Option<ImageSurface>, Error> {
    if edit.strokes.is_empty() {
        return Ok(None);
    }
    let blurred = paint::blurred(picture);
    let surface =
        ImageSurface::create(Format::ARgb32, picture.width as i32, picture.height as i32)?;
    let cr = Context::new(&surface)?;
    let scale = picture.width as f64 / size.0;
    cr.scale(scale, scale);
    for stroke in &edit.strokes {
        paint::stroke(&cr, stroke, blurred.as_ref(), size)?;
    }
    drop(cr);
    Ok(Some(surface))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::super::model::{Form, Kind, Mark, Pen, Shape, Stroke};
    use super::*;
    use relm4::gtk::gdk;

    fn white(width: usize, height: usize) -> Pixels {
        Pixels {
            width,
            height,
            data: vec![255; width * height * 4],
        }
    }

    fn line(pen: Pen, color: gdk::RGBA) -> Arc<Stroke> {
        Arc::new(Stroke {
            pen,
            points: vec![(0.0, 20.0), (40.0, 20.0), (80.0, 20.0)],
            width: 10.0,
            color,
        })
    }

    #[test]
    fn the_eraser_takes_strokes_but_not_the_picture() {
        let mut edit = Edit {
            strokes: vec![line(Pen::Line, gdk::RGBA::RED)],
            ..Edit::default()
        };
        let drawn = render(&white(80, 40), (80.0, 40.0), &edit).unwrap();
        assert_eq!(drawn.color_at(40.0, 20.0), gdk::RGBA::RED);
        assert_eq!(drawn.color_at(40.0, 5.0), gdk::RGBA::WHITE);
        edit.strokes.push(line(Pen::Eraser, gdk::RGBA::BLACK));
        assert_eq!(
            render(&white(80, 40), (80.0, 40.0), &edit).unwrap(),
            white(80, 40)
        );
    }

    #[test]
    fn a_mark_turns_with_the_picture() {
        let shape = Shape {
            form: Form::Rectangle,
            is_filled: true,
            color: gdk::RGBA::BLUE,
            line: 1.0,
            width: 10.0,
            height: 10.0,
        };
        let mut crop = whole((40.0, 80.0));
        crop.turns = 1;
        // Near the bottom left corner, which a turn brings to the top left.
        let mark = Mark::upright(1, Kind::Shape(shape), (10.0, 30.0), crop);
        let edit = Edit {
            crop: Some(crop),
            marks: vec![mark],
            ..Edit::default()
        };
        let turned = render(&white(80, 40), (80.0, 40.0), &edit).unwrap();
        assert_eq!((turned.width, turned.height), (40, 80));
        assert_eq!(turned.color_at(10.0, 10.0), gdk::RGBA::BLUE);
        assert_eq!(turned.color_at(30.0, 70.0), gdk::RGBA::WHITE);
    }

    #[test]
    fn an_outlined_bubble_is_empty_inside() {
        let shape = Shape {
            form: Form::Bubble((0.0, 35.0)),
            is_filled: false,
            color: gdk::RGBA::GREEN,
            line: 4.0,
            width: 60.0,
            height: 40.0,
        };
        let edit = Edit {
            marks: vec![Mark {
                id: 1,
                kind: Kind::Shape(shape),
                center: (50.0, 40.0),
                angle: 0.0,
                is_mirrored: false,
            }],
            ..Edit::default()
        };
        let drawn = render(&white(100, 100), (100.0, 100.0), &edit).unwrap();
        // Where the tail leaves the box, and the edge of the box.
        assert_eq!(drawn.color_at(50.0, 60.0), gdk::RGBA::WHITE);
        assert_eq!(drawn.color_at(50.0, 18.0), gdk::RGBA::GREEN);
    }
}
