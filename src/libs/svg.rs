//! Writes the current frame of a vector animation as an SVG picture: ThorVG draws it, but has
//! no way to save it.

use std::collections::HashMap;
use std::ffi::{c_float, c_int, c_void};
use std::fmt::Write;
use std::ptr;

use super::trim::{self, Line};

type Paint = *mut c_void;

const SHAPE: c_int = 1;
const RADIAL: c_int = 11;
const EVEN_ODD: c_int = 1;
const INVERSE_ALPHA_MASK: c_int = 2;
const LUMA_MASK: c_int = 3;
const INVERSE_LUMA_MASK: c_int = 4;

#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
struct Matrix {
    e11: c_float,
    e12: c_float,
    e13: c_float,
    e21: c_float,
    e22: c_float,
    e23: c_float,
    e31: c_float,
    e32: c_float,
    e33: c_float,
}

const IDENTITY: Matrix = Matrix {
    e11: 1.0,
    e12: 0.0,
    e13: 0.0,
    e21: 0.0,
    e22: 1.0,
    e23: 0.0,
    e31: 0.0,
    e32: 0.0,
    e33: 1.0,
};

#[repr(C)]
#[derive(Clone, Copy)]
struct Point {
    x: c_float,
    y: c_float,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Stop {
    offset: c_float,
    r: u8,
    g: u8,
    b: u8,
    a: u8,
}

type Color = (u8, u8, u8, u8);
type Visit = unsafe extern "C" fn(Paint, *mut c_void) -> bool;

#[link(name = "thorvg-1")]
unsafe extern "C" {
    fn tvg_accessor_new() -> *mut c_void;
    fn tvg_accessor_del(accessor: *mut c_void) -> c_int;
    fn tvg_accessor_set(
        accessor: *mut c_void,
        paint: Paint,
        visit: Visit,
        data: *mut c_void,
    ) -> c_int;
    fn tvg_paint_get_parent(paint: Paint) -> Paint;
    fn tvg_paint_get_type(paint: Paint, kind: *mut c_int) -> c_int;
    fn tvg_paint_get_visible(paint: Paint) -> bool;
    fn tvg_paint_get_opacity(paint: Paint, opacity: *mut u8) -> c_int;
    fn tvg_paint_get_transform(paint: Paint, matrix: *mut Matrix) -> c_int;
    fn tvg_paint_get_clip(paint: Paint) -> Paint;
    fn tvg_paint_get_mask_method(paint: Paint, target: *mut Paint, method: *mut c_int) -> c_int;
    fn tvg_shape_get_path(
        paint: Paint,
        commands: *mut *const u8,
        command_count: *mut u32,
        points: *mut *const Point,
        point_count: *mut u32,
    ) -> c_int;
    fn tvg_shape_get_fill_color(
        paint: Paint,
        r: *mut u8,
        g: *mut u8,
        b: *mut u8,
        a: *mut u8,
    ) -> c_int;
    fn tvg_shape_get_fill_rule(paint: Paint, rule: *mut c_int) -> c_int;
    fn tvg_shape_get_gradient(paint: Paint, gradient: *mut *mut c_void) -> c_int;
    fn tvg_shape_get_stroke_width(paint: Paint, width: *mut c_float) -> c_int;
    fn tvg_shape_get_stroke_color(
        paint: Paint,
        r: *mut u8,
        g: *mut u8,
        b: *mut u8,
        a: *mut u8,
    ) -> c_int;
    fn tvg_shape_get_stroke_gradient(paint: Paint, gradient: *mut *mut c_void) -> c_int;
    fn tvg_shape_get_stroke_dash(
        paint: Paint,
        dashes: *mut *const c_float,
        count: *mut u32,
        offset: *mut c_float,
    ) -> c_int;
    fn tvg_shape_get_stroke_cap(paint: Paint, cap: *mut c_int) -> c_int;
    fn tvg_shape_get_stroke_join(paint: Paint, join: *mut c_int) -> c_int;
    fn tvg_shape_get_stroke_miterlimit(paint: Paint, limit: *mut c_float) -> c_int;
    fn tvg_gradient_get_type(gradient: *mut c_void, kind: *mut c_int) -> c_int;
    fn tvg_gradient_get_transform(gradient: *mut c_void, matrix: *mut Matrix) -> c_int;
    fn tvg_gradient_get_spread(gradient: *mut c_void, spread: *mut c_int) -> c_int;
    fn tvg_gradient_get_color_stops(
        gradient: *mut c_void,
        stops: *mut *const Stop,
        count: *mut u32,
    ) -> c_int;
    fn tvg_linear_gradient_get(
        gradient: *mut c_void,
        x1: *mut c_float,
        y1: *mut c_float,
        x2: *mut c_float,
        y2: *mut c_float,
    ) -> c_int;
    fn tvg_radial_gradient_get(
        gradient: *mut c_void,
        cx: *mut c_float,
        cy: *mut c_float,
        r: *mut c_float,
        fx: *mut c_float,
        fy: *mut c_float,
        fr: *mut c_float,
    ) -> c_int;
}

/// The picture in a view of `size`, which it was loaded at from what [`trim::mark`] made.
///
/// # Safety
///
/// `picture` is a living ThorVG paint that nothing changes meanwhile (see `lottie::run`).
pub unsafe fn write(picture: *mut c_void, size: (u32, u32)) -> String {
    let mut writer = Writer::default();
    // SAFETY: as the caller promises, for this and all that it leads to.
    let body = unsafe { writer.tree(picture) };
    let (width, height) = size;
    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" \
         viewBox=\"0 0 {width} {height}\">\n"
    );
    if !writer.definitions.is_empty() {
        let _ = writeln!(svg, "<defs>\n{}</defs>", writer.definitions);
    }
    svg.push_str(&body);
    svg.push_str("</svg>\n");
    svg
}

