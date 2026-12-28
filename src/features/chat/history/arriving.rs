//! A loaded page goes into the list a few messages with each frame: making all of its rows
//! at once takes longer than a frame, which shows while scrolling.

use std::collections::VecDeque;

use super::paging::{MIN_LOADED, splice_rows};
use super::*;

/// Two or six rows take 5 to 9 ms of a frame, all 25 of a page 36 ms.
const CHUNK: usize = 2;
/// Chunks per frame when the user is about to reach the end of what is there.
const HURRY: usize = 3;
/// Screens.
const NEAR: f64 = 2.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum End {
    Top,
    Bottom,
}

/// Rows that are ready, oldest first, and wait for their turn at one end of the list.
pub(super) struct Arriving {
    rows: VecDeque<MessageRow>,
    end: End,
}

impl Arriving {
    /// The next rows, oldest first; an album stays together.
    fn next_chunk(&mut self) -> Vec<MessageRow> {
        let mut chunk = VecDeque::new();
        loop {
            let (row, neighbour) = match self.end {
                End::Top => (self.rows.back(), chunk.front()),
                End::Bottom => (self.rows.front(), chunk.back()),
            };
            let is_joined = match (row, neighbour) {
                (Some(row), Some(next)) if self.end == End::Top => album::is_same_album(row, next),
                (Some(row), Some(last)) => album::is_same_album(last, row),
                _ => false,
            };
            if chunk.len() >= CHUNK && !is_joined {
                return chunk.into();
            }
            let Some(row) = (match self.end {
                End::Top => self.rows.pop_back(),
                End::Bottom => self.rows.pop_front(),
            }) else {
                return chunk.into();
            };
            match self.end {
                End::Top => chunk.push_front(row),
                End::Bottom => chunk.push_back(row),
            }
        }
    }
}

impl MessageHistory {
    /// Adds a TDLib page (newest first) at one end, without waiting for all of its rows.
    pub(super) fn insert_gradually(
        &mut self,
        end: End,
        messages: &[Message],
        sender: &ComponentSender<Self>,
    ) {
        self.settle();
        let position = match end {
            End::Top => 0,
            End::Bottom => self.messages.len(),
        };
        // Frames only come while the list shows, and an almost empty one is to fill at once.
        if self.messages.len() < MIN_LOADED || !self.messages.view.is_mapped() {
            return self.insert_messages(position, messages, sender);
        }

        let rows = self.page_rows(position, messages, sender);
        self.arriving = Some(Arriving {
            rows: rows.into(),
            end,
        });
        self.note_page(messages, sender);
        let count = self.messages.len();
        self.insert_some(sender);
        match end {
            End::Top => self.regroup(self.messages.len() - count),
            End::Bottom => self.regroup(count - 1),
        }
    }

    /// As many of the waiting rows as fit into a frame.
    pub(super) fn insert_some(&mut self, sender: &ComponentSender<Self>) {
        let Some(mut arriving) = self.arriving.take() else {
            return;
        };
        let chunks = if self.is_near(arriving.end) { HURRY } else { 1 };
        for _ in 0..chunks {
            let rows = arriving.next_chunk();
            if rows.is_empty() {
                break;
            }
            self.insert_rows(arriving.end, rows);
        }

        if arriving.rows.is_empty() {
            self.note_arrived(arriving.end);
            // The next page may be due.
            sender.input(HistoryMsg::Scrolled);
            return;
        }
        self.arriving = Some(arriving);
        let sender = sender.clone();
        self.messages.view.add_tick_callback(move |_, _| {
            sender.input(HistoryMsg::InsertSome);
            glib::ControlFlow::Break
        });
    }

    fn is_near(&self, end: End) -> bool {
        self.messages.view.vadjustment().is_some_and(|it| {
            let room = match end {
                End::Top => it.value() - older::height(&self.messages.view),
                End::Bottom => it.upper() - it.page_size() - it.value(),
            };
            room < it.page_size() * NEAR
        })
    }

    /// Puts all waiting rows into the list, for whoever is about to look for one.
    pub(super) fn settle(&mut self) {
        if let Some(arriving) = self.arriving.take() {
            self.insert_rows(arriving.end, arriving.rows.into());
            self.note_arrived(arriving.end);
        }
    }

    fn insert_rows(&mut self, end: End, rows: Vec<MessageRow>) {
        let position = match end {
            End::Top => {
                self.glide.leave_top();
                0
            }
            End::Bottom => self.messages.len(),
        };
        splice_rows(&self.messages, position, 0, rows);
    }

    fn note_arrived(&mut self, end: End) {
        if end == End::Bottom {
            self.has_newer = self.newest_id() < Some(self.last_message_id());
        }
    }

    /// The row above the first one or below the last one, while it still waits.
    pub(super) fn waiting_beside(&self, end: End) -> Option<&MessageRow> {
        let arriving = self.arriving.as_ref().filter(|it| it.end == end)?;
        match end {
            End::Top => arriving.rows.back(),
            End::Bottom => arriving.rows.front(),
        }
    }

    pub(super) fn waiting_rows(&mut self) -> impl Iterator<Item = &mut MessageRow> {
        self.arriving.iter_mut().flat_map(|it| it.rows.iter_mut())
    }

    /// Whether the message may look for rows, or change them.
    pub(super) fn needs_all_rows(&self, msg: &HistoryMsg) -> bool {
        match msg {
            HistoryMsg::Scrolled
            | HistoryMsg::InsertSome
            | HistoryMsg::Look
            | HistoryMsg::ChatChanged
            | HistoryMsg::Step(_)
            | HistoryMsg::SkeletonDue(_)
            | HistoryMsg::HighlightEnded(_)
            // These leave the chat, and the rows with it.
            | HistoryMsg::Open(_)
            | HistoryMsg::OpenThread(_)
            | HistoryMsg::OpenSchedule(_)
            | HistoryMsg::Close
            | HistoryMsg::Reset => false,
            HistoryMsg::Td(update) => match &**update {
                Update::NewMessage(u) => self.chat_id == Some(u.message.chat_id),
                update => live::chat_of(update).is_some_and(|id| self.chat_id == Some(id)),
            },
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::message_bubble::sample::{self, Sample};

    fn ids(rows: &[MessageRow]) -> Vec<i64> {
        rows.iter().map(|row| row.id).collect()
    }

    #[test]
    fn chunks_keep_the_order_at_both_ends() {
        let sample = Sample {
            text: String::new(),
            is_own: false,
            author: String::new(),
            accent: 0,
            is_reply: false,
        };
        let rows = || (1..=5).map(|id| sample::row(id, &sample, None)).collect();
        let mut above = Arriving {
            rows: rows(),
            end: End::Top,
        };
        assert_eq!(ids(&above.next_chunk()), [4, 5]);
        assert_eq!(ids(&above.next_chunk()), [2, 3]);
        assert_eq!(ids(&above.next_chunk()), [1]);
        let mut below = Arriving {
            rows: rows(),
            end: End::Bottom,
        };
        assert_eq!(ids(&below.next_chunk()), [1, 2]);
        assert_eq!(ids(&below.next_chunk()), [3, 4]);
        assert_eq!(ids(&below.next_chunk()), [5]);
    }
}
