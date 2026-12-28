//! Links that lead to something inside Telegram.

use gettextrs::gettext;
use relm4::adw::{self, prelude::*};
use relm4::gtk;
use tdlib_rs::enums::{
    Chat, ChatInviteLinkInfo, ChatJoinResult, InternalLinkType, InviteLinkChatType,
    MessageLinkInfo, StickerSet, User,
};
use tdlib_rs::functions;
use tdlib_rs::types;

use crate::features::language;
use crate::libs::format;
use crate::libs::tdlib::{self, TdError, call};

#[derive(Debug)]
pub enum Destination {
    Chat(i64),
    Message {
        chat_id: i64,
        message_id: i64,
    },
    StartBot {
        chat_id: i64,
        parameter: String,
        /// Without a press on Start.
        is_automatic: bool,
    },
    Invite {
        link: String,
        info: Box<types::ChatInviteLinkInfo>,
    },
    Stickers(i64),
    Proxy(types::Proxy),
    Language(Box<types::LanguagePackInfo>),
    /// This app has nothing to show for it.
    Elsewhere,
}

pub async fn resolve(link: String) -> Result<Destination, TdError> {
    let id = tdlib::client_id();
    let kind = call(functions::get_internal_link_type(link, id)).await?;
    Ok(match kind {
        InternalLinkType::PublicChat(chat) => {
            Destination::Chat(public_chat(chat.chat_username).await?)
        }
        InternalLinkType::DirectMessagesChat(chat) => {
            Destination::Chat(public_chat(chat.channel_username).await?)
        }
        InternalLinkType::BotStart(bot) => Destination::StartBot {
            chat_id: public_chat(bot.bot_username).await?,
            parameter: bot.start_parameter,
            is_automatic: bot.autostart,
        },
        InternalLinkType::Message(message) => {
            let info = call(functions::get_message_link_info(message.url, id)).await?;
            let MessageLinkInfo::MessageLinkInfo(info) = info;
            match info.message {
                Some(message) => Destination::Message {
                    chat_id: info.chat_id,
                    message_id: message.id,
                },
                None if info.chat_id != 0 => Destination::Chat(info.chat_id),
                None => {
                    return Err(TdError::from(types::Error {
                        code: 404,
                        message: gettext("This message doesn't exist, or you can't see it"),
                    }));
                }
            }
        }
        InternalLinkType::ChatInvite(invite) => {
            let link = invite.invite_link;
            let info = call(functions::check_chat_invite_link(link.clone(), id)).await?;
            let ChatInviteLinkInfo::ChatInviteLinkInfo(info) = info;
            // Otherwise the chat is only open for a while, or not at all.
            if info.chat_id != 0 && info.accessible_for == 0 {
                Destination::Chat(info.chat_id)
            } else {
                Destination::Invite {
                    link,
                    info: Box::new(info),
                }
            }
        }
        InternalLinkType::StickerSet(set) => {
            let set = call(functions::search_sticker_set(
                set.sticker_set_name,
                false,
                id,
            ));
            let StickerSet::StickerSet(set) = set.await?;
            Destination::Stickers(set.id)
        }
        InternalLinkType::Proxy(types::InternalLinkTypeProxy { proxy: Some(proxy) }) => {
            Destination::Proxy(proxy)
        }
        InternalLinkType::LanguagePack(pack) => {
            Destination::Language(Box::new(language::link::info(pack.language_pack_id).await?))
        }
        InternalLinkType::UserPhoneNumber(user) => {
            let user = functions::search_user_by_phone_number(user.phone_number, false, id);
            private_chat(call(user).await?).await?
        }
        InternalLinkType::UserToken(user) => {
            private_chat(call(functions::search_user_by_token(user.token, id)).await?).await?
        }
        _ => Destination::Elsewhere,
    })
}

async fn public_chat(username: String) -> Result<i64, TdError> {
    let chat = functions::search_public_chat(username, tdlib::client_id());
    call(chat).await.map(|Chat::Chat(chat)| chat.id)
}

async fn private_chat(User::User(user): User) -> Result<Destination, TdError> {
    let chat = functions::create_private_chat(user.id, false, tdlib::client_id());
    let Chat::Chat(chat) = call(chat).await?;
    Ok(Destination::Chat(chat.id))
}

/// Shows what an invite link leads to. `on_join` gets the chat, or what to tell the user.
pub fn ask_to_join(
    parent: &impl IsA<gtk::Widget>,
    link: String,
    info: &types::ChatInviteLinkInfo,
    on_join: impl Fn(Result<i64, String>) + Clone + 'static,
) {
    let is_channel = matches!(info.r#type, InviteLinkChatType::Channel);
    let mut lines = vec![if is_channel {
        format::subscribers(info.member_count)
    } else {
        format::members(info.member_count)
    }];
    if !info.description.is_empty() {
        lines.push(info.description.clone());
    }
    if info.creates_join_request {
        lines.push(if is_channel {
            gettext("New subscribers of this channel are approved by its admins.")
        } else {
            gettext("New members of this group are approved by its admins.")
        });
    }

    let dialog = adw::AlertDialog::new(Some(&info.title), Some(&lines.join("\n\n")));
    let cancel = gettext("_Cancel");
    let join = if info.creates_join_request {
        gettext("Request to Join")
    } else {
        gettext("Join")
    };
    dialog.add_responses(&[("cancel", &cancel), ("join", &join)]);
    dialog.set_response_appearance("join", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("join"));
    dialog.set_close_response("cancel");
    dialog.connect_response(Some("join"), move |_, _| {
        let (link, on_join) = (link.clone(), on_join.clone());
        relm4::spawn_local(async move { on_join(join_by(link).await) });
    });
    dialog.present(Some(parent));
}

async fn join_by(link: String) -> Result<i64, String> {
    let joined = call(functions::join_chat_by_invite_link(
        link,
        tdlib::client_id(),
    ));
    match joined.await.map_err(|error| error.to_string())? {
        ChatJoinResult::Success(joined) => Ok(joined.chat_id),
        ChatJoinResult::RequestSent => Err(gettext("Join request sent")),
        ChatJoinResult::GuardBotApprovalRequired(_) | ChatJoinResult::Declined => {
            Err(gettext("A bot of this chat decides who may join"))
        }
    }
}
