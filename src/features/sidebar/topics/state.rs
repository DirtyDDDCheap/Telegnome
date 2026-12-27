//! The topics of the open group, kept up to date with what Telegram tells about them.

use tdlib_rs::enums::{MessageTopic, Update};
use tdlib_rs::types::{ForumTopic, Message};

#[derive(Default)]
pub struct Topics {
    /// Pinned ones in the order Telegram gave them, then the rest in any order.
    list: Vec<ForumTopic>,
}

/// What an update asks for.
#[derive(Debug, PartialEq)]
pub enum Change {
    None,
    /// The topic's row has to be drawn again.
    Row(i32),
    /// The topic is new, or only Telegram knows how it looks now.
    Stale(i32),
    /// The order of the pinned topics changed.
    List,
}

impl Topics {
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn is_general_hidden(&self) -> bool {
        self.list
            .iter()
            .any(|topic| topic.info.is_general && topic.info.is_hidden)
    }

    pub fn set(&mut self, topic: ForumTopic) {
        let id = topic.info.forum_topic_id;
        match self.get_mut(id) {
            Some(known) => *known = topic,
            None => self.list.push(topic),
        }
    }

    pub fn remove(&mut self, id: i32) {
        self.list.retain(|topic| topic.info.forum_topic_id != id);
    }

    pub fn get(&self, id: i32) -> Option<&ForumTopic> {
        self.list
            .iter()
            .find(|topic| topic.info.forum_topic_id == id)
    }

    fn get_mut(&mut self, id: i32) -> Option<&mut ForumTopic> {
        self.list
            .iter_mut()
            .find(|topic| topic.info.forum_topic_id == id)
    }

    /// The topics to show with their places: the higher, the further up.
    pub fn shown(&self) -> impl Iterator<Item = (i64, &ForumTopic)> {
        let pinned = self.list.iter().filter(|topic| topic.is_pinned).count() as i64;
        let mut above = pinned;
        self.list
            .iter()
            .filter(|topic| !topic.info.is_hidden)
            .map(move |topic| {
                if topic.is_pinned {
                    above -= 1;
                    return (i64::MAX - pinned + above, topic);
                }
                (last_date(topic), topic)
            })
    }

    pub fn apply(&mut self, chat_id: i64, update: &Update) -> Change {
        match update {
            Update::NewMessage(u) if u.message.chat_id == chat_id => self.on_message(&u.message),
            Update::MessageSendSucceeded(u) if u.message.chat_id == chat_id => {
                self.on_message(&u.message)
            }
            Update::ForumTopicInfo(u) if u.info.chat_id == chat_id => {
                let id = u.info.forum_topic_id;
                match self.get_mut(id) {
                    Some(topic) => {
                        topic.info = u.info.clone();
                        Change::Row(id)
                    }
                    None => Change::Stale(id),
                }
            }
            Update::ForumTopic(u) if u.chat_id == chat_id => {
                let id = u.forum_topic_id;
                let Some(topic) = self.get_mut(id) else {
                    return Change::Stale(id);
                };
                let was_pinned = std::mem::replace(&mut topic.is_pinned, u.is_pinned);
                let was_read = std::mem::replace(
                    &mut topic.last_read_inbox_message_id,
                    u.last_read_inbox_message_id,
                );
                topic.last_read_outbox_message_id = u.last_read_outbox_message_id;
                topic.unread_mention_count = u.unread_mention_count;
                topic.unread_reaction_count = u.unread_reaction_count;
                topic.notification_settings = u.notification_settings.clone();
                topic.draft_message = u.draft_message.clone();
                if was_pinned != u.is_pinned {
                    return Change::List;
                }
                // The update doesn't tell how many messages are left to read.
                let last_id = topic.last_message.as_ref().map_or(0, |message| message.id);
                if u.last_read_inbox_message_id >= last_id {
                    topic.unread_count = 0;
                } else if was_read != u.last_read_inbox_message_id {
                    return Change::Stale(id);
                }
                Change::Row(id)
            }
            Update::MessageContent(u) if u.chat_id == chat_id => {
                self.with_last_message(&[u.message_id], |topic| {
                    if let Some(message) = &mut topic.last_message {
                        message.content = u.new_content.clone();
                    }
                    Change::Row(topic.info.forum_topic_id)
                })
            }
            Update::DeleteMessages(u) if u.chat_id == chat_id && u.is_permanent => self
                .with_last_message(&u.message_ids, |topic| {
                    Change::Stale(topic.info.forum_topic_id)
                }),
            _ => Change::None,
        }
    }