#[derive(Default)]
struct Writer {
    definitions: String,
    ids: usize,
}

type Children = HashMap<Paint, Vec<Paint>>;

impl Writer {
    fn id(&mut self) -> String {
        self.ids += 1;
        format!("d{}", self.ids)
    }

    /// A paint with all that is in it. The target of a mask is a tree of its own.
    unsafe fn tree(&mut self, root: Paint) -> String {
        let mut paints: Vec<Paint> = Vec::new();
        // SAFETY: `collect` only gets this vector, and only until the accessor is deleted.
        unsafe {
            let accessor = tvg_accessor_new();
            tvg_accessor_set(accessor, root, collect, (&raw mut paints).cast());
            tvg_accessor_del(accessor);
        }
        let mut children = Children::new();
        for paint in paints.into_iter().filter(|paint| *paint != root) {
            // SAFETY: the paints belong to the living `root`.
            let parent = unsafe { tvg_paint_get_parent(paint) };
            children.entry(parent).or_default().push(paint);
        }
        // What a picture holds may not know the picture.
        if let Some(orphans) = children.remove(&ptr::null_mut()) {
            children.entry(root).or_default().extend(orphans);
        }
        // SAFETY: as above.
        unsafe { self.paint(root, &children) }
    }

    unsafe fn paint(&mut self, paint: Paint, children: &Children) -> String {
        let (mut kind, mut opacity, mut matrix) = (0, 255, IDENTITY);
        let (mut target, mut method) = (ptr::null_mut(), 0);
        // SAFETY: the paint is alive and the pointers are to locals.
        let (is_visible, clip) = unsafe {
            tvg_paint_get_type(paint, &raw mut kind);
            tvg_paint_get_opacity(paint, &raw mut opacity);
            tvg_paint_get_transform(paint, &raw mut matrix);
            tvg_paint_get_mask_method(paint, &raw mut target, &raw mut method);
            (tvg_paint_get_visible(paint), tvg_paint_get_clip(paint))
        };
        if !is_visible || opacity == 0 {
            return String::new();
        }
        // SAFETY: as above.
        let mut inner = unsafe {
            if kind == SHAPE {
                self.shape(paint)
            } else {
                let inside = children.get(&paint).into_iter().flatten();
                inside.map(|child| self.paint(*child, children)).collect()
            }
        };
        if inner.is_empty() {
            return inner;
        }

        let mut attributes = transform("transform", &matrix);
        if opacity < 255 {
            let _ = write!(attributes, " opacity=\"{}\"", share(opacity));
        }
        wrap(&mut inner, &attributes);
        // Both are placed like the paint itself, not like what is in it.
        if !clip.is_null() {
            // SAFETY: the clip belongs to the living paint.
            let (path, place) = unsafe {
                let mut place = IDENTITY;
                tvg_paint_get_transform(clip, &raw mut place);
                (path(clip), place)
            };
            let id = self.id();
            let place = transform("transform", &place);
            // SAFETY: as above.
            let rule = unsafe { fill_rule(clip, "clip-rule") };
            let _ = writeln!(
                self.definitions,
                "<clipPath id=\"{id}\"><path d=\"{path}\"{place}{rule}/></clipPath>"
            );
            wrap(&mut inner, &format!(" clip-path=\"url(#{id})\""));
        }
        if !target.is_null() && method != 0 {
            // SAFETY: the target belongs to the living paint.
            let shown = unsafe { self.tree(target) };
            let id = self.mask(method, &shown);
            wrap(&mut inner, &format!(" mask=\"url(#{id})\""));
        }
        inner
    }

