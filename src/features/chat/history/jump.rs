//! Going to a message: it comes into view and lights up, or only the picture of its album or
//! the part of its text that was meant.

use std::ops::Range;

use tdlib_rs::types::TextQuote;

use super::*;
use crate::components::message_bubble::{Highlight, LIGHT_ACTION, id_and_day};
use crate::components::transition::Motion;

/// As long as the fade in history.css.
const HIGHLIGHT_TIME: Duration = Duration::from_millis(2000);
/// A list that just scrolled gives its rows their final places within a few frames.
const SETTLED_FRAMES: u32 = 2;
const MAX_FRAMES: u32 = 8;
/// How far a view moves while it fades.
const FADE_DISTANCE: f64 = 48.0;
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
        if !self.is_in_view(message_id) {
            self.hold_view();
        }
        if self.find_row(message_id).is_none() {
            self.jump_to(message_id, sender);
        }
        self.awaits_highlight = Some(target);
        self.scroll_to_target(message_id, sender);
    }

    /// Something to show is still loading.
    pub(super) fn awaits_target(&self) -> bool {
        self.awaits_highlight.is_some() || self.awaits_place.is_some()
    }

    /// For [`HistoryMsg::Return`]; a chat left at its end opens there anyway.
    pub(super) fn remember_place(&mut self, chat_id: i64) {
        let top = visible_rows(&self.messages.view).into_iter().next();
        match top.filter(|_| self.has_newer || !self.is_at_bottom()) {
            Some(place) => self.left_at.insert(chat_id, place),
            None => self.left_at.remove(&chat_id),
        };
    }

    pub(super) fn return_to_place(&mut self, sender: &ComponentSender<Self>) {
        let Some(place) = self.chat_id.and_then(|id| self.left_at.remove(&id)) else {
            return;
        };
        let (message_id, _) = place;
        self.hold_view();
        if self.find_row(message_id).is_none() {
            self.jump_to(message_id, sender);
        }
        self.reveals_unread = None;
        self.awaits_place = Some(place);
        self.scroll_to_target(message_id, sender);
    }

    pub(super) fn put_back(&self, (message_id, top): (i64, f64)) {
        self.reveal_when(move |view| bring_to(view, message_id, top), |_| ());
    }

    /// Brings a loaded message well into view, then lights it up. `position` is the row that
    /// draws it: in an album the first one.
    pub(super) fn light_up(
        &mut self,
        position: u32,
        target: &Target,
        sender: &ComponentSender<Self>,
    ) {
        let Some(row) = self.row_at(position) else {
            return;
        };
        // The same one again stays lit until its light starts over.
        if self.lit_row != Some(row.id) {
            self.end_highlight();
        }

        let quote = target.quote.as_ref().filter(|_| !row.is_translated());
        let quoted = quote.and_then(|quote| {
            find_quote(row.shown_text(), &quote.text.text, quote.position).map(Highlight::Text)
        });
        let highlight = quoted.unwrap_or(if row.album.is_some() {
            Highlight::Picture(target.message_id)
        } else {
            Highlight::Message
        });
        self.lit_row = Some(row.id);
        self.highlight_count += 1;
        let (id, count, sender) = (row.id, self.highlight_count, sender.clone());
        self.reveal_when(
            move |view| center_row(view, id),
            move |view| {
                row.highlight.replace(Some(highlight.clone()));
                activate_row(view, id, LIGHT_ACTION);
                let sender = sender.clone();
                glib::timeout_add_local_once(HIGHLIGHT_TIME, move || {
                    sender.input(HistoryMsg::HighlightEnded(count));
                });
            },
        );
    }

    pub(super) fn end_highlight(&mut self) {
        if let Some(id) = self.lit_row.take()
            && let Some((_, row)) = self.find_row(id)
        {
            row.highlight.take();
            activate_row(&self.messages.view, id, LIGHT_ACTION);
        }
    }

    /// Whether a jump to the message has nothing to scroll.
    fn is_in_view(&self, message_id: i64) -> bool {
        let view = &self.messages.view;
        self.find_row(message_id)
            .and_then(|(position, _)| self.row_at(self.album_run(position).start))
            .and_then(|row| offset_to_center(view, row.id))
            .is_some_and(|offset| offset == 0.0)
    }

    /// Keeps what is seen on the screen until the list is at its new place.
    pub(super) fn hold_view(&mut self) {
        if !self.transition.is_held() {
            self.seen_rows = visible_rows(&self.messages.view);
        }
        self.transition.hold();
    }

    /// Runs `is_in_place` in each frame, which may scroll. Once the list keeps its place, it
    /// takes the held view's, and `on_shown` runs.
    pub(super) fn reveal_when(
        &self,
        is_in_place: impl Fn(&gtk::ListView) -> bool + 'static,
        on_shown: impl Fn(&gtk::ListView) + 'static,
    ) {
        let (frames, settled) = (Cell::new(0), Cell::new(0));
        let (transition, seen) = (self.transition.clone(), self.seen_rows.clone());
        let reveal_count = self.reveal_count.clone();
        let count = reveal_count.get() + 1;
        reveal_count.set(count);
        self.messages.view.add_tick_callback(move |view, _| {
            if reveal_count.get() != count {
                return glib::ControlFlow::Break;
            }
            frames.set(frames.get() + 1);
            settled.set(if is_in_place(view) {
                settled.get() + 1
            } else {
                0
            });
            if settled.get() < SETTLED_FRAMES && frames.get() < MAX_FRAMES {
                return glib::ControlFlow::Continue;
            }
            let page = f64::from(view.height());
            transition.release(motion(&seen, &visible_rows(view), page));
            on_shown(view);
            glib::ControlFlow::Break
        });
    }
}

