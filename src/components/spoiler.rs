//! What is hidden until it is clicked: parts of a text, and pictures. Grain covers both.

use std::cell::RefCell;
use std::collections::HashSet;
use std::ops::Range;

use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk::{self, gdk, graphene, pango};
use tdlib_rs::enums::TextEntityType;
use tdlib_rs::types::FormattedText;

use crate::components::custom_emoji::byte_at;

/// One speck of grain for this many square pixels.
const AREA_PER_SPECK: f32 = 9.0;
const FADE_MS: u32 = 300;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Hidden {
    Text,
    Picture,
}

thread_local! {
    /// What the user uncovered in the open chat, by message.
    static UNCOVERED: RefCell<HashSet<(Hidden, i64)>> = RefCell::default();
}

pub fn is_uncovered(what: Hidden, message_id: i64) -> bool {
    UNCOVERED.with_borrow(|uncovered| uncovered.contains(&(what, message_id)))
}

pub fn uncover(what: Hidden, message_id: i64) {
    UNCOVERED.with_borrow_mut(|uncovered| uncovered.insert((what, message_id)));
}

/// Everything is hidden again.
pub fn cover_all() {
    UNCOVERED.with_borrow_mut(HashSet::clear);
}

/// The hidden parts of a text, in bytes.
pub fn parts_of(text: &FormattedText) -> Vec<Range<u32>> {
    text.entities
        .iter()
        .filter(|entity| entity.r#type == TextEntityType::Spoiler)
        .map(|entity| {
            byte_at(&text.text, entity.offset)..byte_at(&text.text, entity.offset + entity.length)
        })
        .collect()
}

/// A cover for the pictures of messages; it is hidden until a message needs it.
pub fn picture_cover() -> gtk::DrawingArea {
    let cover = gtk::DrawingArea::builder()
        .can_target(false)
        .visible(false)
        .build();
    cover.set_draw_func(|_, cr, width, height| {
        cr.set_source_rgba(0.0, 0.0, 0.0, 0.2);
        let _ = cr.paint();
        let place = graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
        draw_grain(cr, &place, &gdk::RGBA::WHITE);
    });
    cover
}

/// Grain over the bytes `parts` of a label that fills the drawing area.
pub fn draw_over_text(
    label: &gtk::Label,
    parts: &[Range<u32>],
    area: &gtk::DrawingArea,
    cr: &gtk::cairo::Context,
) {
    let origin = label
        .compute_point(area, &graphene::Point::zero())
        .unwrap_or_else(graphene::Point::zero);
    let (left, top) = label.layout_offsets();
    let (left, top) = (origin.x() + left as f32, origin.y() + top as f32);
    let color = label.color();
    let pixels = |units: i32| units as f32 / pango::SCALE as f32;

    let mut lines = label.layout().iter();
    loop {
        if let Some(line) = lines.line_readonly() {
            let (_, extents) = lines.line_extents();
            let start = line.start_index() as u32;
            let end = start + line.length() as u32;
            for part in parts {
                let (from, to) = (part.start.max(start), part.end.min(end));
                if from >= to {
                    continue;
                }
                for [left_edge, right_edge] in line.x_ranges(from as i32, to as i32).as_chunks().0 {
                    let place = graphene::Rect::new(
                        left + pixels(*left_edge),
                        top + pixels(extents.y()),
                        pixels(right_edge - left_edge),
                        pixels(extents.height()),
                    );
                    draw_grain(cr, &place, &color);
                }
            }
        }
        if !lines.next_line() {
            return;
        }
    }
}

/// Whether the point of the label is over one of the parts.
pub fn is_over(label: &gtk::Label, parts: &[Range<u32>], x: f64, y: f64) -> bool {
    let (left, top) = label.layout_offsets();
    let units = |position: f64, offset: i32| ((position - f64::from(offset)) as i32) * pango::SCALE;
    let (is_inside, index, _) = label.layout().xy_to_index(units(x, left), units(y, top));
    is_inside && parts.iter().any(|part| part.contains(&(index as u32)))
}

/// Fades the cover out, then calls `on_gone`.
pub fn fade_out(cover: &impl IsA<gtk::Widget>, on_gone: impl Fn() + 'static) {
    let target = adw::PropertyAnimationTarget::new(cover.upcast_ref::<gtk::Widget>(), "opacity");
    let fade = adw::TimedAnimation::new(cover, 1.0, 0.0, FADE_MS, target);
    fade.connect_done(move |_| on_gone());
    fade.play();
}

/// The same grain at every draw: nothing moves, so nothing is drawn while nobody looks.
fn draw_grain(cr: &gtk::cairo::Context, place: &graphene::Rect, color: &gdk::RGBA) {
    let count = (place.width() * place.height() / AREA_PER_SPECK) as u32;
    let mut noise = Noise(0x9e37_79b9 ^ (place.x() as u32) << 16 ^ place.y() as u32);
    let mut specks: [Vec<(f64, f64)>; 3] = Default::default();
    for index in 0..count {
        let x = f64::from(place.x() + noise.next() * place.width());
        let y = f64::from(place.y() + noise.next() * place.height());
        specks[index as usize % 3].push((x, y));
    }
    for (specks, (alpha, size)) in specks.iter().zip([(0.35, 1.0), (0.6, 1.0), (0.9, 1.5)]) {
        cr.set_source_rgba(
            f64::from(color.red()),
            f64::from(color.green()),
            f64::from(color.blue()),
            f64::from(color.alpha()) * alpha,
        );
        for (x, y) in specks {
            cr.rectangle(*x, *y, size, size);
        }
        let _ = cr.fill();
    }
}

/// Xorshift: no need for good randomness here.
struct Noise(u32);

impl Noise {
    /// From 0 to 1.
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32
    }
}