    /// Methods for several masks on one another come out as the plain one.
    fn mask(&mut self, method: c_int, shown: &str) -> String {
        const PLACE: &str = "maskUnits=\"userSpaceOnUse\" x=\"-10000\" y=\"-10000\" width=\"20000\" height=\"20000\"";
        const ALL: &str =
            "<rect x=\"-10000\" y=\"-10000\" width=\"20000\" height=\"20000\" fill=\"#fff\"/>";
        let id = self.id();
        let (kind, content) = match method {
            LUMA_MASK => ("luminance", shown.to_owned()),
            INVERSE_ALPHA_MASK | INVERSE_LUMA_MASK => {
                // Black where the target is, or as dark as it is light.
                let matrix = if method == INVERSE_ALPHA_MASK {
                    "0 0 0 0 0  0 0 0 0 0  0 0 0 0 0  0 0 0 1 0"
                } else {
                    "-1 0 0 0 1  0 -1 0 0 1  0 0 -1 0 1  0 0 0 1 0"
                };
                let filter = self.id();
                let _ = writeln!(
                    self.definitions,
                    "<filter id=\"{filter}\" color-interpolation-filters=\"sRGB\">\
                     <feColorMatrix values=\"{matrix}\"/></filter>"
                );
                let content = format!("{ALL}<g filter=\"url(#{filter})\">{shown}</g>");
                ("luminance", content)
            }
            // `ALPHA_MASK`, and those that lay several over one another.
            _ => ("alpha", shown.to_owned()),
        };
        let _ = writeln!(
            self.definitions,
            "<mask id=\"{id}\" {PLACE} style=\"mask-type:{kind}\">{content}</mask>"
        );
        id
    }

    unsafe fn shape(&mut self, shape: Paint) -> String {
        let (mut fill, mut stroke) = (ptr::null_mut(), ptr::null_mut());
        let (mut fill_color, mut stroke_color): (Color, Color) = Default::default();
        let mut width = 0.0;
        // SAFETY: the shape is alive and the pointers are to locals.
        let path = unsafe {
            tvg_shape_get_gradient(shape, &raw mut fill);
            tvg_shape_get_stroke_gradient(shape, &raw mut stroke);
            let (r, g, b, a) = &mut fill_color;
            tvg_shape_get_fill_color(shape, r, g, b, a);
            let (r, g, b, a) = &mut stroke_color;
            tvg_shape_get_stroke_color(shape, r, g, b, a);
            tvg_shape_get_stroke_width(shape, &raw mut width);
            path(shape)
        };
        let has_fill = !fill.is_null() || fill_color.3 > 0;
        let has_stroke = width > 0.0 && (!stroke.is_null() || stroke_color.3 > 0);
        if path.is_empty() || !(has_fill || has_stroke) {
            return String::new();
        }

        const NO_FILL: &str = " fill=\"none\"";
        let (mut filling, mut line) = (String::new(), String::new());
        // SAFETY: as above; the gradients belong to the shape.
        let is_behind = unsafe {
            if has_fill {
                self.color(&mut filling, "fill", fill, fill_color);
                filling.push_str(fill_rule(shape, "fill-rule"));
            }
            if has_stroke {
                self.color(&mut line, "stroke", stroke, stroke_color);
                let _ = write!(line, " stroke-width=\"{}\"", short(width));
                line.push_str(&line_style(shape));
            }
            let (dashes, offset) = dashes(shape);
            trim::read(dashes, offset).is_behind
        };
        if !has_fill {
            filling.push_str(NO_FILL);
        } else if has_stroke && is_behind {
            // Not every program knows of the order of a path's own parts.
            return format!("<path d=\"{path}\"{NO_FILL}{line}/>\n<path d=\"{path}\"{filling}/>\n");
        }
        format!("<path d=\"{path}\"{filling}{line}/>\n")
    }

    unsafe fn color(&mut self, to: &mut String, name: &str, gradient: *mut c_void, color: Color) {
        if !gradient.is_null() {
            // SAFETY: the caller's gradient is alive.
            let id = unsafe { self.gradient(gradient) };
            let _ = write!(to, " {name}=\"url(#{id})\"");
            return;
        }
        let (r, g, b, a) = color;
        let _ = write!(to, " {name}=\"#{r:02x}{g:02x}{b:02x}\"");
        if a < 255 {
            let _ = write!(to, " {name}-opacity=\"{}\"", share(a));
        }
    }

