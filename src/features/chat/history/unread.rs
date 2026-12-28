//! Unread messages: a chat opens at the first one, below the "Unread messages" line, and they
//! count as read once the end of the chat is on the screen of an active window.

use std::cell::RefCell;
use std::rc::Rc;

use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use relm4::{ComponentSender, gtk};
use tdlib_rs::types::Message;

use super::jump::{bring_to, row_top};
use super::{HistoryMsg, MessageHistory};
use crate::features::lock;

/// The day stays at the top of the list and would cover the line.
const DAY_CHIP_ROOM: f64 = 36.0;

/// What a chat had unread when it was opened.
#[derive(Clone, Copy)]
pub(super) struct Unread {
    last_read_id: i64,
    count: i32,
}

/// Where the list scrolls for a new message.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Follow {
    Bottom,
    FirstUnread,
    Nothing,
}

impl MessageHistory {
    pub(super) fn open_at_unread(
        &mut self,
        last_read_id: i64,
        count: i32,
        sender: &ComponentSender<Self>,
    ) {
        self.reset_history();
        self.reveals_unread = Some(Unread {
            last_read_id,
            count,
        });
        self.load_around(last_read_id, sender);
    }

    /// Nothing happens while the first unread message isn't loaded. The last read one may be
    /// missing: it can be deleted.
    pub(super) fn reveal_unread(&mut self) {
        let Some(unread) = self.reveals_unread else {
            return;
        };
        let is_unread = |id: i64, is_outgoing: bool| id > unread.last_read_id && !is_outgoing;
        let first = self.messages.find(|row| is_unread(row.id, row.is_outgoing));
        let Some(position) = first else {
            return;
        };
        self.reveals_unread = None;
        self.pending_target = None;
        self.unseen_count = u32::try_from(unread.count).unwrap_or_default();
        self.begin_unread(self.album_run(position).start);
        self.scroll_to_unread();
    }

    /// Everything was loaded, and there is no message to open the chat at.
    pub(super) fn give_up_unread(&mut self) {
        if self.reveals_unread.take().is_some() {
            self.pending_target = None;
            self.scroll_to_bottom();
        }
    }

    /// Puts the line above the message at `position`.
    fn begin_unread(&mut self, position: u32) {
        self.remove_unread_line();
        let Some(mut row) = self.row_at(position) else {
            return;
        };
        self.unread_line = Some(row.id);
        self.has_unread = true;
        row.starts_unread = true;
        self.set_row(position, row);
        self.regroup(position);
        self.regroup(position.saturating_sub(1));
    }

    pub(super) fn remove_unread_line(&mut self) {
        let Some((position, mut row)) = self.unread_line.take().and_then(|id| self.find_row(id))
        else {
            return;
        };
        row.starts_unread = false;
        self.set_row(position, row);
        self.regroup(position);
        self.regroup(position.saturating_sub(1));
    }

    /// The line goes to the top, or as high as the messages below it let it.
    pub(super) fn scroll_to_unread(&mut self) {
        let Some(id) = self.unread_line else {
            return;
        };
        let Some((position, _)) = self.find_row(id) else {
            return;
        };
        self.glide.stop();
        self.messages
            .view
            .scroll_to(position, gtk::ListScrollFlags::NONE, None);
        self.reveal_when(move |view| bring_to(view, id, DAY_CHIP_ROOM), |_| ());
    }

    /// Nobody scrolled past the line.
    pub(super) fn is_unread_line_shown(&self) -> bool {
        self.unread_line
            .and_then(|id| row_top(&self.messages.view, id))
            .is_some_and(|top| top > DAY_CHIP_ROOM - 1.0)
    }

    /// Before a message goes in at the end of the list.
    pub(super) fn follow_new(&self, message: &Message) -> Follow {
        if message.is_outgoing {
            return Follow::Bottom;
        }
        let follows = self.stays_at_bottom();
        if self.is_watched() {
            return if follows {
                Follow::Bottom
            } else {
                Follow::Nothing
            };
        }
        match (self.has_unread, follows) {
            (false, true) => Follow::FirstUnread,
            (true, _) if self.is_unread_line_shown() => Follow::FirstUnread,
            (true, true) => Follow::Bottom,
            _ => Follow::Nothing,
        }
    }

    /// After a new message went in at `position`.
    pub(super) fn note_new(&mut self, position: u32, message: &Message) {
        if message.is_outgoing {
            self.remove_unread_line();
            return;
        }
        // Whoever looks at the chat sees it arrive and needs no line.
        if !self.has_unread && !self.is_watched() {
            self.begin_unread(position);
        }
        self.has_unread = true;
    }

    /// Whether the user can see the chat at all.
    pub(super) fn is_watched(&self) -> bool {
        let window = self.messages.view.root().and_downcast::<gtk::Window>();
        !self.is_preview && !lock::is_locked() && window.is_none_or(|window| window.is_active())
    }

    pub(super) fn read_at_bottom(&mut self) {
        // While the list jumps, it isn't where it is drawn.
        let is_settled = !self.transition.is_held() && self.arriving.is_none();
        if self.has_unread
            && is_settled
            && !self.has_newer
            && self.is_at_bottom()
            && self.is_watched()
        {
            self.has_unread = false;
            self.unseen_count = 0;
            self.mark_unread_loaded();
        }
    }
}

/// The user comes back to the window.
pub(super) fn follow_window(view: &gtk::ListView, sender: &ComponentSender<MessageHistory>) {
    let sender = sender.clone();
    let followed: Rc<RefCell<Option<(gtk::Window, glib::SignalHandlerId)>>> = Rc::default();
    let left = followed.clone();
    view.connect_realize(move |view| {
        let Some(window) = view.root().and_downcast::<gtk::Window>() else {
            return;
        };
        let sender = sender.clone();
        let handler = window.connect_is_active_notify(move |window| {
            if window.is_active() {
                sender.input(HistoryMsg::Watched);
            }
        });
        followed.replace(Some((window, handler)));
    });
    // A preview goes from one dialog to the next.
    view.connect_unrealize(move |_| {
        if let Some((window, handler)) = left.take() {
            window.disconnect(handler);
        }
    });
}
