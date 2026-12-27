//! The archive as the first row of the chat list, until the user hides it: then only the main
//! menu leads to it.

use gettextrs::gettext;
use relm4::gtk::gio;
use tdlib_rs::enums::{ChatList, ChatType};
use tdlib_rs::types::Chat;

use crate::components::widgets::{MenuEntry, PlainAction, plain_actions};
use crate::modules::preferences;
use crate::modules::store::{self, Store};

/// Its id among the chats of the list: neither a chat's nor a community's.
pub const ROW_ID: i64 = i64::MIN / 2;

pub const ACTION_GROUP: &str = "archive";
pub const OPEN: &str = "archive.open";
pub const KEEP_IN_LIST: &str = "archive.keep";
const HIDE: &str = "archive.hide";

/// The names that fit in two lines of the widest list.
const NAMES: usize = 12;

#[derive(Debug)]
pub enum Pick {
    Open,
    KeepInList(bool),
}

const ACTIONS: &[PlainAction<Pick>] = &[
    PlainAction {
        name: "open",
        msg: || Pick::Open,
    },
    PlainAction {
        name: "keep",
        msg: || Pick::KeepInList(true),
    },
    PlainAction {
        name: "hide",
        msg: || Pick::KeepInList(false),
    },
];

pub fn actions(on_pick: impl Fn(Pick) + Clone + 'static) -> gio::SimpleActionGroup {
    plain_actions(ACTIONS, on_pick)
}

pub fn is_hidden() -> bool {
    preferences::load().hides_archive
}

pub fn menu() -> Vec<MenuEntry> {
    vec![MenuEntry {
        label: gettext("Hide"),
        action: HIDE,
        target: None,
    }]
}

/// The names of its chats, and which bytes of the text belong to those without news.
pub fn names(store: &Store) -> Option<(String, Vec<(u32, u32)>)> {
    let mut chats: Vec<(i64, &Chat)> = (store.chats.values())
        .map(|chat| (store::list_order(chat, &ChatList::Archive), chat))
        .filter(|(order, chat)| *order != 0 && !store.removed_chats.contains(&chat.id))
        .collect();
    if chats.is_empty() {
        return None;
    }
    chats.sort_by_key(|(order, _)| std::cmp::Reverse(*order));
    let chats = chats.iter().take(NAMES).map(|(_, chat)| {
        let is_unread = chat.unread_count > 0 || chat.is_marked_as_unread;
        (short_name(store, chat), is_unread)
    });
    Some(join(chats))
}

fn short_name(store: &Store, chat: &Chat) -> String {
    let user = match &chat.r#type {
        ChatType::Private(private) if store.special(chat).is_none() => {
            store.users.get(&private.user_id)
        }
        _ => None,
    };
    user.map(|user| user.first_name.clone())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| store.display_title(chat))
}

fn join(chats: impl Iterator<Item = (String, bool)>) -> (String, Vec<(u32, u32)>) {
    let mut text = String::new();
    let mut quiet = Vec::new();
    for (name, is_unread) in chats {
        let start = text.len();
        if start > 0 {
            text.push_str(", ");
        }
        text.push_str(&name);
        if !is_unread {
            quiet.push((start as u32, text.len() as u32));
        }
    }
    (text, quiet)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::communities;

    #[test]
    fn marks_the_names_without_news() {
        let chats = [("Анна", true), ("Bob", false), ("Cat", true)];
        let (text, quiet) = join(chats.into_iter().map(|(name, it)| (name.to_owned(), it)));
        assert_eq!(text, "Анна, Bob, Cat");
        assert_eq!(quiet, [(8, 13)]);
    }

    #[test]
    fn its_row_is_no_community() {
        assert_eq!(communities::from_row_id(ROW_ID), None);
    }
}
