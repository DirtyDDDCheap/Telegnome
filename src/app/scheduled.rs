//! Tells the user that a scheduled message went out, which Telegram leaves to its apps: a
//! reminder that nobody hears of would be no use.

use std::collections::HashMap;

use gettextrs::gettext;
use relm4::ComponentSender;
use relm4::gtk::glib;
use tdlib_rs::enums::{Messages, Update};
use tdlib_rs::functions;
use tdlib_rs::types::Message;

use super::{App, AppMsg};
use crate::bench;
use crate::features::schedule;
use crate::libs::tdlib;

/// The waiting messages, by chat and message id.
pub type Scheduled = HashMap<(i64, i64), Message>;

impl App {
    /// Telegram deletes a scheduled message as it sends the real one.
    pub(super) fn track_scheduled(
        &mut self,
        update: &Update,
        is_window_active: bool,
        sender: &ComponentSender<Self>,
    ) {
        match update {
            Update::NewChat(u) if u.chat.has_scheduled_messages => load(u.chat.id, sender),
            Update::ChatHasScheduledMessages(u) if u.has_scheduled_messages => {
                load(u.chat_id, sender);
            }
            Update::NewMessage(u) => self.remember_scheduled(&u.message),
            Update::MessageSendSucceeded(u) => {
                self.scheduled
                    .remove(&(u.message.chat_id, u.old_message_id));
                self.remember_scheduled(&u.message);
            }
            Update::MessageContent(u) => {
                if let Some(message) = self.scheduled.get_mut(&(u.chat_id, u.message_id)) {
                    message.content = u.new_content.clone();
                }
            }
            Update::DeleteMessages(u) if u.is_permanent => {
                let mut gone = u
                    .message_ids
                    .iter()
                    .filter_map(|&id| self.scheduled.remove(&(u.chat_id, id)));
                // Of an album only the first.
                let message = gone.next();
                gone.for_each(drop);
                if let Some(message) = message.filter(is_due) {
                    self.notify_sent(&message, is_window_active);
                }
            }
            _ => {}
        }
    }

    pub(super) fn remember_scheduled(&mut self, message: &Message) {
        if message.scheduling_state.is_some() {
            self.scheduled
                .insert((message.chat_id, message.id), message.clone());
        }
    }

    fn notify_sent(&self, message: &Message, is_window_active: bool) {
        let store = self.store.borrow();
        let Some(chat) = store.chats.get(&message.chat_id) else {
            return;
        };
        let title = if store.is_saved_messages(chat) {
            gettext("Reminder")
        } else if is_window_active || store.is_muted(chat) {
            return;
        } else {
            store.display_title(chat)
        };
        self.show_notification(chat, &format!("📆 {title}"), message, None);
    }
}

/// Otherwise the user deleted it or sent it early.
fn is_due(message: &Message) -> bool {
    let date = message
        .scheduling_state
        .as_ref()
        .map_or(0, schedule::send_date);
    let now = glib::DateTime::now_utc().map_or(0, |now| now.to_unix());
    // The clocks of this computer and of Telegram may differ a little.
    date != 0 && i64::from(date) <= now + 5
}

fn load(chat_id: i64, sender: &ComponentSender<App>) {
    if bench::is_enabled() {
        return;
    }
    let input = sender.input_sender().clone();
    relm4::spawn_local(async move {
        let id = tdlib::client_id();
        if let Ok(Messages::Messages(page)) =
            functions::get_chat_scheduled_messages(chat_id, id).await
        {
            input.emit(AppMsg::Scheduled(
                page.messages.into_iter().flatten().collect(),
            ));
        }
    });
}
