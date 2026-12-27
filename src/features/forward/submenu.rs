//! "Forward" in a message's menu opens the likely chats beside it: the user's own, the latest
//! ones, the favourites, the top of the list and those of each folder.

use std::cell::Cell;
use std::cmp::Reverse;
use std::collections::HashSet;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::glib;
use relm4::{adw, gtk};
use tdlib_rs::enums::ChatList;
use tdlib_rs::types::{Chat, ChatListFolder};

use crate::components::chat_tile::bind_avatar;
use crate::components::submenu::{self, Level, Lines};
use crate::features::sidebar::quick_switcher::{opened_last, written_most};
use crate::modules::store::{self, SharedStore, Store};

pub const FORWARD_ACTION: &str = "msg.forward";
const FORWARD_TO_ACTION: &str = "msg.forward-to";
/// Of the latest, the favourites and the list.
const OF_EACH: usize = 5;
const OF_FOLDER: usize = 25;
/// Some of the latest can't be written to.
const LATEST_ASKED: i32 = 20;
const AVATAR: i32 = 20;
const TITLE_CHARS: i32 = 22;

pub fn attach_to(items: &gtk::Box) {
    let Some(line) = submenu::line_of(items, FORWARD_ACTION) else {
        return;
    };
    let Some(message_id) = line.action_target_value().and_then(|id| id.get()) else {
        return;
    };
    submenu::attach(&line, Level::First, move |lines| {
        if let Some(store) = store::shared() {
            fill(lines, &store, message_id);
        }
    });
}

/// The chats that TDLib has to tell come at once, but not in the same moment.
fn fill(lines: &Lines, store: &SharedStore, message_id: i64) {
    let groups = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["menu-lines"])
        .build();
    lines.list.append(&groups);
    let inner = Lines {
        list: groups,
        scrolled: lines.scrolled.clone(),
        menu: lines.menu.clone(),
    };

    let mut shown = HashSet::new();
    add_chats(
        &inner,
        &store.borrow(),
        message_id,
        [own_chat(store)],
        1,
        &mut shown,
    );

    add_folders(lines, store, message_id);
    lines.add(
        &gettext("More…"),
        FORWARD_ACTION,
        Some(&message_id.to_variant()),
    );

    let store = store.clone();
    glib::spawn_future_local(async move {
        let latest = opened_last(LATEST_ASKED).await;
        let favourites = written_most().await;
        let store = store.borrow();
        let top = in_list(&store, &ChatList::Main);
        for chats in [latest, favourites, top] {
            inner.separate();
            add_chats(&inner, &store, message_id, chats, OF_EACH, &mut shown);
        }
        inner.end();
    });
}

fn own_chat(store: &SharedStore) -> i64 {
    store.borrow().my_id()
}

fn add_folders(lines: &Lines, store: &SharedStore, message_id: i64) {
    lines
        .list
        .append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    if store.borrow().chat_folders.is_empty() {
        return;
    }
    let folders = lines.add_plain(&gettext("Folders"), "ggram-folder-symbolic");
    let store = store.clone();
    submenu::attach(&folders, Level::First, move |lines| {
        for folder in &store.borrow().chat_folders {
            let line = lines.add_plain(&folder.name.text.text, "ggram-folder-symbolic");
            let list = ChatList::Folder(ChatListFolder {
                chat_folder_id: folder.id,
            });
            let store = store.clone();
            submenu::attach(&line, Level::First, move |lines| {
                let store = store.borrow();
                let chats = in_list(&store, &list);
                let shown = &mut HashSet::new();
                add_chats(lines, &store, message_id, chats, OF_FOLDER, shown);
                if shown.is_empty() {
                    lines.add_notice(&gettext("No chats to forward to"));
                }
            });
        }
    });
}

fn in_list(store: &Store, list: &ChatList) -> Vec<i64> {
    let mut chats: Vec<&Chat> = store
        .chats
        .values()
        .filter(|chat| store::list_order(chat, list) != 0)
        .collect();
    chats.sort_by_key(|chat| Reverse(store::list_order(chat, list)));
    chats.into_iter().map(|chat| chat.id).collect()
}

/// The first `count` that can be written to and aren't in the menu yet.
fn add_chats(
    lines: &Lines,
    store: &Store,
    message_id: i64,
    chats: impl IntoIterator<Item = i64>,
    count: usize,
    shown: &mut HashSet<i64>,
) {
    let chats = chats
        .into_iter()
        .filter_map(|id| store.chats.get(&id))
        .filter(|chat| store.can_send(chat));
    let mut left = count;
    for chat in chats {
        if left == 0 {
            return;
        }
        if !shown.insert(chat.id) {
            continue;
        }
        left -= 1;

        let title = store.display_title(chat);
        let avatar = adw::Avatar::new(AVATAR, Some(&title), true);
        let (file, photo) = (Rc::new(Cell::new(0)), store::chat_photo(chat));
        bind_avatar(&avatar, &file, &title, photo, store.special(chat));
        let target = (message_id, chat.id).to_variant();
        let line = lines.add(&title, FORWARD_TO_ACTION, Some(&target));
        submenu::set_picture(&line, &avatar, TITLE_CHARS);
    }
}