/// How far down a row starts; nothing while it isn't laid out.
pub(super) fn row_top(view: &gtk::ListView, id: i64) -> Option<f64> {
    let bounds = row_widget(view, id)?.compute_bounds(view)?;
    (bounds.height() > 0.0).then(|| f64::from(bounds.y()))
}

/// Scrolls until a row starts at `top`, or as close as the ends of the chat allow. Returns
/// whether it was in place already.
pub(super) fn bring_to(view: &gtk::ListView, id: i64, top: f64) -> bool {
    let (Some(now), Some(adjustment)) = (row_top(view, id), view.vadjustment()) else {
        return false;
    };
    let value = adjustment.value();
    adjustment.set_value(value + now - top);
    (adjustment.value() - value).abs() < 1.0
}

/// The list scrolls a row just to its edge, where the header may cover it. Returns whether the
/// row was in place already.
fn center_row(view: &gtk::ListView, id: i64) -> bool {
    let (Some(offset), Some(adjustment)) = (offset_to_center(view, id), view.vadjustment()) else {
        return false;
    };
    let value = adjustment.value();
    adjustment.set_value(value + offset);
    // At the ends of the chat a row can't be centered.
    (adjustment.value() - value).abs() < 1.0
}

fn offset_to_center(view: &gtk::ListView, id: i64) -> Option<f64> {
    // A row that was just bound has no place yet.
    let bounds = row_widget(view, id)?
        .compute_bounds(view)
        .filter(|bounds| bounds.height() > 0.0)?;
    let (top, height) = (f64::from(bounds.y()), f64::from(bounds.height()));
    Some(centering_offset(
        top,
        height,
        view.vadjustment()?.page_size(),
    ))
}

/// Tells the row of a message to do something; nothing while it isn't bound.
pub(super) fn activate_row(view: &gtk::ListView, id: i64, action: &str) {
    if let Some(row) = row_widget(view, id) {
        let _ = row.activate_action(action, None);
    }
}

/// Ids of the rows in the view, and how far down each starts.
pub(super) fn visible_rows(view: &gtk::ListView) -> Vec<(i64, f64)> {
    let height = view.height() as f32;
    std::iter::successors(view.first_child(), |item| item.next_sibling())
        .filter(|item| item.is_mapped() && item.height() > 0)
        .filter_map(|item| {
            let bounds = item.compute_bounds(view)?;
            let is_seen = bounds.y() < height && bounds.y() + bounds.height() > 0.0;
            let (id, _) = id_and_day(&item.first_child()?).filter(|_| is_seen)?;
            Some((id, f64::from(bounds.y())))
        })
        .collect()
}

/// `before` and `after` are the visible rows.
fn motion(before: &[(i64, f64)], after: &[(i64, f64)], page: f64) -> Motion {
    let shared = after.iter().find_map(|(id, y)| {
        let (_, old_y) = before.iter().find(|(old, _)| old == id)?;
        Some(y - old_y)
    });
    match (shared, before.first(), after.first()) {
        (Some(distance), _, _) if distance.abs() < 1.0 => Motion::None,
        (Some(distance), _, _) if distance.abs() <= page => Motion::Slide(distance.round()),
        (_, Some((old, _)), Some((new, _))) if new < old => Motion::Fade(FADE_DISTANCE),
        (_, Some(_), Some(_)) => Motion::Fade(-FADE_DISTANCE),
        _ => Motion::Fade(0.0),
    }
}

pub(super) fn row_widget(view: &gtk::ListView, id: i64) -> Option<gtk::Widget> {
    std::iter::successors(view.first_child(), |item| item.next_sibling())
        .filter(|item| item.is_mapped())
        .filter_map(|item| item.first_child())
        .find(|row| id_and_day(row).is_some_and(|(shown, _)| shown == id))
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
    fn a_jump_slides_only_between_views_with_a_common_row() {
        let before = [(5, 10.0), (6, 300.0)];
        assert_eq!(motion(&before, &before, 800.0), Motion::None);
        let after = [(4, 100.0), (5, 410.0)];
        assert_eq!(motion(&before, &after, 800.0), Motion::Slide(400.0));
        let older = [(1, 0.0)];
        assert_eq!(motion(&before, &older, 800.0), Motion::Fade(FADE_DISTANCE));
        assert_eq!(motion(&older, &before, 800.0), Motion::Fade(-FADE_DISTANCE));
        assert_eq!(motion(&[], &before, 800.0), Motion::Fade(0.0));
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
