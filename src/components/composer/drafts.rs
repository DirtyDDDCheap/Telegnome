use tdlib_rs::enums::{self, DraftMessageContent, InputMessageReplyTo, MessageTopic};
use tdlib_rs::functions;
use tdlib_rs::types::{DraftMessage, DraftMessageContentText, Error, FormattedText};

/// What the message box holds until it is sent.
#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub text: FormattedText,
    pub reply_to: Option<InputMessageReplyTo>,
    /// 0 for none.
    pub effect_id: i64,
}

pub enum DraftChange {
    Clear,
    Set(Draft),
}

/// What leaving the chat does to its stored draft. Edit mode is never a draft. One that is as
/// it was `restored` stays: storing it again would give it a new date and move the chat up the
/// list.
pub fn draft_change(
    restored: Option<&Draft>,
    is_editing: bool,
    draft: Draft,
    has_stored_draft: bool,
) -> Option<DraftChange> {
    if is_editing {
        return None;
    }
    if draft.text.text.is_empty() {
        return has_stored_draft.then_some(DraftChange::Clear);
    }
    (restored != Some(&draft)).then_some(DraftChange::Set(draft))
}

pub fn restore_of(draft: DraftMessage) -> Option<Draft> {
    let DraftMessage {
        reply_to,
        content: DraftMessageContent::Text(content),
        effect_id,
        ..
    } = draft
    else {
        return None;
    };

    let reply_to = reply_to.filter(|reply| !matches!(reply, InputMessageReplyTo::Story(_)));
    Some(Draft {
        text: content.text,
        reply_to,
        effect_id,
    })
}

/// The text goes through the Markdown parser, so other Telegram clients see its formatting.
pub async fn store_draft(
    chat_id: i64,
    topic: Option<MessageTopic>,
    change: DraftChange,
    id: i32,
) -> Result<(), Error> {
    let draft = match change {
        DraftChange::Clear => None,
        DraftChange::Set(draft) => Some(DraftMessage {
            reply_to: draft.reply_to,
            date: i32::try_from(relm4::gtk::glib::real_time() / 1_000_000).unwrap_or_default(),
            content: DraftMessageContent::Text(DraftMessageContentText {
                text: parse_markdown(draft.text, id).await,
                link_preview_options: None,
            }),
            effect_id: draft.effect_id,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(text: &str, effect_id: i64) -> Draft {
        Draft {
            text: FormattedText {
                text: text.to_owned(),
                entities: Vec::new(),
            },
            reply_to: None,
            effect_id,
        }
    }

    #[test]
    fn only_a_changed_draft_is_stored() {
        let old = draft("Hello", 7);
        assert!(draft_change(Some(&old), false, old.clone(), true).is_none());
        assert!(draft_change(Some(&old), true, draft("Hi", 0), true).is_none());
        let other_effect = draft_change(Some(&old), false, draft("Hello", 0), true);
        assert!(matches!(other_effect, Some(DraftChange::Set(new)) if new.effect_id == 0));
        let emptied = draft_change(Some(&old), false, draft("", 7), true);
        assert!(matches!(emptied, Some(DraftChange::Clear)));
        assert!(draft_change(None, false, draft("", 0), false).is_none());
    }
}