    unsafe fn gradient(&mut self, gradient: *mut c_void) -> String {
        let (mut kind, mut spread, mut matrix) = (0, 0, IDENTITY);
        let (mut stops, mut count) = (ptr::null(), 0);
        let mut at = [0.0; 6];
        // SAFETY: the gradient is alive, the pointers are to locals, and the stops are its own.
        let stops: Vec<Stop> = unsafe {
            tvg_gradient_get_type(gradient, &raw mut kind);
            tvg_gradient_get_spread(gradient, &raw mut spread);
            tvg_gradient_get_transform(gradient, &raw mut matrix);
            tvg_gradient_get_color_stops(gradient, &raw mut stops, &raw mut count);
            let [a, b, c, d, e, f] = &mut at;
            if kind == RADIAL {
                tvg_radial_gradient_get(gradient, a, b, c, d, e, f);
            } else {
                tvg_linear_gradient_get(gradient, a, b, c, d);
            }
            list(stops, count).to_vec()
        };
        let [a, b, c, d, e, f] = at.map(short);
        let (tag, place) = if kind == RADIAL {
            let place = format!("cx=\"{a}\" cy=\"{b}\" r=\"{c}\" fx=\"{d}\" fy=\"{e}\" fr=\"{f}\"");
            ("radialGradient", place)
        } else {
            let place = format!("x1=\"{a}\" y1=\"{b}\" x2=\"{c}\" y2=\"{d}\"");
            ("linearGradient", place)
        };
        let spread = match spread {
            1 => " spreadMethod=\"reflect\"",
            2 => " spreadMethod=\"repeat\"",
            _ => "",
        };
        let transform = transform("gradientTransform", &matrix);
        let id = self.id();
        let _ = write!(
            self.definitions,
            "<{tag} id=\"{id}\" gradientUnits=\"userSpaceOnUse\" {place}{spread}{transform}>"
        );
        for stop in stops {
            let (r, g, b) = (stop.r, stop.g, stop.b);
            let _ = write!(
                self.definitions,
                "<stop offset=\"{}\" stop-color=\"#{r:02x}{g:02x}{b:02x}\"",
                short(stop.offset)
            );
            if stop.a < 255 {
                let _ = write!(self.definitions, " stop-opacity=\"{}\"", share(stop.a));
            }
            self.definitions.push_str("/>");
        }
        let _ = writeln!(self.definitions, "</{tag}>");
        id
    }
}

unsafe extern "C" fn collect(paint: Paint, data: *mut c_void) -> bool {
    // SAFETY: `tree` passes its vector, which nothing else uses meanwhile.
    unsafe { (*data.cast::<Vec<Paint>>()).push(paint) };
    true
}

/// # Safety
///
/// `items` points to `count` of them, unless it is null.
unsafe fn list<'a, T>(items: *const T, count: u32) -> &'a [T] {
    if items.is_null() {
        return &[];
    }
    // SAFETY: as the caller promises.
    unsafe { std::slice::from_raw_parts(items, count as usize) }
}

/// What a shape is drawn along, without the parts that are trimmed away.
unsafe fn path(shape: Paint) -> String {
    let (mut commands, mut command_count) = (ptr::null(), 0);
    let (mut points, mut point_count) = (ptr::null(), 0);
    // SAFETY: the shape is alive, the pointers are to locals, and the lists are its own.
    let (commands, points, dashes) = unsafe {
        tvg_shape_get_path(
            shape,
            &raw mut commands,
            &raw mut command_count,
            &raw mut points,
            &raw mut point_count,
        );
        (
            list(commands, command_count),
            list(points, point_count),
            dashes(shape),
        )
    };
    if let Some(trim) = trim::read(dashes.0, dashes.1).trim {
        return written(&trim::cut(lines(commands, points), trim));
    }
    let mut points = points.iter();
    let mut path = String::new();
    for command in commands {
        let (letter, count) = step(*command);
        path.push_str(letter);
        for (index, point) in points.by_ref().take(count).enumerate() {
            let space = if index > 0 { " " } else { "" };
            let _ = write!(path, "{space}{} {}", short(point.x), short(point.y));
        }
    }
    path
}

/// The letter of a path's command, and how many points it takes.
fn step(command: u8) -> (&'static str, usize) {
    match command {
        0 => ("Z", 0),
        1 => ("M", 1),
        2 => ("L", 1),
        _ => ("C", 3),
    }
}

