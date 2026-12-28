//! Quotes and blocks of code in a message's text: a tinted box with a bar, drawn behind lines of
//! the one label that has all of the text. Long quotes that the sender folded open at a click.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::ops::Range;

use relm4::gtk::prelude::*;
use relm4::gtk::{self, cairo, graphene, pango};
use tdlib_rs::enums::TextEntityType;
use tdlib_rs::types::FormattedText;

use crate::components::custom_emoji::byte_at;
use crate::modules::rich_text;

/// How far the box reaches out of the text, across and down.
pub const REACH: (i32, i32) = (8, 0);
/// Taller lines keep the text off the box's edges, and the box off the lines around it.
pub const LINE_HEIGHT: f64 = 1.2;
const BAR: f64 = 3.0;
const RADIUS: f64 = 4.0;
const TINT: f64 = 0.12;
/// A folded quote shows about three lines.
const FOLDED_LINES: usize = 3;
const FOLDED_CHARS: usize = 140;
const CUT_MARK: &str = "…";
/// The sign for more at the box's right edge.
const CHEVRON: (f64, f64) = (6.0, 3.5);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    /// In bytes.
    pub range: Range<u32>,
    pub fold: Fold,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fold {
    /// Always shown whole.
    Never,
    Open,
    Folded,
}

thread_local! {
    /// One that is drawn open once more, to be seen closing.
    static CLOSING: Cell<i64> = const { Cell::new(0) };
    /// The messages whose folded quotes the user opened in the open chat.
    static OPENED: RefCell<HashSet<i64>> = RefCell::default();
}

/// Returns whether they are open now.
pub fn toggle(message_id: i64) -> bool {
    OPENED.with_borrow_mut(|opened| !opened.remove(&message_id) && opened.insert(message_id))
}

/// Runs `draw` as if the message's quotes were still open.
pub fn draw_open(message_id: i64, draw: impl FnOnce()) {
    CLOSING.set(message_id);
    draw();
    CLOSING.set(0);
}

fn is_open(message_id: i64) -> bool {
    CLOSING.get() == message_id || OPENED.with_borrow(|opened| opened.contains(&message_id))
}

pub fn fold_all() {
    OPENED.with_borrow_mut(HashSet::clear);
}

pub fn of(text: &FormattedText) -> Vec<Block> {
    let blocks = text.entities.iter().filter_map(|entity| {
        let range =
            byte_at(&text.text, entity.offset)..byte_at(&text.text, entity.offset + entity.length);
        let part = &text.text[range.start as usize..range.end as usize];
        let fold = match entity.r#type {
            TextEntityType::BlockQuote | TextEntityType::Pre | TextEntityType::PreCode(_) => {
                Fold::Never
            }
            TextEntityType::ExpandableBlockQuote if part.ends_with(CUT_MARK) => Fold::Folded,
            TextEntityType::ExpandableBlockQuote if folded_length(part).is_some() => Fold::Open,
            TextEntityType::ExpandableBlockQuote => Fold::Never,
            _ => return None,
        };
        Some(Block { range, fold })
    });
    blocks.collect()
}

pub fn is_last(text: &FormattedText) -> bool {
    let end = text.text.trim_end().len() as u32;
    of(text).iter().any(|block| block.range.end >= end)
}

