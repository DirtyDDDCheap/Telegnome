//! Draws strokes and marks with cairo: the same on the screen and in the saved picture.

use std::f64::consts::{FRAC_PI_2, PI, TAU};

use relm4::gtk::cairo::{
    Context, Error, Filter, ImageSurface, LineCap, LineJoin, Matrix, Operator, SurfacePattern,
};
use relm4::gtk::gdk;

use super::model::{Arrow, Form, Kind, Mark, Pen, Point, Shape, Stroke};
use super::pixels::{PIXEL, Pixels};
use super::text;

/// Of the small copy that the blur pen paints with.
const BLURRED_SIDE: f64 = 192.0;
const BLUR_RADIUS: usize = 5;
/// The glow of the neon pen, from the outside in.
const GLOW_STEPS: u32 = 14;

pub fn set_color(cr: &Context, color: gdk::RGBA) {
    let [red, green, blue, alpha] =
        [color.red(), color.green(), color.blue(), color.alpha()].map(f64::from);
    cr.set_source_rgba(red, green, blue, alpha);
}

/// A small soft copy of the picture.
pub fn blurred(picture: &Pixels) -> Option<ImageSurface> {
    let (width, height) = (picture.width as f64, picture.height as f64);
    let scale = (BLURRED_SIDE / width.max(height)).min(1.0);
    let side = |side: f64| ((side * scale).round() as usize).max(1);
    let (width, height) = (side(width), side(height));
    let mut small = Pixels {
        width,
        height,
        data: Vec::with_capacity(width * height * PIXEL),
    };
    // The mean of the pixels that fall into each small one.
    for y in 0..height {
        let rows = y * picture.height / height..((y + 1) * picture.height / height).max(1);
        for x in 0..width {
            let columns = x * picture.width / width..((x + 1) * picture.width / width).max(1);
            let mut sum = [0u64; PIXEL];
            for row in rows.clone().step_by(rows.len().div_ceil(8)) {
                for column in columns.clone().step_by(columns.len().div_ceil(8)) {
                    let start = (row * picture.width + column) * PIXEL;
                    for (sum, byte) in sum.iter_mut().zip(&picture.data[start..]) {
                        *sum += u64::from(*byte);
                    }
                }
            }
            let count = (rows.len().div_ceil(rows.len().div_ceil(8))
                * columns.len().div_ceil(columns.len().div_ceil(8))) as u64;
            small.data.extend(sum.map(|sum| (sum / count) as u8));
        }
    }
    // Three passes of a box come close to a Gaussian.
    for _ in 0..3 {
        box_blur(&mut small, 1, width, height, width);
        box_blur(&mut small, width, height, width, 1);
    }
    small.into_surface()
}

/// Along lines of `length` pixels that are `step` apart; the lines start `next` apart.
fn box_blur(picture: &mut Pixels, step: usize, length: usize, lines: usize, next: usize) {
    let mut line = vec![[0u32; PIXEL]; length];
    for start in (0..lines).map(|line| line * next) {
        for (at, pixel) in line.iter_mut().enumerate() {
            let from = (start + at * step) * PIXEL;
            for (part, byte) in pixel.iter_mut().zip(&picture.data[from..]) {
                *part = u32::from(*byte);
            }
        }
        for at in 0..length {
            let near = at.saturating_sub(BLUR_RADIUS)..(at + BLUR_RADIUS + 1).min(length);
            let count = near.len() as u32;
            let to = (start + at * step) * PIXEL;
            for part in 0..PIXEL {
                let sum: u32 = line[near.clone()].iter().map(|pixel| pixel[part]).sum();
                picture.data[to + part] = (sum / count) as u8;
            }
        }
    }
}

/// `size` is the picture's, which `blurred` covers.
pub fn stroke(
    cr: &Context,
    stroke: &Stroke,
    blurred: Option<&ImageSurface>,
    size: Point,
) -> Result<(), Error> {
    if stroke.points.is_empty() {
        return Ok(());
    }
    cr.save()?;
    cr.set_line_cap(LineCap::Round);
    cr.set_line_join(LineJoin::Round);
    cr.set_line_width(stroke.width);
    set_color(cr, stroke.color);
    match stroke.pen {
        Pen::Line => {
            trace(cr, &stroke.points);
            cr.stroke()?;
        }
        Pen::Arrow => {
            // The head and the line of a translucent color make one shape.
            cr.new_path();
            trace(cr, &stroke.points);
            trace_head(cr, stroke, size.0.max(size.1));
            cr.stroke()?;
        }
        Pen::Marker => {
            let color = stroke.color;
            set_color(cr, color.with_alpha(color.alpha() * 0.5));
            cr.set_line_cap(LineCap::Square);
            trace(cr, &stroke.points);
            cr.stroke()?;
        }
        Pen::Neon => neon(cr, stroke, size.0.min(size.1))?,
        Pen::Blur => {
            if let Some(blurred) = blurred {
                cr.set_source(covering(blurred, size))?;
                trace(cr, &stroke.points);
                cr.stroke()?;
            }
        }
        Pen::Eraser => {
            cr.set_operator(Operator::Clear);
            trace(cr, &stroke.points);
            cr.stroke()?;
        }
    }
    cr.restore()
}

