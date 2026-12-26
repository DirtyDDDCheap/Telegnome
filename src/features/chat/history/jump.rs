//! Going to a message: it comes into view and lights up, or only the picture of its album or
//! the part of its text that was meant.

use std::ops::Range;

use tdlib_rs::types::TextQuote;

use super::*;
use crate::components::message_bubble::{Highlight, LIT_CLASS};

/// As long as the fade in history.css.
const HIGHLIGHT_TIME: Duration = Duration::from_millis(2000);
/// Frames in which a list that just scrolled gives its rows their final places.
const SETTLE_FRAMES: u32 = 5;
/// The header and the pinned message float over the list's top.
const TOP_INSET: f64 = 130.0;
const BOTTOM_INSET: f64 = 24.0;

#[derive(Clone, Debug)]
pub struct Target {
    pub message_id: i64,
    pub quote: Option<TextQuote>,
}

impl From<i64> for Target {
    fn from(message_id: i64) -> Self {
        Self {
            message_id,
            quote: None,
        }
    }
}

impl MessageHistory {
    /// A click on the quote above a message.
    pub(super) fn open_reply(&self, message_id: i64, sender: &ComponentSender<Self>) {
        if self.selection.is_some() {
            return;
        }
        let Some(reply) = self.find_row(message_id).and_then(|(_, row)| row.reply) else {
            return;
        };

        let chat_id = reply.chat_id;
        let target = Target {
            message_id: reply.message_id,
            quote: reply.quote,
        };
        if self.chat_id == Some(chat_id) && self.find_row(target.message_id).is_some() {
            sender.input(HistoryMsg::JumpTo(target));
            return;
        }
        let gone = || gettext("This message isn't available");
        if target.message_id == 0 || !self.store.borrow().chats.contains_key(&chat_id) {
            let _ = sender.output(HistoryOutput::Toast(gone()));
            return;
        }
        // Asked first: a jump to a deleted message would end up somewhere else.
        sender.oneshot_command(async move {
            let id = target.message_id;
            match functions::get_message(chat_id, id, tdlib::client_id()).await {
                Ok(_) => HistoryCmd::OpenMessage { chat_id, target },
                Err(_) => HistoryCmd::Notice(gone()),
            }
        });
    }

    pub(super) fn open_message(
        &mut self,
        chat_id: i64,
        target: Target,
        sender: &ComponentSender<Self>,
    ) {
        if self.chat_id == Some(chat_id) {
            self.show_message(target, sender);
        } else {
            let _ = sender.output(HistoryOutput::OpenMessage { chat_id, target });
        }
    }

    pub(super) fn show_message(&mut self, target: Target, sender: &ComponentSender<Self>) {
        let message_id = target.message_id;
        if self.find_row(message_id).is_none() {
            self.jump_to(message_id, sender);
        }
        self.awaits_highlight = Some(target);
        self.scroll_to_target(message_id, sender);
    }

    /// `position` is the row that draws the message: in an album the first one.
    pub(super) fn light_up(
        &mut self,
        position: u32,
        target: &Target,
        sender: &ComponentSender<Self>,
    ) {
        self.end_highlight();
        let Some(row) = self.row_at(position) else {
            return;
        };

        let quoted = target.quote.as_ref().and_then(|quote| {
            find_quote(row.shown_text(), &quote.text.text, quote.position).map(Highlight::Text)
        });
        let highlight = quoted.unwrap_or(if row.album.is_some() {
            Highlight::Picture(target.message_id)
        } else {
            Highlight::Message
        });
        self.lit_row = Some(row.id);
        self.set_row(
            position,
            MessageRow {
                highlight: Some(highlight),
                ..row
            },
        );

        self.highlight_count += 1;
        let (count, sender) = (self.highlight_count, sender.clone());
        glib::timeout_add_local_once(HIGHLIGHT_TIME, move || {
            sender.input(HistoryMsg::HighlightEnded(count));
        });
    }

    pub(super) fn end_highlight(&mut self) {
        if let Some(id) = self.lit_row.take() {
            self.update_row(id, |row| row.highlight = None);
        }
    }

    /// The list scrolls a row just to its edge, where the header may cover it.
    pub(super) fn center_lit_row(&self) {
        let frames = Cell::new(0);
        self.messages.view.add_tick_callback(move |view, _| {
            if let Some(row) = lit_widget(view)
                && let Some(adjustment) = view.vadjustment()
                && let Some(bounds) = row.compute_bounds(view)
            {
                let page = adjustment.page_size();
                let (top, height) = (f64::from(bounds.y()), f64::from(bounds.height()));
                let offset = centering_offset(top, height, page);
                if offset != 0.0 {
                    adjustment.set_value(adjustment.value() + offset);
                }
            }
            frames.set(frames.get() + 1);
            if frames.get() < SETTLE_FRAMES {
                glib::ControlFlow::Continue
            } else {
                glib::ControlFlow::Break
            }
        });
    }
}

fn lit_widget(view: &gtk::ListView) -> Option<gtk::Widget> {
    std::iter::successors(view.first_child(), |item| item.next_sibling())
        .filter(|item| item.is_mapped())
        .filter_map(|item| item.first_child())
        .find(|row| row.has_css_class(LIT_CLASS))
}

/// How far to scroll for a row at `top`; nothing when it is well in view.
fn centering_offset(top: f64, height: f64, page: f64) -> f64 {
    let bottom = page - BOTTOM_INSET;
    if top >= TOP_INSET && top + height <= bottom {
        return 0.0;
    }
    let free = (bottom - TOP_INSET - height).max(0.0);
    (top - TOP_INSET - free / 2.0).round()
}

/// The quote's place in the text, in bytes: Telegram's position (in UTF-16 units) is only
/// roughly right once the message was edited.
fn find_quote(text: &str, quote: &str, position: i32) -> Option<Range<usize>> {
    if quote.is_empty() {
        return None;
    }
    let position = usize::try_from(position).unwrap_or_default();
    text.match_indices(quote)
        .min_by_key(|(start, _)| text[..*start].encode_utf16().count().abs_diff(position))
        .map(|(start, _)| start..start + quote.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_quote_nearest_to_its_position_is_found() {
        let text = "🚉 one, two, one";
        assert_eq!(find_quote(text, "one", 3), Some(5..8));
        assert_eq!(find_quote(text, "one", 14), Some(15..18));
        assert_eq!(find_quote(text, "three", 0), None);
        assert_eq!(find_quote(text, "", 0), None);
    }

    #[test]
    fn only_a_covered_or_cut_row_is_centered() {
        assert_eq!(centering_offset(200.0, 100.0, 800.0), 0.0);
        assert!(centering_offset(0.0, 100.0, 800.0) < 0.0);
        assert!(centering_offset(780.0, 100.0, 800.0) > 0.0);
        // Taller than the view: its beginning shows.
        assert_eq!(centering_offset(500.0, 2000.0, 800.0), 370.0);
    }
}
