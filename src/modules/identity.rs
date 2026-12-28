use gettextrs::gettext;
use tdlib_rs::enums::EmojiStatusType;
use tdlib_rs::types::{EmojiStatus, VerificationStatus};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Special {
    SavedMessages,
    Replies,
    DeletedAccount,
    Archive,
    /// In Saved Messages: what the user wrote, and what nobody knows the author of.
    MyNotes,
    AuthorHidden,
}

impl Special {
    pub fn name(self) -> String {
        match self {
            Special::SavedMessages => gettext("Saved Messages"),
            Special::Replies => gettext("Replies"),
            Special::DeletedAccount => gettext("Deleted Account"),
            Special::Archive => gettext("Archived Chats"),
            Special::MyNotes => gettext("My Notes"),
            Special::AuthorHidden => gettext("Author Hidden"),
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Special::SavedMessages => "ggram-star-symbolic",
            Special::Replies => "ggram-reply-symbolic",
            Special::DeletedAccount => "ggram-person-symbolic",
            Special::Archive => "ggram-archive-symbolic",
            Special::MyNotes => "ggram-edit-symbolic",
            Special::AuthorHidden => "ggram-person-symbolic",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Identity {
    Fake,
    Scam,
    /// The custom emoji picked by the user, or by a channel, to stand beside the name.
    Emoji {
        id: i64,
        is_verified: bool,
    },
    Premium,
    Verified,
}

impl Identity {
    pub fn emoji_id(self) -> Option<i64> {
        match self {
            Identity::Emoji { id, .. } => Some(id),
            _ => None,
        }
    }
}

pub fn identity_of(
    status: Option<&VerificationStatus>,
    emoji: Option<&EmojiStatus>,
    is_premium: bool,
) -> Option<Identity> {
    let is_verified = status.is_some_and(|s| s.is_verified);
    match (status, emoji) {
        (Some(s), _) if s.is_fake => Some(Identity::Fake),
        (Some(s), _) if s.is_scam => Some(Identity::Scam),
        (_, Some(emoji)) => Some(Identity::Emoji {
            id: match &emoji.r#type {
                EmojiStatusType::CustomEmoji(custom) => custom.custom_emoji_id,
                EmojiStatusType::UpgradedGift(gift) => gift.model_custom_emoji_id,
            },
            is_verified,
        }),
        _ if is_premium => Some(Identity::Premium),
        _ if is_verified => Some(Identity::Verified),
        _ => None,
    }
}
