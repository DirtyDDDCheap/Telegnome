//! What plays before and after a song or voice message: the others of its chat, by age.

use std::collections::BTreeMap;

use relm4::gtk::glib;
use tdlib_rs::enums::{FoundChatMessages, MessageTopic, SearchMessagesFilter};
use tdlib_rs::functions;
use tdlib_rs::types::Message;

use super::Track;
use crate::libs::tdlib::{self, TdError, call};

const PAGE_SIZE: i32 = 100;
/// More are fetched once fewer than this are left on a side.
const MARGIN: usize = 3;

/// Where a sound is from: a message, and the comments it was opened in.
#[derive(Clone, Debug, PartialEq)]
pub struct Origin {
    pub chat_id: i64,
    pub message_id: i64,
    pub topic: Option<MessageTopic>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Order {
    /// From old to new, as they stand in the chat.
    #[default]
    Normal,
    Reversed,
    Shuffled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Older,
    Newer,
}

/// By message id. Voice messages don't mix with songs.
#[derive(Default)]
pub struct Queue {
    tracks: BTreeMap<i64, Track>,
    has_oldest: bool,
    /// Shuffled songs that had their turn, the last one at the end.
    played: Vec<i64>,
}

impl Queue {
    pub fn start(track: Track, message_id: i64) -> Self {
        Self {
            tracks: BTreeMap::from([(message_id, track)]),
            ..Self::default()
        }
    }

    pub fn tracks(&self) -> impl DoubleEndedIterator<Item = &Track> {
        self.tracks.values()
    }

    pub fn len(&self) -> usize {
        self.tracks.len()
    }

    pub fn get(&self, message_id: i64) -> Option<&Track> {
        self.tracks.get(&message_id)
    }

    pub fn add(&mut self, tracks: impl IntoIterator<Item = (i64, Track)>) {
        for (id, track) in tracks {
            self.tracks.entry(id).or_insert(track);
        }
    }

    pub fn remove(&mut self, message_id: i64) {
        self.tracks.remove(&message_id);
        self.played.retain(|id| *id != message_id);
    }

    pub fn set_oldest_known(&mut self) {
        self.has_oldest = true;
    }

    pub fn forget_played(&mut self) {
        self.played.clear();
    }

    /// The sides that run out soon. New messages may arrive, so the newer one is never complete.
    pub fn missing(&self, message_id: i64) -> Vec<Side> {
        let mut sides = Vec::new();
        if !self.has_oldest && self.tracks.range(..message_id).count() < MARGIN {
            sides.push(Side::Older);
        }
        if self.tracks.range(message_id + 1..).count() < MARGIN {
            sides.push(Side::Newer);
        }
        sides
    }

    /// The message to fetch from on a side.
    pub fn edge(&self, side: Side) -> Option<i64> {
        match side {
            Side::Older => self.tracks.keys().next(),
            Side::Newer => self.tracks.keys().next_back(),
        }
        .copied()
    }

    /// What plays after `message_id`, without starting over at the end.
    pub fn after(&self, message_id: i64, order: Order) -> Option<i64> {
        match order {
            Order::Normal => self.newer(message_id),
            Order::Reversed => self.older(message_id),
            Order::Shuffled => {
                let rest: Vec<i64> = self
                    .tracks
                    .keys()
                    .copied()
                    .filter(|id| *id != message_id && !self.played.contains(id))
                    .collect();
                pick(&rest)
            }
        }
    }

    pub fn before(&self, message_id: i64, order: Order) -> Option<i64> {
        match order {
            Order::Normal => self.older(message_id),
            Order::Reversed => self.newer(message_id),
            Order::Shuffled => self.played.last().copied(),
        }
    }

    /// Where the queue starts over.
    pub fn first(&self, order: Order) -> Option<i64> {
        match order {
            Order::Normal => self.edge(Side::Older),
            Order::Reversed => self.edge(Side::Newer),
            Order::Shuffled => pick(&self.tracks.keys().copied().collect::<Vec<_>>()),
        }
    }

