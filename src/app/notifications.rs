use gettextrs::gettext;
use relm4::ComponentSender;
use relm4::adw::prelude::*;
use relm4::gtk::{gio, glib};
use tdlib_rs::types::{Chat, Message};

use super::{App, AppMsg};
use crate::features::{chime, lock};
use crate::modules::message_body;
use crate::modules::notice;
use crate::modules::preferences;
use crate::modules::store::{self, DEFAULT_SOUND, Store};

impl App {
    /// A message for an account that isn't shown.
    pub(super) fn notify_of(&mut self, account: u32, message: &Message) {
        let Some(session) = self.accounts.get(account) else {
            return;
        };
        let Some((chat, title, author)) = to_tell(&session.store, message) else {
            return;
        };
        if !preferences::load().notifies_all_accounts {
            return;
        }
        let title = format!("{title} → {}", session.name);
        show(account, &session.store, chat, &title, message, author);
        // The sounds of its own belong to an account that isn't shown.
        if session.store.notification_sound(chat) != 0 {
            chime::ring(DEFAULT_SOUND);
        }
    }

    pub(super) fn notify(&self, message: &Message) {
        let store = self.store.borrow();
        if let Some((chat, title, author)) = to_tell(&store, message) {
            self.show_notification(chat, &title, message, author);
            chime::ring(store.notification_sound(chat));
        }
    }

    pub(super) fn show_notification(
        &self,
        chat: &Chat,
        title: &str,
        message: &Message,
        author: Option<String>,
    ) {
        let account = self.accounts.current();
        show(account, &self.store.borrow(), chat, title, message, author);
    }

    pub(super) fn withdraw_notification(&self, chat_id: i64) {
        let id = notification_id(self.accounts.current(), chat_id);
        relm4::main_application().withdraw_notification(&id);
    }
}

/// The chat and the author of a message that the user wants to hear of.
fn to_tell<'a>(store: &'a Store, message: &Message) -> Option<(&'a Chat, String, Option<String>)> {
    let chat = store.chats.get(&message.chat_id)?;
    if message.is_outgoing || store.is_muted(chat) || store::main_list_order(chat) == 0 {
        return None;
    }
    let author = store::is_group(chat).then(|| store.sender_name(&message.sender_id));
    Some((chat, store.display_title(chat), author))
}

/// One per chat: the next one replaces it.
fn notification_id(account: u32, chat_id: i64) -> String {
    format!("{account}:{chat_id}")
}

fn show(
    account: u32,
    store: &Store,
    chat: &Chat,
    title: &str,
    message: &Message,
    author: Option<String>,
) {
    let preferences = preferences::load();
    if !preferences.show_notifications {
        return;
    }
    // Behind the lock nobody shall see who writes.
    let is_hidden = lock::is_locked();
    let title = if is_hidden { "Telegnome" } else { title };
    let body = if is_hidden || !preferences.show_preview || !store.shows_preview(chat) {
        gettext("New message")
    } else {
        let body = match (notice::of(store, message), author) {
            (Some(notice), _) => notice.text,
            (None, Some(author)) => format!("{author}: {}", message_body::text_of(message)),
            (None, None) => message_body::text_of(message),
        };
        glib::markup_escape_text(&body).to_string()
    };
    let notification = gio::Notification::new(title);
    notification.set_body(Some(&body));
    notification.set_default_action_and_target_value(
        "app.open-chat",
        Some(&(account, chat.id).to_variant()),
    );
    let id = notification_id(account, chat.id);
    relm4::main_application().send_notification(Some(&id), &notification);
}

pub(super) fn add_notification_action(sender: &ComponentSender<App>) {
    let action = gio::SimpleAction::new("open-chat", Some(&<(u32, i64)>::static_variant_type()));
    let input = sender.input_sender().clone();
    action.connect_activate(move |_, target| {
        if let Some((account, chat_id)) = target.and_then(|it| it.get::<(u32, i64)>()) {
            input.emit(AppMsg::ShowAccountChat(account, chat_id));
        }
    });
    relm4::main_application().add_action(&action);
}
