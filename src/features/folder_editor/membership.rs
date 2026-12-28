//! The folders in the menu of a chat: a click puts the chat in one or takes it out.

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::{gio, glib};
use tdlib_rs::enums::ChatList;
use tdlib_rs::types::ChatListFolder;

use super::{create, draft, load, update};
use crate::components::submenu::{self, Level};
use crate::components::widgets::MenuParts;
use crate::modules::store;

const NAME_CHARS: i32 = 28;

/// The chat, the folder, and whether the chat goes in.
type Target = (i64, i32, bool);

/// What the lines do: in the group of the menu's other actions.
pub fn action(on_error: impl Fn(String) + Clone + 'static) -> gio::SimpleAction {
    let action = gio::SimpleAction::new("set-folder", Some(&Target::static_variant_type()));
    action.connect_activate(move |_, target| {
        if let Some((chat_id, folder_id, is_in)) = target.and_then(glib::Variant::get::<Target>) {
            set(folder_id, chat_id, is_in, on_error.clone());
        }
    });
    action
}

/// The widget that the menu hangs on has the action.
pub fn attach_to(menu: &MenuParts, line_action: &str, chat_id: Option<i64>) {
    let (Some(chat_id), Some((group, _)), Some(parent)) =
        (chat_id, line_action.split_once('.'), menu.popover.parent())
    else {
        return;
    };
    let Some(line) = submenu::plain_line_of(&menu.items, line_action) else {
        return;
    };
    let action = format!("{group}.set-folder");
    let parent = parent.downgrade();
    submenu::attach(&line, Level::First, move |lines| {
        let Some(store) = store::shared() else { return };
        let shown = store.borrow();
        let Some(chat) = shown.chats.get(&chat_id) else {
            return;
        };
        for folder in &shown.chat_folders {
            let list = ChatList::Folder(ChatListFolder {
                chat_folder_id: folder.id,
            });
            let is_in = store::list_order(chat, &list) != 0;
            let target: Target = (chat_id, folder.id, !is_in);
            let (parent, action) = (parent.clone(), action.clone());
            let line = lines.add_choice(&folder.name.text.text, is_in, move || {
                if let Some(parent) = parent.upgrade() {
                    let _ = parent.activate_action(&action, Some(&target.to_variant()));
                }
            });
            submenu::limit_width(&line, NAME_CHARS);
        }
        lines.separate();
        let new = lines.add_plain(&gettext("Create Folder"), "list-add-symbolic");
        let menu = lines.menu.downgrade();
        let store = store.clone();
        new.connect_clicked(move |_| {
            if let Some(menu) = menu.upgrade() {
                menu.popdown();
            }
            // The row may show another chat by the time the folder is made.
            let window = parent.upgrade().and_then(|parent| parent.root());
            if let Some(window) = window {
                create(&window, &store, vec![chat_id]);
            }
        });
    });
}

pub fn set(folder_id: i32, chat_id: i64, is_in: bool, on_error: impl Fn(String) + 'static) {
    relm4::spawn_local(async move {
        if let Err(error) = change(folder_id, chat_id, is_in).await {
            on_error(error);
        }
    });
}

async fn change(folder_id: i32, chat_id: i64, is_in: bool) -> Result<(), String> {
    let mut folder = load(folder_id).await.map_err(|error| error.to_string())?;
    if is_in {
        draft::add_chat(&mut folder, chat_id);
    } else {
        draft::remove_chat(&mut folder, chat_id);
    }
    if let Some(problem) = draft::problem(&folder) {
        return Err(problem);
    }
    update(folder_id, folder)
        .await
        .map_err(|error| error.to_string())
}
