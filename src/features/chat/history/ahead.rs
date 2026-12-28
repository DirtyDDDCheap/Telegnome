//! Older messages that TDLib fetches before the user comes near them. The app only asks for
//! them: TDLib keeps them in its database, so each page is there at once when it is due, and
//! nothing here can be out of date.

use super::source::HistorySource;
use super::*;

/// As much as TDLib gives at once.
const LIMIT: i32 = 100;
/// A few swipes.
const ENOUGH: usize = 200;

#[derive(Default)]
pub(super) struct Ahead {
    /// Of the messages above the loaded ones, newest first.
    ids: Vec<i64>,
    is_loading: bool,
    /// There are no more, or they can't be had now.
    is_done: bool,
}

impl Ahead {
    /// Where to go on, if there are too few above `oldest`.
    fn next(&mut self, oldest: i64) -> Option<i64> {
        self.ids.retain(|&id| id < oldest);
        let is_due = !self.is_loading && !self.is_done && self.ids.len() < ENOUGH;
        is_due.then(|| self.ids.last().copied().unwrap_or(oldest))
    }

    fn add(&mut self, ids: &[i64]) {
        self.is_loading = false;
        self.is_done = ids.is_empty();
        self.ids.extend_from_slice(ids);
    }
}

impl MessageHistory {
    /// Threads and topics come from the server each time, so for them it would be of no use.
    pub(super) fn fetch_ahead(&mut self, sender: &ComponentSender<Self>) {
        let is_kept = self.thread.is_none()
            && !self.is_schedule
            && self.has_more
            && HistorySource::current() == HistorySource::Tdlib;
        let (Some(chat_id), Some(oldest), true) = (self.chat_id, self.oldest_id(), is_kept) else {
            return;
        };
        let Some(from) = self.ahead.next(oldest) else {
            return;
        };
        self.ahead.is_loading = true;
        let generation = self.generation;
        sender.oneshot_command(async move {
            let id = tdlib::client_id();
            let page = functions::get_chat_history(chat_id, from, 0, LIMIT, false, id).await;
            let ids = page.map_or_else(
                |_| Vec::new(),
                |Messages::Messages(page)| {
                    let messages = page.messages.into_iter().flatten();
                    messages.map(|message| message.id).collect()
                },
            );
            HistoryCmd::Ahead { generation, ids }
        });
    }

    pub(super) fn note_ahead(
        &mut self,
        generation: u64,
        ids: &[i64],
        sender: &ComponentSender<Self>,
    ) {
        if self.generation == generation {
            self.ahead.add(ids);
            self.fetch_ahead(sender);
        }
    }

    fn oldest_id(&self) -> Option<i64> {
        self.messages.get(0).map(|item| item.borrow().id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_until_there_is_enough() {
        let mut ahead = Ahead::default();
        assert_eq!(ahead.next(1000), Some(1000));
        ahead.is_loading = true;
        assert_eq!(ahead.next(1000), None);
        ahead.add(&(900..1000).rev().collect::<Vec<_>>());
        assert_eq!(ahead.next(1000), Some(900));
        ahead.add(&(800..900).rev().collect::<Vec<_>>());
        assert_eq!(ahead.next(1000), None);
        // The user came closer.
        assert_eq!(ahead.next(990), Some(800));
        ahead.add(&[]);
        assert_eq!(ahead.next(990), None);
    }
}
