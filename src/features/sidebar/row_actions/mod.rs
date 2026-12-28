use gettextrs::gettext;
use std::cell::RefCell;
use std::future::Future;
use std::rc::Rc;

use crate::components::widgets::{IdAction, MenuEntry, fill_menu, id_actions};
use crate::features::folder_editor::membership;
use crate::features::mute;
use crate::libs::tdlib::TdError;
use crate::modules::chats;
use crate::modules::store;
use crate::modules::store::SharedStore;
use relm4::gtk::gio;
use relm4::gtk::gio::prelude::ActionMapExt;
use tdlib_rs::enums::ChatList;

/// The list the sidebar shows; the pin item acts on it.
pub type ShownList = Rc<RefCell<ChatList>>;

#[derive(Clone, Copy)]
pub struct RowState {
    pub is_pinned: bool,
    pub is_muted: bool,
    pub has_unread: bool,
    pub is_archived: bool,
    /// The list is that of a folder.
    pub is_in_folder: bool,
}

#[derive(Clone, Copy)]
enum Action {
    Pin(i64),
    Mute(i64),
    Read(i64),
    Archive(i64),
    LeaveFolder(i64),
}

const ACTIONS: &[IdAction<Action>] = &[
    IdAction {
        name: "pin",
        msg: Action::Pin,
    },
    IdAction {
        name: "mute",
        msg: Action::Mute,
    },
    IdAction {
        name: "unmute",
        msg: Action::Mute,
    },
    IdAction {
        name: "read",
        msg: Action::Read,
    },
    IdAction {
        name: "archive",
        msg: Action::Archive,
    },
    IdAction {
        name: "leave-folder",
        msg: Action::LeaveFolder,
    },
];

pub fn fill_row_menu(menu: &gio::Menu, chat_id: i64, state: RowState, removal: &[MenuEntry]) {
    let entry = |label, action| MenuEntry {
        label,
        action,
        target: Some(chat_id.into()),
    };

    let mut entries = vec![
        entry(gettext("Open in Window"), "win.open-window"),
        entry(
            if state.is_pinned {
                gettext("Unpin")
            } else {
                gettext("Pin")
            },
            "chat.pin",
        ),
        entry(
            if state.is_muted {
                gettext("Unmute")
            } else {
                gettext("Mute")
            },
            if state.is_muted {
                "chat.unmute"
            } else {
                "chat.mute"
            },
        ),
        entry(
            if state.has_unread {
                gettext("Mark as Read")
            } else {
                gettext("Mark as Unread")
            },
            "chat.read",
        ),
        entry(gettext("Preview"), "win.preview-chat"),
        entry(
            if state.is_archived {
                gettext("Unarchive")
            } else {
                gettext("Archive")
            },
            "chat.archive",
        ),
        entry(gettext("Add to Folder"), "chat.folders"),
    ];
    if state.is_in_folder {
        entries.push(entry(gettext("Remove from Folder"), "chat.leave-folder"));
    }
    entries.extend_from_slice(removal);
    fill_menu(menu, &entries);
}

pub fn row_actions(
    store: SharedStore,
    shown_list: ShownList,
    on_error: impl Fn(String) + 'static,
) -> gio::SimpleActionGroup {
    let on_error = Rc::new(on_error);
    let mute = {
        let (store, on_error) = (store.clone(), on_error.clone());
        mute::action(move |chat_id, seconds| {
            let chats = &store.borrow().chats;
            let Some(chat) = chats.get(&chat_id) else {
                return;
            };
            let settings = chat.notification_settings.clone();
            spawn(chats::mute_for(chat_id, settings, seconds), &on_error);
        })
    };
    let folder = {
        let on_error = on_error.clone();
        membership::action(move |error| on_error(error))
    };
    let actions = id_actions(ACTIONS, move |action| {
        run(&store, &shown_list.borrow(), action, &on_error);
    });
    actions.add_action(&mute);
    actions.add_action(&folder);
    actions
}

fn run(
    store: &SharedStore,
    list: &ChatList,
    action: Action,
    on_error: &Rc<impl Fn(String) + 'static>,
) {
    let store = store.borrow();
    match action {
        Action::Pin(chat_id) => {
            let Some(chat) = store.chats.get(&chat_id) else {
                return;
            };
            let is_pinned = store::is_pinned(chat, list);
            let (list, on_error) = (list.clone(), on_error.clone());
            relm4::spawn_local(async move {
                let result = chats::set_pinned(list.clone(), chat_id, !is_pinned).await;
                if let Err(error) = result {
                    on_error(pin_failure(&list, error.to_string()).await);
                }
            });
        }
        Action::Mute(chat_id) => {
            let Some(chat) = store.chats.get(&chat_id) else {
                return;
            };
            let settings = chat.notification_settings.clone();
            spawn(
                chats::set_muted(chat_id, settings, !store.is_muted(chat)),
                on_error,
            );
        }
        Action::Read(chat_id) => {
            let Some(chat) = store.chats.get(&chat_id) else {
                return;
            };
            let last_unread_id = chat
                .last_message
                .as_ref()
                .map(|message| message.id)
                .filter(|_| chat.unread_count > 0);
            let is_marked = chat.is_marked_as_unread;
            if last_unread_id.is_none() && !is_marked {
                spawn(chats::set_marked_unread(chat_id, true), on_error);
                return;
            }
            spawn(
                async move {
                    if let Some(message_id) = last_unread_id {
                        chats::mark_read(chat_id, message_id).await?;
                    }
                    if is_marked {
                        chats::set_marked_unread(chat_id, false).await?;
                    }
                    Ok(())
                },
                on_error,
            );
        }
        Action::Archive(chat_id) => {
            let Some(chat) = store.chats.get(&chat_id) else {
                return;
            };
            let is_archived = store::list_order(chat, &ChatList::Archive) != 0;
            spawn(chats::set_archived(chat_id, !is_archived), on_error);
        }
        Action::LeaveFolder(chat_id) => {
            if let ChatList::Folder(folder) = list {
                let on_error = on_error.clone();
                membership::set(folder.chat_folder_id, chat_id, false, move |error| {
                    on_error(error);
                });
            }
        }
    }
}

async fn pin_failure(list: &ChatList, error: String) -> String {
    let is_full = error.contains("maximum number");
    match chats::pinned_max(list).await.filter(|_| is_full) {
        Some(max) if matches!(list, ChatList::Folder(_)) => gettext(
            "Sorry, a folder can't have more than {count} chosen chats, and pinned chats count as well.",
        )
        .replace("{count}", &max.to_string()),
        Some(max) => gettext(
            "Sorry, you can't pin more than {count} chats to the top. Unpin some of the pinned ones first.",
        )
        .replace("{count}", &max.to_string()),
        None => error,
    }
}

fn spawn(
    request: impl Future<Output = Result<(), TdError>> + 'static,
    on_error: &Rc<impl Fn(String) + 'static>,
) {
    let on_error = on_error.clone();
    relm4::spawn_local(async move {
        if let Err(error) = request.await {
            on_error(error.to_string());
        }
    });
}
