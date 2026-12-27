use gettextrs::gettext;
use std::path::PathBuf;

use relm4::gtk::glib;
use tdlib_rs::enums::InputMessageReplyTo;
use tdlib_rs::types::{
    InputMessageReplyToExternalMessage, InputMessageReplyToMessage, InputTextQuote,
};

use super::attach::is_photo;
use super::edit::Edit;
use crate::components::custom_emoji::Places;
use crate::features::forward::Forward;
use crate::features::media::Preview;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ComposeTarget {
    pub message_id: i64,
    pub title: String,
    /// One line about the message.
    pub markup: String,
    /// The custom emoji in it.
    pub places: Places,
    /// The part of the message that a reply quotes.
    pub quote: Option<InputTextQuote>,
    /// The replied message's picture.
    pub image: Option<Preview>,
    /// The message's chat, when the reply goes to another one.
    pub from_chat_id: Option<i64>,
    /// Set when the message is edited, not replied to.
    pub edit: Option<Edit>,
    /// Set when messages are forwarded; `message_id` and the reply's fields are empty then.
    pub forward: Option<Forward>,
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
                    poll_option_id: String::new(),
                })
            }
            None => InputMessageReplyTo::Message(InputMessageReplyToMessage {
                message_id,
                quote,
                checklist_task_id: 0,
                poll_option_id: String::new(),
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
    Forward(ComposeTarget),
}

pub enum Event {
    Reply(ComposeTarget),
    Edit(ComposeTarget),
    Forward(ComposeTarget),
    Cancel,
    Sent,
    ReplyLoaded(ComposeTarget),
    ReplyGone(i64),
}

impl ComposerState {
    pub fn target(&self) -> Option<&ComposeTarget> {
        match self {
            Self::Idle => None,
            Self::Reply(target) | Self::Edit(target) | Self::Forward(target) => Some(target),
        }
    }

    pub fn is_editing(&self) -> bool {
        matches!(self, Self::Edit(_))
    }

    pub fn forward(&self) -> Option<&Forward> {
        self.target()?.forward.as_ref()
    }

    /// Something can be sent without any text.
    pub fn sends_alone(&self) -> bool {
        matches!(self, Self::Edit(_) | Self::Forward(_))
    }

    /// Whether the edited message's text stands above its media, where it can.
    pub fn is_text_above(&self) -> Option<bool> {
        self.target()?.edit.as_ref()?.is_text_above
    }

    pub fn toggle_text_place(&mut self) {
        if let Self::Edit(target) = self
            && let Some(edit) = target.edit.as_mut()
        {
            edit.is_text_above = edit.is_text_above.map(|is_above| !is_above);
        }
    }

    /// Returns whether the edited message takes another file.
    pub fn replace_file(&mut self, path: PathBuf) -> bool {
        let Self::Edit(target) = self else {
            return false;
        };
        let Some(edit) = target.edit.as_mut().filter(|edit| edit.media.is_some()) else {
            return false;
        };
        let text = if is_photo(&path) {
            gettext("New image")
        } else {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        target.markup = glib::markup_escape_text(&text).into();
        target.places = Places::default();
        edit.new_file = Some(path);
        true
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
            (_, Event::Forward(target)) => Self::Forward(target),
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
