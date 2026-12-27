use tdlib_rs::enums::{self, DraftMessageContent, InputMessageReplyTo, MessageTopic};
use tdlib_rs::functions;
use tdlib_rs::types::{DraftMessage, DraftMessageContentText, Error, FormattedText};

use crate::libs::tdlib;

pub enum DraftChange {
    Clear,
    Set {
        text: FormattedText,
        reply_to: Option<InputMessageReplyTo>,
    },
}

#[derive(Debug, Default, PartialEq)]
pub enum DraftState {
    #[default]
    None,
    /// Storing it again would give it a new date and move the chat up the list.
    Restored {
        text: FormattedText,
        reply_to: Option<InputMessageReplyTo>,
    },
}

/// What leaving the chat does to its stored draft. Edit mode is never a draft.
pub fn draft_change(
    draft: &DraftState,
    is_editing: bool,
    text: FormattedText,
    reply_to: Option<InputMessageReplyTo>,
    has_stored_draft: bool,
) -> Option<DraftChange> {
    if is_editing {
        return None;
    }
    if text.text.is_empty() {
        return has_stored_draft.then_some(DraftChange::Clear);
    }

    let current = DraftState::Restored { text, reply_to };
    if *draft == current {
        return None;
    }
    let DraftState::Restored { text, reply_to } = current else {
        return None;
    };
    Some(DraftChange::Set { text, reply_to })
}

/// A stored draft's text and the message it replies to.
pub struct Restore {
    pub text: FormattedText,
    pub reply_to: Option<InputMessageReplyTo>,
}

pub fn restore_of(draft: DraftMessage) -> Option<Restore> {
    let DraftMessage {
        reply_to,
        content: DraftMessageContent::Text(content),
        ..
    } = draft
    else {
        return None;
    };

    let reply_to = reply_to.filter(|reply| !matches!(reply, InputMessageReplyTo::Story(_)));
    Some(Restore {
        text: content.text,
        reply_to,
    })
}

/// The text goes through the Markdown parser, so other Telegram clients see its formatting.
pub async fn store_draft(
    chat_id: i64,
    topic: Option<MessageTopic>,
    change: DraftChange,
) -> Result<(), Error> {
    let id = tdlib::client_id();
    let draft = match change {
        DraftChange::Clear => None,
        DraftChange::Set { text, reply_to } => Some(DraftMessage {
            reply_to,
            date: i32::try_from(relm4::gtk::glib::real_time() / 1_000_000).unwrap_or_default(),
            content: DraftMessageContent::Text(DraftMessageContentText {
                text: parse_markdown(text, id).await,
                link_preview_options: None,
            }),
            effect_id: 0,
            suggested_post_info: None,
        }),
    };

    functions::set_chat_draft_message(chat_id, topic, draft, id).await
}

/// Also formats typed `**bold**`, `__italic__`, `` `code` `` and `[text](url)`; on error sends
/// the text as is.
pub async fn parse_markdown(text: FormattedText, client_id: i32) -> FormattedText {
    match functions::parse_markdown(text.clone(), client_id).await {
        Ok(enums::FormattedText::FormattedText(parsed)) => parsed,
        Err(_) => text,
    }
}
