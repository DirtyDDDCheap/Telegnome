//! Blocking the person or the bot of a private chat, and letting them write again.

use gettextrs::gettext;
use relm4::ComponentSender;
use relm4::adw::prelude::*;
use tdlib_rs::enums::{BlockList, MessageSender};
use tdlib_rs::functions;
use tdlib_rs::types::{Chat, MessageSenderUser};

use super::{Profile, ProfileMsg};
use crate::components::widgets::confirm;
use crate::features::bot::{Gate, is_bot};
use crate::libs::tdlib::{self, call};
use crate::modules::store::{Store, is_private};

/// Telegram itself writes from here: codes for logging in, for example.
const SERVICE_USER: i64 = 777_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    BlockUser,
    BlockBot,
    Allow(Gate),
}

impl Action {
    pub fn of(store: &Store, chat: &Chat) -> Option<Self> {
        if !is_private(chat) || store.is_saved_messages(chat) || chat.id == SERVICE_USER {
            return None;
        }
        Some(match Gate::of(store, chat) {
            Some(gate @ (Gate::Restart | Gate::Unblock)) => Action::Allow(gate),
            _ if is_bot(store, chat.id) => Action::BlockBot,
            _ => Action::BlockUser,
        })
    }

    pub fn label(self) -> String {
        match self {
            Action::BlockUser => gettext("Block User"),
            Action::BlockBot => gettext("Block Bot"),
            Action::Allow(Gate::Restart) => gettext("Restart Bot"),
            Action::Allow(_) => gettext("Unblock"),
        }
    }

    pub fn is_blocking(self) -> bool {
        !matches!(self, Action::Allow(_))
    }

    /// The row changes once Telegram tells about the new state.
    pub fn run(
        self,
        chat_id: i64,
        name: &str,
        parent: &impl IsA<relm4::gtk::Widget>,
        sender: &ComponentSender<Profile>,
    ) {
        let sender = sender.input_sender().clone();
        match self {
            Action::Allow(gate) => {
                relm4::spawn_local(async move {
                    if let Err(error) = gate.pass(chat_id, String::new()).await {
                        sender.emit(ProfileMsg::Toast(error.to_string()));
                    }
                });
            }
            // As easy to take back as the question would be to answer.
            Action::BlockBot => block(chat_id, sender),
            Action::BlockUser => confirm(
                parent,
                &self.label(),
                &gettext("Do you want to block {name} from messaging and calling you on Telegram?")
                    .replace("{name}", name),
                &gettext("Block"),
                move || block(chat_id, sender.clone()),
            ),
        }
    }
}

/// A private chat has the id of its user.
fn block(user_id: i64, sender: relm4::Sender<ProfileMsg>) {
    let client_id = tdlib::client_id();
    relm4::spawn_local(async move {
        let request = functions::set_message_sender_block_list(
            MessageSender::User(MessageSenderUser { user_id }),
            Some(BlockList::Main),
            client_id,
        );
        if let Err(error) = call(request).await {
            sender.emit(ProfileMsg::Toast(error.to_string()));
        }
    });
}
