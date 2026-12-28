//! One page of the messages that match the text and the filters.

use tdlib_rs::enums::{
    self, FoundChatMessages, MessageSender, MessageTopic, Messages, ReactionType,
};
use tdlib_rs::functions;
use tdlib_rs::types::Message;

use crate::libs::day_range::DayRange;
use crate::libs::tdlib::{self, TdError, call};

const PAGE_SIZE: i32 = 50;

#[derive(Debug)]
pub struct Page {
    pub messages: Vec<Message>,
    /// Where the next page starts: 0 after the last one.
    pub next: i64,
    /// Of all pages, where Telegram counts them.
    pub total: Option<i32>,
}

const NOT_FOUND: i32 = 404;

#[derive(Clone, Default)]
pub struct Search {
    /// Only in this topic of the group, or saved from this chat.
    pub topic: Option<MessageTopic>,
    /// Only with this tag, in Saved Messages.
    pub tag: Option<ReactionType>,
    pub query: String,
    pub sender: Option<MessageSender>,
    pub days: Option<DayRange>,
}

impl Search {
    pub fn is_empty(&self) -> bool {
        self.query.trim().is_empty()
            && self.sender.is_none()
            && self.days.is_none()
            && self.tag.is_none()
    }

    /// The messages from `from` on, or from the newest one with 0.
    pub async fn page(self, chat_id: i64, from: i64) -> Result<Page, TdError> {
        let mut from = from;
        // Telegram can't search by date in a chat, so the search starts at the last message of
        // the last day and stops before the first one.
        let mut is_exact = false;
        if from == 0
            && let Some(days) = &self.days
        {
            match last_message_by(chat_id, days.end()).await? {
                Some(message) => (from, is_exact) = (message.id, true),
                None => {
                    return Ok(Page {
                        messages: Vec::new(),
                        next: 0,
                        total: None,
                    });
                }
            }
        }

        loop {
            // One newer message: the page would start after `from` otherwise.
            let offset = if is_exact { -1 } else { 0 };
            let Page {
                messages: mut found,
                mut next,
                total,
            } = self.request(chat_id, from, offset).await?;
            if !is_exact && from != 0 {
                found.retain(|message| message.id < from);
            }
            if let Some(days) = &self.days {
                if found.iter().any(|message| message.date < days.start()) {
                    next = 0;
                }
                found.retain(|message| days.contains(message.date));
            }
            if !found.is_empty() || next == 0 || next == from {
                return Ok(Page {
                    messages: found,
                    next,
                    total: total.filter(|_| self.days.is_none()),
                });
            }
            (from, is_exact) = (next, false);
        }
    }

    async fn request(&self, chat_id: i64, from: i64, offset: i32) -> Result<Page, TdError> {
        let saved_id = match &self.topic {
            Some(MessageTopic::SavedMessages(saved)) => saved.saved_messages_topic_id,
            _ => 0,
        };
        if saved_id != 0 || self.tag.is_some() {
            let request = functions::search_saved_messages(
                saved_id,
                self.tag.clone(),
                self.query.clone(),
                from,
                offset,
                PAGE_SIZE,
                tdlib::client_id(),
            );
            let FoundChatMessages::FoundChatMessages(found) = call(request).await?;
            return Ok(page_of(found));
        }
        if self.query.trim().is_empty() && self.sender.is_none() && self.topic.is_none() {
            let history = functions::get_chat_history(
                chat_id,
                from,
                offset,
                PAGE_SIZE,
                false,
                tdlib::client_id(),
            );
            let Messages::Messages(found) = call(history).await?;
            let messages: Vec<Message> = found.messages.into_iter().flatten().collect();
            let next = messages.last().map_or(0, |message| message.id);
            return Ok(Page {
                messages,
                next,
                total: None,
            });
        }

        let FoundChatMessages::FoundChatMessages(found) = call(functions::search_chat_messages(
            chat_id,
            self.topic.clone(),
            self.query.clone(),
            self.sender.clone(),
            from,
            offset,
            PAGE_SIZE,
            None,
            tdlib::client_id(),
        ))
        .await?;
        Ok(page_of(found))
    }
}

fn page_of(found: tdlib_rs::types::FoundChatMessages) -> Page {
    Page {
        messages: found.messages,
        next: found.next_from_message_id,
        total: Some(found.total_count).filter(|total| *total >= 0),
    }
}

/// The first message of a day or after it.
pub async fn first_message_of(chat_id: i64, days: &DayRange) -> Result<Option<i64>, TdError> {
    let Some(before) = last_message_by(chat_id, days.start() - 1).await? else {
        let last = last_message_by(chat_id, days.end()).await?;
        return Ok(last.map(|message| message.id));
    };
    let next = functions::get_chat_history(chat_id, before.id, -1, 2, false, tdlib::client_id());
    let Messages::Messages(found) = call(next).await?;
    let newest = found.messages.into_iter().flatten().next();
    Ok(Some(newest.map_or(before.id, |message| message.id)))
}

pub async fn last_message_by(chat_id: i64, date: i32) -> Result<Option<Message>, TdError> {
    let found = functions::get_chat_message_by_date(chat_id, date, tdlib::client_id()).await;
    match found {
        Ok(enums::Message::Message(message)) => Ok(Some(message)),
        Err(error) if error.code == NOT_FOUND => Ok(None),
        Err(error) => Err(error.into()),
    }
}
