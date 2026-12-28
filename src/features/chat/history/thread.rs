//! A part of a group's messages: the comments of a channel post in the channel's discussion
//! group, or a topic. Also the messages saved from one chat.

use tdlib_rs::enums::{self, MessageSource, MessageTopic, SavedMessagesTopicType};
use tdlib_rs::types::{
    DraftMessage, Error, ForumTopic, ForumTopicInfo, MessageThreadInfo, MessageTopicForum,
    MessageTopicSavedMessages, MessageTopicThread, SavedMessagesTopic,
};

use super::paging::splice_rows;
use super::*;
use crate::features::chat::trail::Place;

#[derive(Clone, Debug)]
pub enum Kind {
    /// Of the post in its channel.
    Comments {
        channel_id: i64,
        post_id: i64,
    },
    Topic(ForumTopicInfo),
    Saved(SavedMessagesTopicType),
}

#[derive(Clone, Debug)]
pub struct Thread {
    /// The group.
    pub chat_id: i64,
    pub kind: Kind,
    /// That of the topic, or of the post in the group.
    pub id: i64,
    /// The post as the group has it, newest first: an album has several messages.
    pub post: Vec<Message>,
    pub count: i32,
    pub unread_count: i32,
    pub last_read_id: i64,
    pub last_message_id: i64,
    pub draft: Option<DraftMessage>,
}

pub fn forum_topic(id: i32) -> MessageTopic {
    MessageTopic::Forum(MessageTopicForum { forum_topic_id: id })
}

impl Thread {
    pub async fn load(channel_id: i64, post_id: i64) -> Result<Self, Error> {
        let client_id = tdlib::client_id();
        let enums::MessageThreadInfo::MessageThreadInfo(info) =
            functions::get_message_thread(channel_id, post_id, client_id).await?;
        // Makes sure that TDLib has told about the group.
        functions::get_chat(info.chat_id, client_id).await?;
        Ok(Self::new(channel_id, post_id, info))
    }

    pub fn new(channel_id: i64, post_id: i64, info: MessageThreadInfo) -> Self {
        let replies = info.reply_info.unwrap_or_default();
        Self {
            chat_id: info.chat_id,
            id: info.message_thread_id,
            kind: Kind::Comments {
                channel_id,
                post_id,
            },
            post: info.messages,
            count: replies.reply_count,
            unread_count: info.unread_message_count,
            last_read_id: replies.last_read_inbox_message_id,
            last_message_id: replies.last_message_id,
            draft: info.draft_message,
        }
    }

    pub async fn load_topic(chat_id: i64, topic_id: i32) -> Result<Self, Error> {
        let request = functions::get_forum_topic(chat_id, topic_id, tdlib::client_id());
        let enums::ForumTopic::ForumTopic(topic) = request.await?;
        Ok(Self::of_topic(topic))
    }

    pub fn of_topic(topic: ForumTopic) -> Self {
        Self {
            chat_id: topic.info.chat_id,
            id: i64::from(topic.info.forum_topic_id),
            kind: Kind::Topic(topic.info),
            post: Vec::new(),
            count: 0,
            unread_count: topic.unread_count,
            last_read_id: topic.last_read_inbox_message_id,
            last_message_id: topic.last_message.map_or(0, |message| message.id),
            draft: topic.draft_message,
        }
    }

