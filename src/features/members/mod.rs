//! The people of a group or channel: the list with what the user may do to each of them, and
//! the dialogs for administrators, restrictions and new members.

mod add;
mod admin;
mod frame;
mod list;
pub mod load;
pub mod manage;
mod permissions;
pub mod person_menu;
mod restrict;
pub mod rights;
mod transfer;

use relm4::gtk;
use relm4::gtk::prelude::*;
use tdlib_rs::enums::{ChatMemberStatus, ChatType};
use tdlib_rs::types::Chat;

use crate::modules::store::{SharedStore, Store};
pub use add::contacts;
pub use frame::Frame;
pub use list::{MemberList, MemberListInit, MemberListMsg, MemberListOutput};
pub use load::{Filter, details, id_of, know_person, sender_of, tile};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupKind {
    Basic,
    Super,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Group {
    pub chat_id: i64,
    /// The id of the basic group or supergroup.
    pub id: i64,
    pub kind: GroupKind,
    pub is_channel: bool,
    pub is_forum: bool,
}

impl Group {
    pub fn of(store: &Store, chat: &Chat) -> Option<Self> {
        match &chat.r#type {
            ChatType::BasicGroup(t) => Some(Self {
                chat_id: chat.id,
                id: t.basic_group_id,
                kind: GroupKind::Basic,
                is_channel: false,
                is_forum: false,
            }),
            ChatType::Supergroup(t) => Some(Self {
                chat_id: chat.id,
                id: t.supergroup_id,
                kind: GroupKind::Super,
                is_channel: t.is_channel,
                is_forum: store.is_forum(chat),
            }),
            ChatType::Private(_) | ChatType::Secret(_) => None,
        }
    }

    pub fn is_basic(self) -> bool {
        self.kind == GroupKind::Basic
    }
}

/// Asks for the first people of a new channel.
pub fn add_first(
    parent: &impl IsA<gtk::Widget>,
    store: &SharedStore,
    chat_id: i64,
    on_error: impl Fn(String) + Clone + 'static,
) {
    let group = {
        let store = store.borrow();
        store
            .chats
            .get(&chat_id)
            .and_then(|chat| Group::of(&store, chat))
    };
    if let Some(group) = group {
        add::present(parent, store, group, move |error| {
            if let Some(error) = error {
                on_error(error);
            }
        });
    }
}

/// The user's own status and what the group allows everybody; `None` for a chat that is gone.
fn own_place(
    store: &Store,
    group: Group,
) -> Option<(ChatMemberStatus, tdlib_rs::types::ChatPermissions)> {
    let chat = store.chats.get(&group.chat_id)?;
    Some((store.member_status(chat)?.clone(), chat.permissions.clone()))
}