fn lines(commands: &[u8], points: &[Point]) -> Vec<Line> {
    let mut points = points.iter().map(|point| (point.x, point.y));
    let mut lines: Vec<Line> = Vec::new();
    for command in commands {
        let (letter, count) = step(*command);
        let taken: Vec<trim::Point> = points.by_ref().take(count).collect();
        match (letter, taken.as_slice(), lines.last_mut()) {
            ("M", [start], _) => lines.push(Line {
                start: *start,
                ..Line::default()
            }),
            ("Z", _, Some(line)) => {
                if line.end() != line.start {
                    line.line_to(line.start);
                }
                line.is_closed = true;
            }
            (_, [to], Some(line)) => line.line_to(*to),
            (_, [a, b, to], Some(line)) => line.curves.push([*a, *b, *to]),
            _ => {}
        }
    }
    lines
}

fn written(lines: &[Line]) -> String {
    let mut path = String::new();
    for line in lines {
        let _ = write!(path, "M{} {}", short(line.start.0), short(line.start.1));
        for curve in &line.curves {
            let points = curve.map(|(x, y)| format!("{} {}", short(x), short(y)));
            let _ = write!(path, "C{}", points.join(" "));
        }
        if line.is_closed && line.end() == line.start {
            path.push('Z');
        }
    }
    path
}

/// The dashes of a shape's line, and where they start.
unsafe fn dashes<'a>(shape: Paint) -> (&'a [c_float], c_float) {
    let (mut dashes, mut count, mut offset) = (ptr::null(), 0, 0.0);
    // SAFETY: the shape is alive, the pointers are to locals, and the dashes are its own.
    let dashes = unsafe {
        tvg_shape_get_stroke_dash(shape, &raw mut dashes, &raw mut count, &raw mut offset);
        list(dashes, count)
    };
    (dashes, offset)
}

unsafe fn fill_rule(shape: Paint, name: &str) -> &'static str {
    let mut rule = 0;
    // SAFETY: the shape is alive and the pointer is to a local.
    unsafe { tvg_shape_get_fill_rule(shape, &raw mut rule) };
    match (rule, name) {
        (EVEN_ODD, "clip-rule") => " clip-rule=\"evenodd\"",
        (EVEN_ODD, _) => " fill-rule=\"evenodd\"",
        _ => "",
    }
}

/// The looks of a stroke besides its color and width.
unsafe fn line_style(shape: Paint) -> String {
    let (mut cap, mut join, mut limit) = (0, 0, 4.0);
    // SAFETY: the shape is alive, the pointers are to locals, and the dashes are its own.
    let (dashes, offset) = unsafe {
        tvg_shape_get_stroke_cap(shape, &raw mut cap);
        tvg_shape_get_stroke_join(shape, &raw mut join);
        tvg_shape_get_stroke_miterlimit(shape, &raw mut limit);
        dashes(shape)
    };
    let trim::Marks { dashes, offset, .. } = trim::read(dashes, offset);
    let mut line = String::new();
    line.push_str(match cap {
        1 => " stroke-linecap=\"round\"",
        2 => " stroke-linecap=\"square\"",
        _ => "",
    });
    match join {
        1 => line.push_str(" stroke-linejoin=\"round\""),
        2 => line.push_str(" stroke-linejoin=\"bevel\""),
        _ => {
            let _ = write!(line, " stroke-miterlimit=\"{}\"", short(limit));
        }
    }
    if !dashes.is_empty() {
        let dashes: Vec<String> = dashes.iter().copied().map(short).collect();
        let _ = write!(line, " stroke-dasharray=\"{}\"", dashes.join(" "));
        let _ = write!(line, " stroke-dashoffset=\"{}\"", short(offset));
    }
    line
}

fn wrap(inner: &mut String, attributes: &str) {
    if !attributes.is_empty() {
        *inner = format!("<g{attributes}>\n{inner}</g>\n");
    }
}

fn transform(name: &str, m: &Matrix) -> String {
    if *m == IDENTITY {
        return String::new();
    }
    let parts = [m.e11, m.e21, m.e12, m.e22, m.e13, m.e23];
    // Scales are small numbers that much is multiplied by.
    let parts = parts.map(|part| ((f64::from(part) * 1e6).round() / 1e6).to_string());
    format!(" {name}=\"matrix({})\"", parts.join(" "))
}

fn short(number: f32) -> String {
    ((f64::from(number) * 1e3).round() / 1e3).to_string()
}

fn share(alpha: u8) -> String {
    short(f32::from(alpha) / 255.0)
}