    pub fn of_saved(own_id: i64, saved: &SavedMessagesTopic) -> Self {
        let last_id = saved.last_message.as_ref().map_or(0, |last| last.id);
        Self {
            chat_id: own_id,
            id: saved.id,
            kind: Kind::Saved(saved.r#type.clone()),
            post: Vec::new(),
            count: 0,
            unread_count: 0,
            last_read_id: last_id,
            last_message_id: last_id,
            draft: None,
        }
    }

    pub fn topic(&self) -> MessageTopic {
        match &self.kind {
            Kind::Comments { .. } => MessageTopic::Thread(MessageTopicThread {
                message_thread_id: self.id,
            }),
            Kind::Topic(info) => forum_topic(info.forum_topic_id),
            Kind::Saved(_) => MessageTopic::SavedMessages(MessageTopicSavedMessages {
                saved_messages_topic_id: self.id,
            }),
        }
    }

    /// A chat of its own within the chat, unlike comments.
    pub fn is_topic(&self) -> bool {
        !matches!(self.kind, Kind::Comments { .. })
    }

    pub fn saved_from(&self) -> Option<&SavedMessagesTopicType> {
        match &self.kind {
            Kind::Saved(source) => Some(source),
            _ => None,
        }
    }

    pub fn is_notes(&self) -> bool {
        matches!(self.saved_from(), Some(SavedMessagesTopicType::MyNotes))
    }

    pub fn forum_topic(&self) -> Option<&ForumTopicInfo> {
        match &self.kind {
            Kind::Topic(info) => Some(info),
            Kind::Comments { .. } | Kind::Saved(_) => None,
        }
    }

    /// Where it is in the back button's trail.
    pub fn place(&self) -> Place {
        match &self.kind {
            &Kind::Comments {
                channel_id,
                post_id,
            } => Place::Comments {
                chat_id: channel_id,
                message_id: post_id,
            },
            Kind::Topic(info) => Place::Topic {
                chat_id: info.chat_id,
                topic_id: info.forum_topic_id,
            },
            Kind::Saved(_) => Place::Saved(self.id),
        }
    }

    pub(super) fn is_post(&self, message_id: i64) -> bool {
        if self.is_topic() {
            return false;
        }
        message_id == self.id || self.post.iter().any(|message| message.id == message_id)
    }

    fn has(&self, message: &Message) -> bool {
        message.topic_id == Some(self.topic())
            || self.is_post(message.id)
            // A note on its way.
            || self.is_notes() && message.topic_id.is_none() && message.forward_info.is_none()
    }
}

impl MessageHistory {
    /// Opens at the first unread message; at the post, when no comment was read yet.
    pub(super) fn open_thread(&mut self, thread: Arc<Thread>, sender: &ComponentSender<Self>) {
        self.close(sender);
        let (chat_id, post_id) = (thread.chat_id, thread.id);
        let (last_read_id, unread_count) = (thread.last_read_id, thread.unread_count);
        let is_unread = thread.last_message_id > last_read_id;
        let is_topic = thread.is_topic();
        self.chat_id = Some(chat_id);
        self.newest_comment_id = thread.last_message_id;
        self.thread = Some(thread);
        self.generation += 1;
        self.load_waiting(sender);
        self.begin_translation();

        if last_read_id == 0 && !is_topic {
            self.jump_to(post_id, sender);
        } else if is_unread && last_read_id != 0 {
            self.open_at_unread(last_read_id, unread_count, sender);
        } else {
            self.load_older(sender);
        }
    }

    pub(super) fn is_shown_here(&self, message: &Message) -> bool {
        self.chat_id == Some(message.chat_id)
            && !self.is_fixed
            && self.is_schedule == message.scheduling_state.is_some()
            && self
                .thread
                .as_ref()
                .is_none_or(|thread| thread.has(message))
    }

    /// The post goes above the first comments: TDLib's thread history may leave it out.
    pub(super) fn insert_post(&mut self, sender: &ComponentSender<Self>) {
        let Some(thread) = self.thread.clone() else {
            return;
        };
        let loaded = self.message_ids();
        let missing: Vec<Message> = thread
            .post
            .iter()
            .filter(|message| !loaded.contains(&message.id))
            .cloned()
            .collect();
        if !missing.is_empty() {
            self.insert_messages(0, &missing, sender);
        }
        self.has_more = false;
    }

    pub(super) fn last_read_id(&self) -> i64 {
        if let Some(thread) = &self.thread {
            return thread.last_read_id;
        }
        let store = self.store.borrow();
        self.chat_id
            .and_then(|id| store.chats.get(&id))
            .map_or(0, |chat| chat.last_read_inbox_message_id)
    }

    pub(super) fn mark_read(&self, message_ids: Vec<i64>) {
        let Some(chat_id) = self
            .chat_id
            .filter(|_| !self.is_schedule && !self.is_preview)
        else {
            return;
        };
        let source = self.thread.as_ref().map(|thread| match thread.kind {
            Kind::Comments { .. } => MessageSource::MessageThreadHistory,
            Kind::Topic(_) => MessageSource::ForumTopicHistory,
            Kind::Saved(_) => MessageSource::ChatHistory,
        });
        relm4::spawn(async move {
            let id = tdlib::client_id();
            let _ = functions::view_messages(chat_id, message_ids, source, true, id).await;
        });
    }

    /// Views and comments change without replacing the row, which would cost the list its
    /// place. Returns whether the row has to be replaced after all.
    pub(super) fn set_stats(&self, message_id: i64, stats: Stats) -> bool {
        let Some((position, row)) = self.find_row(message_id) else {
            return false;
        };
        let had_comments = row.stats.borrow().comments.is_some();
        let has_comments = stats.comments.is_some();
        if *row.stats.borrow() == stats {
            return false;
        }
        row.stats.replace(stats);
        if had_comments != has_comments {
            return true;
        }
        if let Some(shown) = self.row_at(self.album_run(position).start) {
            jump::activate_row(&self.messages.view, shown.id, STATS_ACTION);
        }
        false
    }

    /// Draws a row again whose shape changed, with the rest of its album.
    pub(super) fn redraw_row(&self, message_id: i64) {
        let rows = self.album_rows(message_id);
        if let Some(first) = rows.first()
            && let Some((position, _)) = self.find_row(first.id)
        {
            splice_rows(&self.messages, position, rows.len() as u32, rows);
        }
    }
}
