//! Clearing a chat's history, deleting a chat and leaving a group or channel.

use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk::{self, gio};
use tdlib_rs::enums::{BlockList, ChatType, MessageSender, User, UserType};
use tdlib_rs::functions;
use tdlib_rs::types::{Chat, MessageSenderUser};

use crate::components::widgets::{IdAction, MenuEntry, id_actions};
use crate::libs::tdlib::{self, TdError, call};
use crate::modules::store::{SharedStore, Store};

/// The window has these actions, so any menu can offer them.
pub const ACTION_GROUP: &str = "removal";
pub const DELETE: &str = "removal.delete";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Person,
    Bot,
    SavedMessages,
    BasicGroup,
    Group,
    Channel,
    /// A group or channel the user isn't in any more.
    Left,
}

impl Kind {
    fn of(store: &Store, chat: &Chat) -> Self {
        match &chat.r#type {
            _ if store.is_saved_messages(chat) => Kind::SavedMessages,
            ChatType::BasicGroup(_) | ChatType::Supergroup(_) if !store.is_member(chat) => {
                Kind::Left
            }
            ChatType::BasicGroup(_) => Kind::BasicGroup,
            ChatType::Supergroup(group) if group.is_channel => Kind::Channel,
            ChatType::Supergroup(_) => Kind::Group,
            ChatType::Private(private) => {
                let user = store.users.get(&private.user_id);
                if user.is_some_and(|user| matches!(user.r#type, UserType::Bot(_))) {
                    Kind::Bot
                } else {
                    Kind::Person
                }
            }
            ChatType::Secret(_) => Kind::Person,
        }
    }

    /// Its owner keeps a week to come back; a basic group gets a new one at once.
    fn has_owner_for_a_week(self) -> bool {
        matches!(self, Kind::Group | Kind::Channel)
    }
}

/// A confirmed removal, which waits for a while in case the user changes their mind.
#[derive(Clone, Debug)]
pub struct Removal {
    pub chat_id: i64,
    kind: Kind,
    /// The dialog's check: for the other side or all members too, or the bot is blocked.
    with_extra: bool,
}

#[derive(Clone, Copy)]
enum Action {
    Clear(i64),
    Delete(i64),
}

const ACTIONS: &[IdAction<Action>] = &[
    IdAction {
        name: "clear",
        msg: Action::Clear,
    },
    IdAction {
        name: "delete",
        msg: Action::Delete,
    },
];

/// The menu items for a chat, for the end of its menu.
pub fn menu_entries(store: &Store, chat: &Chat) -> Vec<MenuEntry> {
    let kind = Kind::of(store, chat);
    let entry = |label, action| MenuEntry {
        label,
        action,
        target: Some(chat.id.into()),
    };
    let can_clear = match kind {
        Kind::Person | Kind::Bot | Kind::SavedMessages | Kind::BasicGroup => true,
        // Everyone can read the history of a public group anyway.
        Kind::Group => chat.can_be_deleted_only_for_self,
        Kind::Channel | Kind::Left => false,
    };
    let delete = match kind {
        Kind::Person | Kind::Bot | Kind::SavedMessages => Some(gettext("Delete Chat")),
        Kind::BasicGroup => Some(gettext("Delete and Leave")),
        Kind::Group => Some(gettext("Leave Group")),
        Kind::Channel => Some(gettext("Leave Channel")),
        Kind::Left => chat
            .can_be_deleted_only_for_self
            .then(|| gettext("Delete Chat")),
    };
    let clear = can_clear.then(|| entry(gettext("Clear History"), "removal.clear"));
    let delete = delete.map(|label| entry(label, DELETE));
    clear.into_iter().chain(delete).collect()
}

pub fn actions(
    window: &adw::ApplicationWindow,
    store: SharedStore,
    on_removal: impl Fn(Removal) + 'static,
    on_error: impl Fn(String) + 'static,
) -> gio::SimpleActionGroup {
    let window = window.downgrade();
    let (on_removal, on_error) = (Rc::new(on_removal), Rc::new(on_error));
    id_actions(ACTIONS, move |action| {
        let Some(window) = window.upgrade() else {
            return;
        };
        match action {
            Action::Clear(chat_id) => ask_to_clear(&window, &store, chat_id, on_error.clone()),
            Action::Delete(chat_id) => {
                ask_to_delete(&window, &store, chat_id, on_removal.clone());
            }
        }
    })
}

struct Question {
    heading: String,
    body: String,
    accept: String,
    /// The label of a check for more than that.
    extra: Option<String>,
}

