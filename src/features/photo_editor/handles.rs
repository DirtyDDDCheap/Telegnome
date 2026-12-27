//! What a selected mark is dragged by, and what each handle does.

use std::f64::consts::FRAC_PI_4;

use super::model::{Form, Kind, Mark, Point, inverse};
use super::text;

/// The angle's distance to a multiple of 45° that is pulled to it.
const TURN_SNAP: f64 = 0.05;
const SMALLEST: f64 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    /// Turns the mark and changes its size.
    TurnAndScale,
    Turn,
    /// Moves an edge or a corner: -1, 0 or 1 across and down.
    Resize(i8, i8),
    Tail,
    Start,
    End,
    Bend,
}

/// Half of the mark's box.
pub fn half(mark: &Mark) -> Point {
    let (width, height) = match &mark.kind {
        Kind::Text(it) => text::size(it),
        Kind::Sticker(it) => (it.width, it.height),
        Kind::Shape(it) => (it.width, it.height),
        Kind::Arrow(it) => {
            let points = [it.start, it.end, it.middle()];
            let far = |side: fn(&Point) -> f64| {
                points
                    .iter()
                    .map(|point| side(point).abs())
                    .fold(0.0, f64::max)
            };
            (far(|point| point.0) * 2.0, far(|point| point.1) * 2.0)
        }
    };
    (width / 2.0, height / 2.0)
}

/// The handles with their places in the mark's own space; `gap` keeps some off its box.
pub fn all(mark: &Mark, gap: f64) -> Vec<(Handle, Point)> {
    let half = half(mark);
    match &mark.kind {
        Kind::Text(_) | Kind::Sticker(_) => vec![
            (Handle::TurnAndScale, (-half.0 - gap, 0.0)),
            (Handle::TurnAndScale, (half.0 + gap, 0.0)),
        ],
        Kind::Shape(shape) => {
            let mut handles = vec![(Handle::Turn, (0.0, -half.1 - 4.0 * gap))];
            for x in -1..=1i8 {
                for y in -1..=1i8 {
                    if (x, y) != (0, 0) {
                        let at = (f64::from(x) * half.0, f64::from(y) * half.1);
                        handles.push((Handle::Resize(x, y), at));
                    }
                }
            }
            if let Form::Bubble(tip) = shape.form {
                handles.push((Handle::Tail, tip));
            }
            handles
        }
        Kind::Arrow(arrow) => vec![
            (Handle::Start, arrow.start),
            (Handle::End, arrow.end),
            (Handle::Bend, arrow.middle()),
        ],
    }
}

pub fn is_on(mark: &Mark, at: Point, slack: f64) -> bool {
    let at = inverse(mark.matrix()).transform_point(at.0, at.1);
    if let Kind::Arrow(arrow) = &mark.kind {
        let control = arrow.control();
        let reach = arrow.line * 1.5 + slack;
        return (0..=24).any(|step| {
            let t = f64::from(step) / 24.0;
            let part = |a: f64, b: f64, c: f64| {
                (1.0 - t).powi(2) * a + 2.0 * (1.0 - t) * t * b + t * t * c
            };
            let on = (
                part(arrow.start.0, control.0, arrow.end.0),
                part(arrow.start.1, control.1, arrow.end.1),
            );
            // Steps lie apart on a long arrow.
            let step = (arrow.end.0 - arrow.start.0).hypot(arrow.end.1 - arrow.start.1) / 40.0;
            (on.0 - at.0).hypot(on.1 - at.1) <= reach.max(step)
        });
    }
    let half = half(mark);
    at.0.abs() <= half.0 + slack && at.1.abs() <= half.1 + slack
}

/// The mark after its handle went from one point of the picture to another.
pub fn dragged(handle: Handle, original: &Mark, from: Point, to: Point) -> Mark {
    let mut mark = original.clone();
    let center = original.center;
    let off = |point: Point| (point.0 - center.0, point.1 - center.1);
    let (start, now) = (off(from), off(to));
    let turned = original.angle + now.1.atan2(now.0) - start.1.atan2(start.0);
    let own = inverse(original.matrix());
    let by = own.transform_distance(to.0 - from.0, to.1 - from.1);
    match (handle, &mut mark.kind) {
        (Handle::TurnAndScale, _) => {
            let scale = now.0.hypot(now.1) / start.0.hypot(start.1).max(1.0);
            mark.scale(scale.max(0.05));
            mark.angle = snapped(turned);
        }
        (Handle::Turn, _) => mark.angle = snapped(turned),
        (Handle::Resize(x, y), Kind::Shape(shape)) => {
            let (x, y) = (f64::from(x), f64::from(y));
            let (width, height) = (shape.width, shape.height);
            shape.width = (width + by.0 * x).max(SMALLEST);
            shape.height = (height + by.1 * y).max(SMALLEST);
            if let Form::Bubble(tip) = &mut shape.form {
                *tip = (tip.0 * shape.width / width, tip.1 * shape.height / height);
            }
            // The opposite edge stays where it is.
            let off = (
                (shape.width - width) / 2.0 * x,
                (shape.height - height) / 2.0 * y,
            );
            mark.center = original.matrix().transform_point(off.0, off.1);
        }
        (Handle::Tail, Kind::Shape(shape)) => {
            if let Form::Bubble(tip) = &mut shape.form {
                *tip = (tip.0 + by.0, tip.1 + by.1);
            }
        }
        (Handle::Start, Kind::Arrow(arrow)) => {
            arrow.start = (arrow.start.0 + by.0, arrow.start.1 + by.1);
        }
        (Handle::End, Kind::Arrow(arrow)) => {
            arrow.end = (arrow.end.0 + by.0, arrow.end.1 + by.1);
        }
        (Handle::Bend, Kind::Arrow(arrow)) => {
            let middle = arrow.middle();
            arrow.bend_to((middle.0 + by.0, middle.1 + by.1));
            if arrow.bend.abs() < 0.03 {
                arrow.bend = 0.0;
            }
        }
        _ => {}
    }
    mark
}

fn snapped(angle: f64) -> f64 {
    let near = (angle / FRAC_PI_4).round() * FRAC_PI_4;
    if (angle - near).abs() < TURN_SNAP {
        near
    } else {
        angle
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::FRAC_PI_2;

    use relm4::gtk::gdk;

    use super::super::model::Shape;
    use super::*;

    fn square(angle: f64) -> Mark {
        Mark {
            id: 1,
            kind: Kind::Shape(Shape {
                form: Form::Rectangle,
                is_filled: false,
                color: gdk::RGBA::WHITE,
                line: 2.0,
                width: 40.0,
                height: 40.0,
            }),
            center: (100.0, 100.0),
            angle,
            is_mirrored: false,
        }
    }

    #[test]
    fn the_opposite_edge_of_a_turned_shape_stays() {
        // Turned by 90°, its right edge is at the bottom.
        let mark = square(FRAC_PI_2);
        let grown = dragged(Handle::Resize(1, 0), &mark, (100.0, 120.0), (100.0, 140.0));
        let left = |mark: &Mark| {
            let half = half(mark);
            mark.matrix().transform_point(-half.0, 0.0)
        };
        let (before, after) = (left(&mark), left(&grown));
        assert!((before.0 - after.0).abs() < 1e-6 && (before.1 - after.1).abs() < 1e-6);
        assert_eq!(half(&grown).0, 30.0);
    }

    #[test]
    fn turning_snaps_to_right_angles() {
        let mark = square(0.0);
        let turned = dragged(Handle::Turn, &mark, (100.0, 60.0), (140.0, 101.0));
        assert_eq!(turned.angle, FRAC_PI_2);
    }
}
