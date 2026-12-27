//! Measures and draws the texts on a picture.

use relm4::gtk::cairo::{self, Context};
use relm4::gtk::prelude::*;
use relm4::gtk::{gdk, pango};

use super::model::{Align, Point, Text, TextStyle};
use super::paint::{rounded, set_color};

/// Those of these that are installed are offered.
const FAMILIES: [&str; 11] = [
    "Adwaita Sans",
    "Cantarell",
    "Montserrat",
    "Comfortaa",
    "Noto Serif",
    "Liberation Serif",
    "Adwaita Mono",
    "Nimbus Mono PS",
    "C059",
    "URW Bookman",
    "Z003",
];
const DEFAULT_FAMILY: &str = "Adwaita Sans";
const WEIGHT: pango::Weight = pango::Weight::Bold;
/// The same in CSS.
pub const WEIGHT_NUMBER: u32 = 700;

/// Around a line, in parts of the text size.
const PADDING: Point = (0.32, 0.08);
const RADIUS: f64 = 0.24;

pub fn families() -> Vec<String> {
    let installed: Vec<String> = pangocairo::FontMap::default()
        .list_families()
        .iter()
        .map(|family| family.name().to_string())
        .collect();
    let mut found: Vec<String> = FAMILIES
        .into_iter()
        .filter(|name| installed.iter().any(|family| family == name))
        .map(str::to_owned)
        .collect();
    if found.is_empty() {
        found.push(DEFAULT_FAMILY.to_owned());
    }
    found
}

fn layout(text: &Text) -> pango::Layout {
    let context = pangocairo::FontMap::default().create_context();
    // The same shape at every size: the preview is smaller than the picture.
    let mut options = cairo::FontOptions::new().ok();
    if let Some(options) = &mut options {
        options.set_hint_style(cairo::HintStyle::None);
        options.set_hint_metrics(cairo::HintMetrics::Off);
    }
    pangocairo::functions::context_set_font_options(&context, options.as_ref());
    context.set_round_glyph_positions(false);

    let layout = pango::Layout::new(&context);
    let mut font = pango::FontDescription::new();
    font.set_family(&text.family);
    font.set_weight(WEIGHT);
    font.set_absolute_size(text.size * f64::from(pango::SCALE));
    layout.set_font_description(Some(&font));
    layout.set_alignment(match text.align {
        Align::Left => pango::Alignment::Left,
        Align::Center => pango::Alignment::Center,
        Align::Right => pango::Alignment::Right,
    });
    layout.set_text(&text.text);
    layout
}

fn units(units: i32) -> f64 {
    f64::from(units) / f64::from(pango::SCALE)
}

pub fn padding(text: &Text) -> Point {
    (text.size * PADDING.0, text.size * PADDING.1)
}

/// With the padding around it.
pub fn size(text: &Text) -> Point {
    let (width, height) = layout(text).size();
    let padding = padding(text);
    (
        (units(width) + 2.0 * padding.0).max(text.size),
        units(height) + 2.0 * padding.1,
    )
}

pub fn letters_color(text: &Text) -> gdk::RGBA {
    match text.style {
        TextStyle::Filled if lightness(text.color) > 0.7 => gdk::RGBA::BLACK,
        TextStyle::Filled => gdk::RGBA::WHITE,
        TextStyle::Plain | TextStyle::Soft => text.color,
    }
}

fn box_color(text: &Text) -> Option<gdk::RGBA> {
    match text.style {
        TextStyle::Plain => None,
        TextStyle::Filled => Some(text.color),
        TextStyle::Soft if lightness(text.color) > 0.7 => Some(gdk::RGBA::new(0.0, 0.0, 0.0, 0.6)),
        TextStyle::Soft => Some(gdk::RGBA::new(1.0, 1.0, 1.0, 0.75)),
    }
}

fn lightness(color: gdk::RGBA) -> f32 {
    0.2126 * color.red() + 0.7152 * color.green() + 0.0722 * color.blue()
}

/// Around the origin. The letters are left out while a text view shows them.
pub fn draw(cr: &Context, text: &Text, has_letters: bool) -> Result<(), cairo::Error> {
    let layout = layout(text);
    let (width, height) = layout.size();
    let start = (-units(width) / 2.0, -units(height) / 2.0);
    if let Some(color) = box_color(text) {
        set_color(cr, color);
        for (x, y, width, height) in line_boxes(&layout, text) {
            let radius = (text.size * RADIUS).min(height / 2.0);
            rounded(cr, start.0 + x, start.1 + y, width, height, radius);
        }
        // All at once: a translucent box shows no seams between the lines.
        cr.fill()?;
    }
    if has_letters {
        cr.move_to(start.0, start.1);
        set_color(cr, letters_color(text));
        pangocairo::functions::show_layout(cr, &layout);
    }
    Ok(())
}

/// Nearly equal lines share their edges.
fn line_boxes(layout: &pango::Layout, text: &Text) -> Vec<(f64, f64, f64, f64)> {
    let padding = padding(text);
    let mut boxes = Vec::new();
    let mut iter = layout.iter();
    loop {
        let (_, line) = iter.line_extents();
        if line.width() > 0 {
            boxes.push((
                units(line.x()) - padding.0,
                units(line.y()) - padding.1,
                units(line.width()) + 2.0 * padding.0,
                units(line.height()) + 2.0 * padding.1,
            ));
        }
        if !iter.next_line() {
            break;
        }
    }
    let near = text.size * RADIUS * 2.0;
    for index in 1..boxes.len() {
        let (above, below) = (boxes[index - 1], boxes[index]);
        let (left, right) = (
            above.0.min(below.0),
            (above.0 + above.2).max(below.0 + below.2),
        );
        let is_near = (above.0 - below.0).abs() < near
            && (above.0 + above.2 - below.0 - below.2).abs() < near;
        if is_near {
            for line in &mut boxes[index - 1..=index] {
                (line.0, line.2) = (left, right - left);
            }
        }
    }
    boxes
}