    fn on_message(&mut self, message: &Message) -> Change {
        let Some(MessageTopic::Forum(place)) = &message.topic_id else {
            return Change::None;
        };
        let id = place.forum_topic_id;
        let Some(topic) = self.get_mut(id) else {
            return Change::Stale(id);
        };
        let last_id = topic.last_message.as_ref().map_or(0, |last| last.id);
        if message.id < last_id || message.scheduling_state.is_some() {
            return Change::None;
        }
        if !message.is_outgoing
            && message.id > last_id
            && message.id > topic.last_read_inbox_message_id
        {
            topic.unread_count += 1;
        }
        topic.last_message = Some(message.clone());
        Change::Row(id)
    }

    fn with_last_message(
        &mut self,
        ids: &[i64],
        change: impl FnOnce(&mut ForumTopic) -> Change,
    ) -> Change {
        self.list
            .iter_mut()
            .find(|topic| {
                let last = topic.last_message.as_ref();
                last.is_some_and(|message| ids.contains(&message.id))
            })
            .map_or(Change::None, change)
    }
}

fn last_date(topic: &ForumTopic) -> i64 {
    let message = topic.last_message.as_ref().map(|message| message.date);
    let draft = topic.draft_message.as_ref().map(|draft| draft.date);
    let date = message.max(draft).unwrap_or(topic.info.creation_date);
    i64::from(date)
}

#[cfg(all(test, feature = "bench"))]
mod tests {
    use super::*;
    use crate::bench::fixtures;
    use tdlib_rs::enums::MessageSender;
    use tdlib_rs::types::{
        ChatNotificationSettings, ForumTopicInfo, MessageSenderUser, MessageTopicForum,
        UpdateDeleteMessages, UpdateNewMessage,
    };

    const CHAT: i64 = -100;

    fn topic(id: i32, last_message_id: i64, is_pinned: bool) -> ForumTopic {
        ForumTopic {
            info: ForumTopicInfo {
                chat_id: CHAT,
                forum_topic_id: id,
                name: "Topic".into(),
                icon: Default::default(),
                creation_date: 0,
                creator_id: MessageSender::User(MessageSenderUser { user_id: 1 }),
                is_general: id == 1,
                is_outgoing: false,
                is_closed: false,
                is_hidden: false,
                is_name_implicit: false,
            },
            last_message: Some(message(last_message_id, id)),
            order: 0,
            is_pinned,
            unread_count: 0,
            last_read_inbox_message_id: last_message_id,
            last_read_outbox_message_id: 0,
            unread_mention_count: 0,
            unread_reaction_count: 0,
            unread_poll_vote_count: 0,
            notification_settings: ChatNotificationSettings::default(),
            draft_message: None,
        }
    }

    fn message(id: i64, topic_id: i32) -> Message {
        Message {
            date: id as i32,
            topic_id: Some(in_topic(topic_id)),
            ..fixtures::message(CHAT, id, "Hello")
        }
    }

    fn order(topics: &Topics) -> Vec<i32> {
        let mut shown: Vec<_> = topics.shown().collect();
        shown.sort_by_key(|(place, _)| std::cmp::Reverse(*place));
        shown.iter().map(|(_, t)| t.info.forum_topic_id).collect()
    }

    #[test]
    fn pinned_topics_stay_above_the_latest_ones() {
        let mut topics = Topics::default();
        for known in [
            topic(1, 5, true),
            topic(2, 3, true),
            topic(3, 10, false),
            topic(4, 20, false),
        ] {
            topics.set(known);
        }
        assert_eq!(order(&topics), [1, 2, 4, 3]);

        let update = Update::NewMessage(UpdateNewMessage {
            message: message(30, 3),
        });
        assert_eq!(topics.apply(CHAT, &update), Change::Row(3));
        assert_eq!(order(&topics), [1, 2, 3, 4]);
        assert_eq!(topics.get(3).unwrap().unread_count, 1);
        assert_eq!(topics.apply(-200, &update), Change::None);
    }

    #[test]
    fn a_deleted_last_message_asks_for_the_one_before() {
        let mut topics = Topics::default();
        topics.set(topic(1, 5, false));
        let delete = |id| {
            Update::DeleteMessages(UpdateDeleteMessages {
                chat_id: CHAT,
                message_ids: vec![id],
                is_permanent: true,
                from_cache: false,
            })
        };
        assert_eq!(topics.apply(CHAT, &delete(4)), Change::None);
        assert_eq!(topics.apply(CHAT, &delete(5)), Change::Stale(1));
    }

    fn in_topic(id: i32) -> MessageTopic {
        MessageTopic::Forum(MessageTopicForum { forum_topic_id: id })
    }
}