fn covering(surface: &ImageSurface, size: Point) -> SurfacePattern {
    let pattern = SurfacePattern::create(surface);
    let mut matrix = Matrix::identity();
    matrix.scale(
        f64::from(surface.width()) / size.0,
        f64::from(surface.height()) / size.1,
    );
    pattern.set_matrix(matrix);
    pattern.set_filter(Filter::Bilinear);
    pattern.set_extend(relm4::gtk::cairo::Extend::Pad);
    pattern
}

/// A smooth line: the points are the corners that it rounds off.
fn trace(cr: &Context, points: &[Point]) {
    let first = points[0];
    cr.move_to(first.0, first.1);
    let middle = |a: Point, b: Point| (f64::midpoint(a.0, b.0), f64::midpoint(a.1, b.1));
    let mut from = first;
    for pair in points[1..].windows(2) {
        let (corner, to) = (pair[0], middle(pair[0], pair[1]));
        curve(cr, from, corner, to);
        from = to;
    }
    // A single point makes a dot.
    let last = points[points.len() - 1];
    cr.line_to(last.0, last.1);
}

fn curve(cr: &Context, from: Point, control: Point, to: Point) {
    let part = |a: f64, b: f64| a + (b - a) * 2.0 / 3.0;
    cr.curve_to(
        part(from.0, control.0),
        part(from.1, control.1),
        part(to.0, control.0),
        part(to.1, control.1),
        to.0,
        to.1,
    );
}

fn trace_head(cr: &Context, stroke: &Stroke, long: f64) {
    let points = &stroke.points;
    let tip = points[points.len() - 1];
    let length = (long * 0.02).max(stroke.width * 3.0);
    let far = |point: &&Point| (point.0 - tip.0).hypot(point.1 - tip.1) > length * 0.5;
    let Some(from) = points.iter().rev().find(far) else {
        return;
    };
    let back = (from.1 - tip.1).atan2(from.0 - tip.0);
    let side = |angle: f64| {
        (
            tip.0 + length * (back + angle).cos(),
            tip.1 + length * (back + angle).sin(),
        )
    };
    let (left, right) = (side(-0.5), side(0.5));
    cr.move_to(left.0, left.1);
    cr.line_to(tip.0, tip.1);
    cr.line_to(right.0, right.1);
}

/// A white line in a glow of the color.
fn neon(cr: &Context, stroke: &Stroke, short: f64) -> Result<(), Error> {
    let glow = stroke.width * 1.6 + short * 0.02;
    let color = stroke.color.with_alpha(1.0);
    for step in 0..GLOW_STEPS {
        let part = f64::from(step) / f64::from(GLOW_STEPS);
        set_color(cr, color.with_alpha(0.03 + 0.12 * part as f32));
        cr.set_line_width(stroke.width + 2.0 * glow * (1.0 - part).powi(2));
        trace(cr, &stroke.points);
        cr.stroke()?;
    }
    set_color(cr, color);
    cr.set_line_width(stroke.width + short * 0.006);
    trace(cr, &stroke.points);
    cr.stroke()?;
    let light = |part: f32| part + (1.0 - part) * 0.9;
    let core = gdk::RGBA::new(
        light(color.red()),
        light(color.green()),
        light(color.blue()),
        1.0,
    );
    set_color(cr, core);
    cr.set_line_width(stroke.width * 0.7);
    trace(cr, &stroke.points);
    cr.stroke()
}

pub fn mark(cr: &Context, mark: &Mark, is_edited: bool) -> Result<(), Error> {
    cr.save()?;
    cr.transform(mark.matrix());
    match &mark.kind {
        Kind::Text(it) => text::draw(cr, it, !is_edited)?,
        Kind::Sticker(sticker) => {
            if let Some(surface) = sticker.picture.surface() {
                cr.scale(
                    sticker.width / f64::from(surface.width()),
                    sticker.height / f64::from(surface.height()),
                );
                let (width, height) = (f64::from(surface.width()), f64::from(surface.height()));
                cr.set_source_surface(&surface, -width / 2.0, -height / 2.0)?;
                cr.source().set_filter(Filter::Good);
                cr.paint()?;
            }
        }
        Kind::Shape(it) => shape(cr, it)?,
        Kind::Arrow(it) => arrow(cr, it)?,
    }
    cr.restore()
}

