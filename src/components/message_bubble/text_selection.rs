//! Selecting a part of a message's text with the mouse. One message at a time has a selection.
//! The text never takes the keyboard focus, so typing still goes to the composer.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::{gdk, glib, pango};
use tdlib_rs::types::FormattedText;

use super::MessageRow;
use crate::components::{clipboard, text_blocks};
use crate::modules::rich_text;

/// Part of a message's text, in characters.
#[derive(Clone, Debug, PartialEq)]
pub struct Selection {
    pub message_id: i64,
    pub start: usize,
    pub text: String,
    /// The whole text that it is a part of.
    pub source: FormattedText,
}

impl Selection {
    pub fn formatted(&self) -> FormattedText {
        rich_text::part(&self.source, self.start, &self.text)
            .map_or_else(|| rich_text::plain(&self.text), |(text, _)| text)
    }
}

struct Source {
    label: glib::WeakRef<gtk::Label>,
    shown: Rc<RefCell<Option<MessageRow>>>,
}

thread_local! {
    /// The text pressed last, the only one that can have a selection.
    static SOURCE: RefCell<Option<Source>> = const { RefCell::new(None) };
}

pub fn install(label: &gtk::Label, shown: Rc<RefCell<Option<MessageRow>>>) {
    label.set_selectable(true);
    label.set_focusable(false);

    let press = gtk::GestureClick::builder()
        .button(gdk::BUTTON_PRIMARY)
        .propagation_phase(gtk::PropagationPhase::Capture)
        .build();
    let (weak, shown_text) = (label.downgrade(), shown.clone());
    press.connect_pressed(move |gesture, presses, x, y| {
        let previous = SOURCE.replace(Some(Source {
            label: weak.clone(),
            shown: shown.clone(),
        }));
        let previous = previous.and_then(|source| source.label.upgrade());
        if let Some(previous) = previous.filter(|label| weak.upgrade().as_ref() != Some(label)) {
            previous.select_region(0, 0);
        }
        // GTK selects a word at the second press, and all of the text at the third.
        let Some(label) = weak.upgrade().filter(|_| presses == 2 || presses == 3) else {
            return;
        };
        let text = label.text();
        let quotes = quotes_in(shown_text.borrow().as_ref(), &text);
        if let Some(part) = part_at(&text, index_at(&label, x, y), presses, &quotes) {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            let chars = |index: usize| text[..index].chars().count() as i32;
            label.select_region(chars(part.start), chars(part.end));
        }
    });
    label.add_controller(press);
}

fn index_at(label: &gtk::Label, x: f64, y: f64) -> usize {
    let (left, top) = label.layout_offsets();
    let units = |at: f64, offset: i32| ((at - f64::from(offset)) * f64::from(pango::SCALE)) as i32;
    let (_, index, _) = label.layout().xy_to_index(units(x, left), units(y, top));
    usize::try_from(index).unwrap_or(0)
}

/// The quotes of the text in a label, in bytes; a rich message's labels have others.
fn quotes_in(row: Option<&MessageRow>, text: &str) -> Vec<Range<usize>> {
    let shown = row.map(MessageRow::folded_formatted);
    let shown = shown.filter(|shown| shown.text == text);
    let blocks = shown
        .map(|shown| text_blocks::of(&shown))
        .unwrap_or_default();
    blocks
        .into_iter()
        .map(|block| block.range.start as usize..block.range.end as usize)
        .collect()
}

/// What several presses on a text select, as in Telegram for macOS: a quote as a whole, else
/// three a paragraph. `None` leaves it to GTK.
fn part_at(
    text: &str,
    index: usize,
    presses: i32,
    quotes: &[Range<usize>],
) -> Option<Range<usize>> {
    if let Some(quote) = quotes.iter().find(|quote| quote.contains(&index)) {
        return Some(quote.clone());
    }
    if presses < 3 {
        return None;
    }
    let mut index = index.min(text.len());
    while !text.is_char_boundary(index) {
        index -= 1;
    }
    let start = text[..index].rfind('\n').map_or(0, |line| line + 1);
    let end = text[index..]
        .find('\n')
        .map_or(text.len(), |line| index + line);
    Some(start..end)
}

pub fn current() -> Option<Selection> {
    SOURCE.with_borrow(|source| {
        let source = source.as_ref()?;
        let label = source.label.upgrade()?;
        let (start, end) = label.selection_bounds()?;
        let (start, end) = (usize::try_from(start).ok()?, usize::try_from(end).ok()?);
        let text: String = label.text().chars().skip(start).take(end - start).collect();
        let shown = source.shown.borrow();
        let row = shown.as_ref().filter(|_| !text.trim().is_empty())?;
        Some(Selection {
            message_id: row.id,
            start,
            text,
            source: row.folded_formatted(),
        })
    })
}

pub fn clear() {
    let label = SOURCE.with_borrow(|source| source.as_ref().and_then(|s| s.label.upgrade()));
    if let Some(label) = label {
        label.select_region(0, 0);
    }
}

/// Copies the selected part, unless the focused text has a selection of its own. Returns whether
/// it did.
pub fn copy(focus: Option<&gtk::Widget>) -> bool {
    let has_own_selection = focus.is_some_and(|focus| {
        let view = focus.downcast_ref::<gtk::TextView>();
        let field = focus.downcast_ref::<gtk::Text>();
        view.is_some_and(|view| view.buffer().has_selection())
            || field.is_some_and(|field| field.selection_bounds().is_some())
            // The photo over the chat.
            || is_in_viewer(focus)
    });
    let Some(selection) = current().filter(|_| !has_own_selection) else {
        return false;
    };
    let label = SOURCE.with_borrow(|source| source.as_ref().and_then(|s| s.label.upgrade()));
    let Some(label) = label.filter(|label| label.is_mapped()) else {
        return false;
    };
    clipboard::copy(&label.clipboard(), selection.formatted());
    true
}

fn is_in_viewer(focus: &gtk::Widget) -> bool {
    std::iter::successors(Some(focus.clone()), |widget| widget.parent())
        .any(|widget| widget.has_css_class("viewer"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_presses_select_a_paragraph_and_two_a_word() {
        let text = "перший\nдругий рядок\n\nтретій";
        let paragraph = |at: &str| {
            let index = text.find(at).unwrap();
            part_at(text, index, 3, &[]).map(|part| &text[part])
        };
        assert_eq!(paragraph("рядок"), Some("другий рядок"));
        assert_eq!(paragraph("перший"), Some("перший"));
        assert_eq!(paragraph("третій"), Some("третій"));
        assert_eq!(part_at(text, 0, 2, &[]), None);
    }

    #[test]
    fn a_quote_is_selected_whole() {
        let text = "a\nb\nc\nd";
        let quote = 2..5;
        let quotes = std::slice::from_ref(&quote);
        assert_eq!(part_at(text, 3, 2, quotes), Some(2..5));
        assert_eq!(part_at(text, 0, 2, quotes), None);
    }
}
