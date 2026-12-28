//! The menus of a topic and of the whole list.

use gettextrs::gettext;
use tdlib_rs::types::{Chat, ForumTopic};

use super::TopicListMsg;
use crate::components::widgets::{IdAction, MenuEntry, PlainAction};
use crate::libs::tdlib::MUTE_FOREVER_S;
use crate::modules::store::Store;

pub(super) const ACTIONS: &[IdAction<TopicListMsg>] = &[
    IdAction {
        name: "pin",
        msg: TopicListMsg::Pin,
    },
    IdAction {
        name: "mute",
        msg: |id| TopicListMsg::MuteFor(id, MUTE_FOREVER_S),
    },
    IdAction {
        name: "unmute",
        msg: |id| TopicListMsg::MuteFor(id, 0),
    },
    IdAction {
        name: "read",
        msg: TopicListMsg::Read,
    },
    IdAction {
        name: "edit",
        msg: TopicListMsg::Edit,
    },
    IdAction {
        name: "close",
        msg: TopicListMsg::CloseTopic,
    },
    IdAction {
        name: "hide",
        // Only the General topic has the item.
        msg: |_| TopicListMsg::HideGeneral,
    },
    IdAction {
        name: "link",
        msg: TopicListMsg::CopyLink,
    },
    IdAction {
        name: "delete",
        msg: TopicListMsg::AskDelete,
    },
];

pub(super) const GROUP_ACTIONS: &[PlainAction<TopicListMsg>] = &[
    PlainAction {
        name: "info",
        msg: || TopicListMsg::Info,
    },
    PlainAction {
        name: "messages",
        msg: || TopicListMsg::ViewAsMessages,
    },
    PlainAction {
        name: "general",
        msg: || TopicListMsg::ShowGeneral,
    },
];

/// What the user may do with a topic.
#[derive(Clone, Copy)]
pub(super) struct Powers {
    can_pin: bool,
    can_edit: bool,
    can_delete: bool,
    can_hide: bool,
}

impl Powers {
    pub(super) fn over(store: &Store, chat: &Chat, topic: &ForumTopic) -> Self {
        let can_manage = store.can_manage_topics(chat);
        let is_own = topic.info.is_outgoing;
        Self {
            can_pin: can_manage,
            can_edit: can_manage || is_own,
            // Telegram has the last word about the user's own topics with others' messages.
            can_delete: !topic.info.is_general && (is_own || store.can_delete_topics(chat)),
            can_hide: can_manage && topic.info.is_general,
        }
    }
}

pub(super) fn entries(topic: &ForumTopic, is_muted: bool, powers: Powers) -> Vec<MenuEntry> {
    let entry = |label: String, action| {
        Some(MenuEntry {
            label,
            action,
            target: Some(i64::from(topic.info.forum_topic_id).into()),
        })
    };
    let pin = if topic.is_pinned {
        gettext("Unpin")
    } else {
        gettext("Pin")
    };
    let (mute, mute_action) = if is_muted {
        (gettext("Unmute"), "topic.unmute")
    } else {
        (gettext("Mute"), "topic.mute")
    };
    let close = if topic.info.is_closed {
        gettext("Reopen Topic")
    } else {
        gettext("Close Topic")
    };
    let has_unread = topic.unread_count > 0;
    [
        entry(pin, "topic.pin").filter(|_| powers.can_pin),
        entry(mute, mute_action),
        entry(gettext("Mark as Read"), "topic.read").filter(|_| has_unread),
        entry(gettext("Copy Link"), "topic.link"),
        entry(gettext("Edit Topic"), "topic.edit").filter(|_| powers.can_edit),
        entry(close, "topic.close").filter(|_| powers.can_edit),
        entry(gettext("Hide Topic"), "topic.hide").filter(|_| powers.can_hide),
        entry(gettext("Delete Topic"), "topic.delete").filter(|_| powers.can_delete),
    ]
    .into_iter()
    .flatten()
    .collect()
}
