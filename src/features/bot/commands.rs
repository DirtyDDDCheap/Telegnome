//! The commands that a bot, or the bots of a group, understand.

use tdlib_rs::enums::{BasicGroupFullInfo, ChatType, SupergroupFullInfo, UserFullInfo};
use tdlib_rs::functions;
use tdlib_rs::types::{BotCommands, User};

use crate::libs::tdlib::{self, call};

#[derive(Clone, Debug, PartialEq)]
pub struct Command {
    /// With the slash, and in a group with the bot's name.
    pub text: String,
    pub description: String,
}

/// `chat_type` of a private chat with a bot or of a group.
pub async fn load(chat_type: ChatType) -> Vec<Command> {
    let id = tdlib::client_id();
    match chat_type {
        ChatType::Private(chat) => {
            let info = call(functions::get_user_full_info(chat.user_id, id)).await;
            let Ok(UserFullInfo::UserFullInfo(info)) = info else {
                return Vec::new();
            };
            let commands = info.bot_info.map(|info| info.commands);
            let commands = commands.unwrap_or_default().into_iter();
            commands
                .map(|command| Command {
                    text: format!("/{}", command.command),
                    description: command.description,
                })
                .collect()
        }
        ChatType::BasicGroup(group) => {
            let info = functions::get_basic_group_full_info(group.basic_group_id, id);
            let Ok(BasicGroupFullInfo::BasicGroupFullInfo(info)) = call(info).await else {
                return Vec::new();
            };
            of_group(info.bot_commands).await
        }
        ChatType::Supergroup(group) => {
            let info = functions::get_supergroup_full_info(group.supergroup_id, id);
            let Ok(SupergroupFullInfo::SupergroupFullInfo(info)) = call(info).await else {
                return Vec::new();
            };
            of_group(info.bot_commands).await
        }
        ChatType::Secret(_) => Vec::new(),
    }
}

/// Several bots may know the same command, so each names its bot.
async fn of_group(bots: Vec<BotCommands>) -> Vec<Command> {
    let mut all = Vec::new();
    for bot in bots {
        let user = call(functions::get_user(bot.bot_user_id, tdlib::client_id())).await;
        let Ok(tdlib_rs::enums::User::User(user)) = user else {
            continue;
        };
        let suffix = suffix(&user);
        all.extend(bot.commands.into_iter().map(|command| Command {
            text: format!("/{}{suffix}", command.command),
            description: command.description,
        }));
    }
    all
}

fn suffix(bot: &User) -> String {
    let usernames = bot.usernames.as_ref();
    let username = usernames.and_then(|names| names.active_usernames.first());
    username.map_or(String::new(), |name| format!("@{name}"))
}