    pub fn last(&self, order: Order) -> Option<i64> {
        match order {
            Order::Normal => self.edge(Side::Newer),
            Order::Reversed => self.edge(Side::Older),
            Order::Shuffled => pick(&self.tracks.keys().copied().collect::<Vec<_>>()),
        }
    }

    /// Notes for [`Order::Shuffled`] that the next one plays now.
    pub fn leave(&mut self, message_id: i64) {
        self.played.push(message_id);
    }

    pub fn go_back(&mut self) {
        self.played.pop();
    }

    fn newer(&self, message_id: i64) -> Option<i64> {
        self.tracks
            .range(message_id + 1..)
            .next()
            .map(|(id, _)| *id)
    }

    fn older(&self, message_id: i64) -> Option<i64> {
        self.tracks
            .range(..message_id)
            .next_back()
            .map(|(id, _)| *id)
    }
}

fn pick(ids: &[i64]) -> Option<i64> {
    let count = i32::try_from(ids.len()).ok().filter(|count| *count > 0)?;
    ids.get(usize::try_from(glib::random_int_range(0, count)).ok()?)
        .copied()
}

/// A page of the chat's songs or voice messages next to a message, newest first.
pub async fn fetch(
    origin: Origin,
    from_message_id: i64,
    side: Side,
    is_music: bool,
) -> Result<Vec<Message>, TdError> {
    let filter = if is_music {
        SearchMessagesFilter::Audio
    } else {
        SearchMessagesFilter::VoiceAndVideoNote
    };
    let offset = match side {
        Side::Older => 0,
        Side::Newer => 1 - PAGE_SIZE,
    };
    let FoundChatMessages::FoundChatMessages(found) = call(functions::search_chat_messages(
        origin.chat_id,
        origin.topic,
        String::new(),
        None,
        from_message_id,
        offset,
        PAGE_SIZE,
        Some(filter),
        tdlib::client_id(),
    ))
    .await?;
    Ok(found.messages)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queue(ids: &[i64]) -> Queue {
        let mut queue = Queue::default();
        queue.add(ids.iter().map(|id| (*id, Track::default())));
        queue
    }

    #[test]
    fn plays_from_old_to_new() {
        let queue = queue(&[30, 10, 20]);
        assert_eq!(queue.after(10, Order::Normal), Some(20));
        assert_eq!(queue.before(20, Order::Normal), Some(10));
        assert_eq!(queue.after(30, Order::Normal), None);
        assert_eq!(queue.first(Order::Normal), Some(10));
        assert_eq!(queue.after(20, Order::Reversed), Some(10));
        assert_eq!(queue.first(Order::Reversed), Some(30));
    }

    #[test]
    fn shuffled_plays_each_once() {
        let mut queue = queue(&[1, 2, 3, 4]);
        let mut id = 1;
        let mut order = vec![id];
        while let Some(next) = queue.after(id, Order::Shuffled) {
            queue.leave(id);
            id = next;
            order.push(id);
        }
        order.sort_unstable();
        assert_eq!(order, [1, 2, 3, 4]);
        assert!(queue.before(id, Order::Shuffled).is_some());
    }

    #[test]
    fn fetches_the_side_that_runs_out() {
        let mut queue = queue(&[1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(queue.missing(2), [Side::Older]);
        assert_eq!(queue.missing(4), []);
        assert_eq!(queue.missing(7), [Side::Newer]);
        queue.set_oldest_known();
        assert_eq!(queue.missing(2), []);
    }

    #[test]
    fn a_deleted_message_is_skipped() {
        let mut queue = queue(&[1, 2, 3]);
        queue.remove(2);
        assert_eq!(queue.after(1, Order::Normal), Some(3));
        assert_eq!(queue.after(2, Order::Normal), Some(3));
    }
}
