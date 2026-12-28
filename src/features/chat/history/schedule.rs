//! The chat's messages that wait for their time, as a page of their own.

use tdlib_rs::enums::MessageSchedulingState;

use super::*;
use crate::components::widgets::confirm;
use crate::features::schedule::{self, Purpose, Question};

impl MessageHistory {
    pub(super) fn open_schedule(&mut self, chat_id: i64, sender: &ComponentSender<Self>) {
        self.close(sender);
        self.chat_id = Some(chat_id);
        self.is_schedule = true;
        self.generation += 1;
        self.load_older(sender);
    }

    pub(super) fn show_only(
        &mut self,
        chat_id: i64,
        messages: &[Message],
        sender: &ComponentSender<Self>,
    ) {
        self.close(sender);
        self.chat_id = Some(chat_id);
        (self.is_fixed, self.is_preview) = (true, true);
        self.generation += 1;
        (self.has_more, self.has_newer) = (false, false);
        self.insert_messages(0, messages, sender);
        self.scroll_to_bottom();
    }

    /// In the order they go out, which is the order of their ids.
    pub(super) fn insert_scheduled(&mut self, message: &Message, sender: &ComponentSender<Self>) {
        let position = self
            .messages
            .find(|row| row.id > message.id)
            .unwrap_or(self.messages.len());
        let is_last = position == self.messages.len();
        self.insert_messages(position, std::slice::from_ref(message), sender);
        if is_last {
            self.scroll_to_bottom();
        }
    }

    pub(super) fn send_now(&self, message_id: i64, sender: &ComponentSender<Self>) {
        self.move_to(self.album_ids(message_id), None, sender);
    }

    pub(super) fn ask_reschedule(
        &self,
        message_id: i64,
        root: &gtk::Overlay,
        sender: &ComponentSender<Self>,
    ) {
        let Some((_, row)) = self.find_row(message_id) else {
            return;
        };
        let store = self.store.borrow();
        let chat = self.chat_id.and_then(|id| store.chats.get(&id));
        let question = Question {
            purpose: Purpose::of_message(chat.is_some_and(|chat| store.is_saved_messages(chat))),
            can_wait_online: chat.is_some_and(|chat| store.knows_online(chat)),
            current: row.scheduled,
        };
        drop(store);
        let sender = sender.clone();
        schedule::present(root, question, move |state| {
            sender.input(HistoryMsg::RescheduleTo { message_id, state });
        });
    }

    pub(super) fn reschedule(
        &self,
        message_id: i64,
        state: MessageSchedulingState,
        sender: &ComponentSender<Self>,
    ) {
        self.move_to(self.album_ids(message_id), Some(state), sender);
    }

    /// Without a time they go out at once.
    fn move_to(
        &self,
        message_ids: Vec<i64>,
        state: Option<MessageSchedulingState>,
        sender: &ComponentSender<Self>,
    ) {
        let Some(chat_id) = self.chat_id else {
            return;
        };
        sender.oneshot_command(async move {
            for message_id in message_ids {
                let id = tdlib::client_id();
                let moved = functions::edit_message_scheduling_state(
                    chat_id,
                    message_id,
                    state.clone(),
                    id,
                );
                if let Err(error) = moved.await {
                    return HistoryCmd::Notice(error.message);
                }
            }
            HistoryCmd::ScheduleChanged(chat_id)
        });
    }

    /// A message with a new time stands elsewhere, maybe under another id.
    pub(super) fn reload_schedule(&mut self, chat_id: i64, sender: &ComponentSender<Self>) {
        if self.is_schedule && self.chat_id == Some(chat_id) {
            self.open_schedule(chat_id, sender);
        }
    }

    pub(super) fn ask_clear_schedule(&self, root: &gtk::Overlay, sender: &ComponentSender<Self>) {
        let message_ids = self.message_ids();
        if !self.is_schedule || message_ids.is_empty() {
            return;
        }
        let sender = sender.clone();
        confirm(
            root,
            &gettext("Scheduled Messages"),
            &gettext("Are you sure you want to delete all scheduled messages?"),
            &gettext("Clear All"),
            move || {
                sender.input(HistoryMsg::ConfirmDelete {
                    message_ids: message_ids.clone(),
                    for_everyone: true,
                });
            },
        );
    }
}
