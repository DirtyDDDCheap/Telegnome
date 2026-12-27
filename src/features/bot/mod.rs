//! What bots add to a chat: buttons under their messages, a keyboard of answers and commands.

pub mod commands;
pub mod inline_keyboard;
pub mod inline_query;
pub mod location_access;
pub mod press;
pub mod reply_keyboard;

use gettextrs::gettext;
use tdlib_rs::enums::{BlockList, ButtonStyle, MessageSender, UserFullInfo, UserType};
use tdlib_rs::functions;
use tdlib_rs::types::{Chat, MessageSenderUser};

use crate::libs::tdlib::{self, TdError, call};
use crate::modules::store::{Store, is_private};

/// What has to happen before the user can write in a private chat.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gate {
    Start,
    /// The user blocked the bot.
    Restart,
    Unblock,
}

impl Gate {
    pub fn of(store: &Store, chat: &Chat) -> Option<Self> {
        if !is_private(chat) || store.is_saved_messages(chat) {
            return None;
        }
        let is_bot = is_bot(store, chat.id);
        match chat.block_list {
            Some(BlockList::Main) if is_bot => Some(Gate::Restart),
            Some(BlockList::Main) => Some(Gate::Unblock),
            _ => (is_bot && chat.last_message.is_none()).then_some(Gate::Start),
        }
    }

    pub fn label(self) -> String {
        match self {
            Gate::Start => gettext("Start"),
            Gate::Restart => gettext("Restart"),
            Gate::Unblock => gettext("Unblock"),
        }
    }

    /// `parameter` comes from the link that led to the bot.
    pub async fn pass(self, chat_id: i64, parameter: String) -> Result<(), TdError> {
        // A private chat has the id of its user.
        let client_id = tdlib::client_id();
        if self != Gate::Start {
            let sender = MessageSender::User(MessageSenderUser { user_id: chat_id });
            call(functions::set_message_sender_block_list(
                sender, None, client_id,
            ))
            .await?;
        }
        if self != Gate::Unblock {
            let start = functions::send_bot_start_message(chat_id, chat_id, parameter, client_id);
            call(start).await?;
        }
        Ok(())
    }
}

pub fn is_bot(store: &Store, user_id: i64) -> bool {
    let user = store.users.get(&user_id);
    user.is_some_and(|user| matches!(user.r#type, UserType::Bot(_)))
}

/// What the bot says it can do.
pub async fn description(bot_id: i64) -> Option<String> {
    let UserFullInfo::UserFullInfo(info) =
        call(functions::get_user_full_info(bot_id, tdlib::client_id()))
            .await
            .ok()?;
    info.bot_info
        .map(|info| info.description)
        .filter(|description| !description.is_empty())
}

fn style_class(style: &ButtonStyle) -> Option<&'static str> {
    match style {
        ButtonStyle::Primary => Some("primary"),
        ButtonStyle::Danger => Some("danger"),
        ButtonStyle::Success => Some("success"),
        ButtonStyle::Default | ButtonStyle::Link => None,
    }
}