fn ask(window: &adw::ApplicationWindow, question: Question, on_accept: impl Fn(bool) + 'static) {
    let dialog = adw::AlertDialog::new(Some(&question.heading), Some(&question.body));
    let check = question.extra.map(|label| {
        let label = gtk::Label::builder()
            .label(label)
            .wrap(true)
            .xalign(0.0)
            .build();
        let check = gtk::CheckButton::builder()
            .child(&label)
            .halign(gtk::Align::Center)
            .build();
        dialog.set_extra_child(Some(&check));
        check
    });
    let cancel = gettext("_Cancel");
    dialog.add_responses(&[("cancel", &cancel), ("accept", &question.accept)]);
    dialog.set_response_appearance("accept", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    dialog.connect_response(Some("accept"), move |_, _| {
        on_accept(check.as_ref().is_some_and(CheckButtonExt::is_active));
    });
    dialog.present(Some(window));
}

fn ask_to_clear(
    window: &adw::ApplicationWindow,
    store: &SharedStore,
    chat_id: i64,
    on_error: Rc<impl Fn(String) + 'static>,
) {
    let store = store.borrow();
    let Some(chat) = store.chats.get(&chat_id) else {
        return;
    };
    let kind = Kind::of(&store, chat);
    let title = store.display_title(chat);
    let question = Question {
        heading: gettext("Clear History?"),
        body: match kind {
            Kind::Person if chat.can_be_deleted_for_all_users => {
                gettext("Are you sure you want to delete all messages in the chat?")
            }
            Kind::Person => gettext(
                "This will delete all messages and media in this chat from your Telegram cloud. Your chat partner will still have them.",
            ),
            Kind::BasicGroup | Kind::Group => gettext(
                "This will delete all messages and media in this chat from your Telegram cloud. Other members of the group will still have them.",
            ),
            _ => gettext(
                "This will delete all messages and media in this chat from your Telegram cloud.",
            ),
        },
        accept: gettext("Clear"),
        extra: (kind == Kind::Person && chat.can_be_deleted_for_all_users)
            .then(|| also_for(&title)),
    };
    ask(window, question, move |for_all| {
        let on_error = on_error.clone();
        relm4::spawn_local(async move {
            if let Err(error) = delete_history(chat_id, false, for_all, tdlib::client_id()).await {
                on_error(error.to_string());
            }
        });
    });
}

fn ask_to_delete(
    window: &adw::ApplicationWindow,
    store: &SharedStore,
    chat_id: i64,
    on_removal: Rc<impl Fn(Removal) + 'static>,
) {
    let question = {
        let store = store.borrow();
        let Some(chat) = store.chats.get(&chat_id) else {
            return;
        };
        let kind = Kind::of(&store, chat);
        let can_for_all = chat.can_be_deleted_for_all_users;
        let title = store.display_title(chat);
        let (heading, accept) = match kind {
            Kind::BasicGroup | Kind::Group | Kind::Channel => (
                gettext("Leave {name}?").replace("{name}", &title),
                gettext("Leave"),
            ),
            _ => (gettext("Delete Chat?"), gettext("Delete")),
        };
        let extra = match kind {
            Kind::Person if can_for_all => Some(also_for(&title)),
            Kind::BasicGroup | Kind::Group if can_for_all => {
                Some(gettext("Delete for all members"))
            }
            Kind::Channel if can_for_all => Some(gettext("Delete for all subscribers")),
            Kind::Bot => Some(gettext("Block bot")),
            _ => None,
        };
        let body = match kind {
            Kind::BasicGroup | Kind::Group => gettext("Are you sure you want to leave this group?"),
            Kind::Channel => gettext("Are you sure you want to leave this channel?"),
            _ => gettext("Are you sure you want to delete the chat with {name}?")
                .replace("{name}", &title),
        };
        let question = Question {
            heading,
            body,
            accept,
            extra,
        };
        (question, kind, can_for_all, title)
    };
    let (mut question, kind, is_owner, title) = question;

    let window = window.clone();
    relm4::spawn_local(async move {
        if kind.has_owner_for_a_week()
            && is_owner
            && let Some(name) = next_owner(chat_id).await
        {
            question.body =
                gettext("If you leave, {name} will become the new owner of {group} in 1 week.")
                    .replace("{name}", &name)
                    .replace("{group}", &title);
        }
        ask(&window, question, move |with_extra| {
            on_removal(Removal {
                chat_id,
                kind,
                with_extra,
            });
        });
    });
}

fn also_for(name: &str) -> String {
    gettext("Also delete for {name}").replace("{name}", name)
}

async fn next_owner(chat_id: i64) -> Option<String> {
    let next = functions::get_chat_owner_after_leaving(chat_id, tdlib::client_id());
    let User::User(user) = next.await.ok()?;
    Some(crate::modules::store::user_name(&user)).filter(|name| !name.is_empty())
}

async fn delete_history(
    chat_id: i64,
    from_list: bool,
    for_all: bool,
    client_id: i32,
) -> Result<(), TdError> {
    call(functions::delete_chat_history(
        chat_id, from_list, for_all, client_id,
    ))
    .await
}

impl Removal {
    /// What the toast with Undo says.
    pub fn done_text(&self) -> String {
        match (self.kind, self.with_extra) {
            (Kind::Person, true) => gettext("Chat deleted for both sides"),
            (Kind::BasicGroup | Kind::Group, true) => gettext("Deleted group"),
            (Kind::BasicGroup | Kind::Group, false) => gettext("Left group"),
            (Kind::Channel, true) => gettext("Deleted channel"),
            (Kind::Channel, false) => gettext("Left channel"),
            _ => gettext("Chat deleted"),
        }
    }

    pub async fn commit(self, client_id: i32) -> Result<(), TdError> {
        let Self {
            chat_id,
            kind,
            with_extra,
        } = self;
        match kind {
            Kind::BasicGroup | Kind::Group | Kind::Channel if with_extra => {
                call(functions::delete_chat(chat_id, client_id)).await
            }
            Kind::Group | Kind::Channel => call(functions::leave_chat(chat_id, client_id)).await,
            Kind::BasicGroup => {
                call(functions::leave_chat(chat_id, client_id)).await?;
                delete_history(chat_id, true, false, client_id).await
            }
            Kind::Bot => {
                if with_extra {
                    // A private chat has the id of its user.
                    let bot = MessageSender::User(MessageSenderUser { user_id: chat_id });
                    call(functions::set_message_sender_block_list(
                        bot,
                        Some(BlockList::Main),
                        client_id,
                    ))
                    .await?;
                }
                delete_history(chat_id, true, false, client_id).await
            }
            Kind::Person => delete_history(chat_id, true, with_extra, client_id).await,
            Kind::SavedMessages | Kind::Left => {
                delete_history(chat_id, true, false, client_id).await
            }
        }
    }
}
