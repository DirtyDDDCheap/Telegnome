use tdlib_rs::enums::InputMessageReplyTo;
use tdlib_rs::types::{
    File, InputMessageReplyToExternalMessage, InputMessageReplyToMessage, InputTextQuote,
};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ComposeTarget {
    pub message_id: i64,
    pub title: String,
    pub text: String,
    /// The part of the message that a reply quotes.
    pub quote: Option<InputTextQuote>,
    /// The replied message's picture.
    pub image: Option<File>,
    /// The message's chat, when the reply goes to another one.
    pub from_chat_id: Option<i64>,
}

impl ComposeTarget {
    fn reply_to(&self) -> InputMessageReplyTo {
        let (message_id, quote) = (self.message_id, self.quote.clone());
        match self.from_chat_id {
            Some(chat_id) => {
                InputMessageReplyTo::ExternalMessage(InputMessageReplyToExternalMessage {
                    chat_id,
                    message_id,
                    quote,
                    checklist_task_id: 0,
                })
            }
            None => InputMessageReplyTo::Message(InputMessageReplyToMessage {
                message_id,
                quote,
                checklist_task_id: 0,
            }),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum ComposerState {
    #[default]
    Idle,
    Reply(ComposeTarget),
    Edit(ComposeTarget),
}

pub enum Event {
    Reply(ComposeTarget),
    Edit(ComposeTarget),
    Cancel,
    Sent,
    ReplyLoaded(ComposeTarget),
    ReplyGone(i64),
}

impl ComposerState {
    pub fn target(&self) -> Option<&ComposeTarget> {
        match self {
            Self::Idle => None,
            Self::Reply(target) | Self::Edit(target) => Some(target),
        }
    }

    pub fn is_editing(&self) -> bool {
        matches!(self, Self::Edit(_))
    }

    pub fn reply_to(&self) -> Option<InputMessageReplyTo> {
        match self {
            Self::Reply(target) => Some(target.reply_to()),
            _ => None,
        }
    }

    pub fn next(self, event: Event) -> Self {
        match (self, event) {
            (_, Event::Reply(target)) => Self::Reply(target),
            (_, Event::Edit(target)) => Self::Edit(target),
            (_, Event::Cancel | Event::Sent) => Self::Idle,
            (Self::Reply(waiting), Event::ReplyLoaded(loaded))
                if waiting.message_id == loaded.message_id =>
            {
                Self::Reply(loaded)
            }
            (Self::Reply(waiting), Event::ReplyGone(message_id))
                if waiting.message_id == message_id =>
            {
                Self::Idle
            }
            (state, Event::ReplyLoaded(_) | Event::ReplyGone(_)) => state,
        }
    }
}
