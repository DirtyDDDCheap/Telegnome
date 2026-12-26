//! A dialog with the folders that a chat is in.

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::{adw, gtk};
use tdlib_rs::enums::ChatList;
use tdlib_rs::types::ChatListFolder;

use super::{create, draft, load, update};
use crate::modules::store::{self, SharedStore};

const DIALOG_WIDTH: i32 = 360;

pub fn present(parent: &impl IsA<gtk::Widget>, store: &SharedStore, chat_id: i64) {
    let group = adw::PreferencesGroup::new();
    let toasts = adw::ToastOverlay::new();

    let shown = store.borrow();
    let Some(chat) = shown.chats.get(&chat_id) else {
        return;
    };
    for folder in &shown.chat_folders {
        let list = ChatList::Folder(ChatListFolder {
            chat_folder_id: folder.id,
        });
        let is_in = store::list_order(chat, &list) != 0;
        group.add(&folder_row(
            folder.id,
            &folder.name.text.text,
            chat_id,
            is_in,
            &toasts,
        ));
    }

    let page = adw::PreferencesPage::new();
    page.add(&group);
    toasts.set_child(Some(&page));
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&toasts));
    let dialog = adw::Dialog::builder()
        .title(gettext("Folders"))
        .content_width(DIALOG_WIDTH)
        .follows_content_size(false)
        .child(&view)
        .build();

    let new = adw::ButtonRow::builder()
        .title(gettext("Create Folder"))
        .start_icon_name("list-add-symbolic")
        .build();
    let (closing, below) = (dialog.downgrade(), parent.clone().upcast::<gtk::Widget>());
    let new_store = store.clone();
    new.connect_activated(move |_| {
        if let Some(dialog) = closing.upgrade() {
            dialog.close();
        }
        create(&below, &new_store, vec![chat_id]);
    });
    group.add(&new);
    drop(shown);
    dialog.present(Some(parent));
}

/// A click puts the chat in the folder or takes it out at once.
fn folder_row(
    folder_id: i32,
    name: &str,
    chat_id: i64,
    is_in: bool,
    toasts: &adw::ToastOverlay,
) -> adw::ActionRow {
    let check = gtk::CheckButton::builder()
        .active(is_in)
        .can_target(false)
        .can_focus(false)
        .build();
    let row = adw::ActionRow::builder()
        .use_markup(false)
        .title(name)
        .activatable(true)
        .build();
    row.add_prefix(&check);

    let toasts = toasts.clone();
    row.connect_activated(move |row| {
        let (row, check, toasts) = (row.clone(), check.clone(), toasts.clone());
        row.set_sensitive(false);
        relm4::spawn_local(async move {
            match toggle(folder_id, chat_id, !check.is_active()).await {
                Ok(()) => check.set_active(!check.is_active()),
                Err(error) => {
                    let toast = adw::Toast::builder().title(error).use_markup(false).build();
                    toasts.add_toast(toast);
                }
            }
            row.set_sensitive(true);
        });
    });
    row
}

async fn toggle(folder_id: i32, chat_id: i64, is_in: bool) -> Result<(), String> {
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