/// The text with its long folded quotes cut short; `None` when it has none or they are open.
pub fn folded(text: &FormattedText, message_id: i64) -> Option<FormattedText> {
    let is_foldable = |kind: &TextEntityType| *kind == TextEntityType::ExpandableBlockQuote;
    let has_foldable = text
        .entities
        .iter()
        .any(|entity| is_foldable(&entity.r#type));
    if !has_foldable || is_open(message_id) {
        return None;
    }
    let mut folded = None;
    let quotes = text
        .entities
        .iter()
        .filter(|entity| is_foldable(&entity.r#type));
    let mut quotes: Vec<_> = quotes
        .map(|entity| (entity.offset, entity.length))
        .collect();
    // From the end, so that the places before stay right.
    quotes.sort_unstable_by_key(|(offset, _)| std::cmp::Reverse(*offset));
    for (offset, length) in quotes {
        let source = folded.as_ref().unwrap_or(text);
        let (start, end) = (
            byte_at(&source.text, offset),
            byte_at(&source.text, offset + length),
        );
        let quote = &source.text[start as usize..end as usize];
        if let Some(kept) = folded_length(quote) {
            let kept = offset + rich_text::utf16_len(&quote[..kept]);
            folded = Some(rich_text::replaced(source, kept..offset + length, CUT_MARK));
        }
    }
    folded
}

/// The bytes that a folded quote keeps, when it is long enough to be folded.
fn folded_length(quote: &str) -> Option<usize> {
    let line = quote.match_indices('\n').nth(FOLDED_LINES - 1);
    let by_lines = line.map(|(index, _)| index);
    let by_chars = quote.char_indices().nth(FOLDED_CHARS).map(|(index, _)| {
        // Whole words.
        quote[..index].rfind(char::is_whitespace).unwrap_or(index)
    });
    let kept = by_lines.into_iter().chain(by_chars).min()?;
    let is_end = |c: char| c.is_whitespace() || matches!(c, '.' | ',' | ';' | ':');
    Some(quote[..kept].trim_end_matches(is_end).len())
}

/// The lower edge of the last box that opens and closes, less its round corners, in the label.
pub fn fold_end(label: &gtk::Label, blocks: &[Block]) -> Option<f32> {
    let block = blocks.iter().rfind(|block| block.fold != Fold::Never)?;
    let (_, end) = lines_of(&label.layout(), &block.range)?;
    Some((f64::from(label.layout_offsets().1) + end - RADIUS) as f32)
}

/// The boxes, in an area that reaches `REACH` out of the label on all sides.
pub fn draw(
    label: &gtk::Label,
    blocks: &[Block],
    area: &gtk::DrawingArea,
    cr: &cairo::Context,
    width: i32,
) {
    let origin = label
        .compute_point(area, &graphene::Point::zero())
        .map_or(0.0, |point| f64::from(point.y()));
    let top = origin + f64::from(label.layout_offsets().1);
    let color = area.color();
    let [red, green, blue] = [color.red(), color.green(), color.blue()].map(f64::from);
    for block in blocks {
        let Some((from, to)) = lines_of(&label.layout(), &block.range) else {
            continue;
        };
        let reach = f64::from(REACH.1);
        let (y, height) = (top + from - reach, to - from + 2.0 * reach);
        let width = f64::from(width);
        rounded(cr, 0.0, y, width, height);
        cr.set_source_rgba(red, green, blue, TINT);
        let _ = cr.fill();

        let _ = cr.save();
        rounded(cr, 0.0, y, width, height);
        cr.clip();
        cr.rectangle(0.0, y, BAR, height);
        cr.set_source_rgb(red, green, blue);
        let _ = cr.fill();
        let _ = cr.restore();

        if block.fold != Fold::Never {
            let (across, down) = CHEVRON;
            let (right, middle) = (width - 6.0, y + height - 10.0);
            let (outer, inner) = if block.fold == Fold::Folded {
                (middle, middle + down)
            } else {
                (middle + down, middle)
            };
            cr.move_to(right - across, outer);
            cr.line_to(right - across / 2.0, inner);
            cr.line_to(right, outer);
            cr.set_source_rgb(red, green, blue);
            cr.set_line_width(1.5);
            cr.set_line_cap(cairo::LineCap::Round);
            cr.set_line_join(cairo::LineJoin::Round);
            let _ = cr.stroke();
        }
    }
}

/// Where the lines of a part of the text start and end.
fn lines_of(layout: &pango::Layout, range: &Range<u32>) -> Option<(f64, f64)> {
    let pixels = |units: i32| f64::from(units) / f64::from(pango::SCALE);
    let mut found: Option<(f64, f64)> = None;
    let mut lines = layout.iter();
    loop {
        if let Some(line) = lines.line_readonly() {
            let start = line.start_index() as u32;
            let end = start + line.length() as u32;
            let is_empty_inside = start == end && range.contains(&start);
            if is_empty_inside || (start < range.end && end > range.start) {
                let (_, extents) = lines.line_extents();
                let (top, height) = (pixels(extents.y()), pixels(extents.height()));
                let from = found.map_or(top, |(from, _)| from);
                found = Some((from, top + height));
            }
        }
        if !lines.next_line() {
            return found;
        }
    }
}

fn rounded(cr: &cairo::Context, x: f64, y: f64, width: f64, height: f64) {
    use std::f64::consts::{FRAC_PI_2, PI};
    let (right, bottom) = (x + width, y + height);
    cr.new_sub_path();
    cr.arc(right - RADIUS, y + RADIUS, RADIUS, -FRAC_PI_2, 0.0);
    cr.arc(right - RADIUS, bottom - RADIUS, RADIUS, 0.0, FRAC_PI_2);
    cr.arc(x + RADIUS, bottom - RADIUS, RADIUS, FRAC_PI_2, PI);
    cr.arc(x + RADIUS, y + RADIUS, RADIUS, PI, PI + FRAC_PI_2);
    cr.close_path();
}

#[cfg(test)]
mod tests {
    use tdlib_rs::types::TextEntity;

    use super::*;

    fn quoted(text: &str, quote: &str, kind: TextEntityType) -> FormattedText {
        let start = text.find(quote).unwrap();
        FormattedText {
            text: text.to_owned(),
            entities: vec![
                TextEntity {
                    offset: rich_text::utf16_len(&text[..start]),
                    length: rich_text::utf16_len(quote),
                    r#type: kind,
                },
                TextEntity {
                    offset: rich_text::utf16_len(text) - 5,
                    length: 5,
                    r#type: TextEntityType::Bold,
                },
            ],
        }
    }

    #[test]
    fn a_long_folded_quote_is_cut_and_the_rest_moves_up() {
        let text = "Ось 🚉\nодин\nдва\nтри\nчотири\nкінець";
        let quote = "один\nдва\nтри\nчотири";
        let whole = quoted(text, quote, TextEntityType::ExpandableBlockQuote);
        let cut = folded(&whole, 1).unwrap();
        assert_eq!(cut.text, "Ось 🚉\nодин\nдва\nтри…\nкінець");
        let block = &of(&cut)[0];
        let (from, to) = (block.range.start as usize, block.range.end as usize);
        assert_eq!(&cut.text[from..to], "один\nдва\nтри…");
        assert_eq!(block.fold, Fold::Folded);
        let bold = &cut.entities[1];
        assert_eq!(bold.offset + bold.length, rich_text::utf16_len(&cut.text));

        toggle(1);
        assert_eq!(folded(&whole, 1), None);
        assert_eq!(of(&whole)[0].fold, Fold::Open);
        fold_all();
    }

    #[test]
    fn short_and_plain_quotes_stay_whole() {
        let short = quoted(
            "a quote here",
            "quote",
            TextEntityType::ExpandableBlockQuote,
        );
        assert_eq!(folded(&short, 2), None);
        assert_eq!(of(&short)[0].fold, Fold::Never);
        let long = "line\n".repeat(9);
        let plain = quoted(&long, &long, TextEntityType::BlockQuote);
        assert_eq!(folded(&plain, 2), None);
    }
}