fn shape(cr: &Context, shape: &Shape) -> Result<(), Error> {
    let (width, height) = (shape.width, shape.height);
    set_color(cr, shape.color);
    cr.set_line_width(shape.line);
    cr.set_line_join(LineJoin::Round);
    match shape.form {
        Form::Rectangle => cr.rectangle(-width / 2.0, -height / 2.0, width, height),
        Form::Ellipse => {
            cr.save()?;
            cr.scale(width / 2.0, height / 2.0);
            cr.new_sub_path();
            cr.arc(0.0, 0.0, 1.0, 0.0, TAU);
            cr.restore()?;
        }
        Form::Star => {
            for corner in 0..10 {
                let angle = f64::from(corner) * PI / 5.0 - FRAC_PI_2;
                let far = if corner % 2 == 0 { 0.5 } else { 0.2 };
                cr.line_to(angle.cos() * far * width, angle.sin() * far * height);
            }
            cr.close_path();
        }
        Form::Bubble(tip) => return bubble(cr, shape, tip),
    }
    if shape.is_filled {
        cr.fill()
    } else {
        cr.stroke()
    }
}

fn bubble(cr: &Context, shape: &Shape, tip: Point) -> Result<(), Error> {
    let (width, height) = (shape.width, shape.height);
    let trace = || {
        let short = width.min(height);
        rounded(cr, -width / 2.0, -height / 2.0, width, height, short * 0.3);
        // From a line through the middle to the tip.
        let length = tip.0.hypot(tip.1).max(1.0);
        let half = short * 0.18;
        let across = (-tip.1 / length * half, tip.0 / length * half);
        // The same way around as the box: they would cut each other out otherwise.
        cr.move_to(-across.0, -across.1);
        cr.line_to(tip.0, tip.1);
        cr.line_to(across.0, across.1);
        cr.close_path();
    };
    if shape.is_filled {
        trace();
        return cr.fill();
    }
    // The outline of both together: a thick line around, then the inside taken out.
    cr.push_group();
    cr.set_line_width(shape.line * 2.0);
    trace();
    cr.stroke()?;
    cr.set_operator(Operator::Clear);
    trace();
    cr.fill()?;
    cr.pop_group_to_source()?;
    cr.paint()
}

fn arrow(cr: &Context, arrow: &Arrow) -> Result<(), Error> {
    let control = arrow.control();
    // Ends within the head, whose tip would be blunt otherwise.
    let (half, length) = (arrow.line * 1.5, arrow.line * 3.0);
    let toward = |tip: Point| {
        let far = (control.0 - tip.0)
            .hypot(control.1 - tip.1)
            .max(f64::EPSILON);
        ((control.0 - tip.0) / far, (control.1 - tip.1) / far)
    };
    let shortened = |tip: Point| {
        let back = toward(tip);
        (tip.0 + back.0 * length * 0.8, tip.1 + back.1 * length * 0.8)
    };
    let start = if arrow.heads > 1 {
        shortened(arrow.start)
    } else {
        arrow.start
    };
    let end = if arrow.heads > 0 {
        shortened(arrow.end)
    } else {
        arrow.end
    };

    // One group, so that a translucent color has no darker spots.
    cr.push_group();
    set_color(cr, arrow.color.with_alpha(1.0));
    cr.set_line_width(arrow.line);
    cr.set_line_cap(LineCap::Round);
    cr.set_line_join(LineJoin::Round);
    cr.move_to(start.0, start.1);
    curve(cr, start, control, end);
    cr.stroke()?;
    let tips = [arrow.end, arrow.start];
    for tip in tips.iter().take(arrow.heads.into()) {
        let back = toward(*tip);
        let base = (tip.0 + back.0 * length, tip.1 + back.1 * length);
        cr.move_to(tip.0, tip.1);
        cr.line_to(base.0 - back.1 * half, base.1 + back.0 * half);
        cr.line_to(base.0 + back.1 * half, base.1 - back.0 * half);
        cr.close_path();
        cr.fill()?;
    }
    cr.pop_group_to_source()?;
    cr.paint_with_alpha(arrow.color.alpha().into())
}

pub fn rounded(cr: &Context, x: f64, y: f64, width: f64, height: f64, radius: f64) {
    let radius = radius.min(width / 2.0).min(height / 2.0);
    let (right, bottom) = (x + width, y + height);
    cr.new_sub_path();
    cr.arc(right - radius, y + radius, radius, -FRAC_PI_2, 0.0);
    cr.arc(right - radius, bottom - radius, radius, 0.0, FRAC_PI_2);
    cr.arc(x + radius, bottom - radius, radius, FRAC_PI_2, PI);
    cr.arc(x + radius, y + radius, radius, PI, PI + FRAC_PI_2);
    cr.close_path();
}
