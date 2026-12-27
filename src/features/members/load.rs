use tdlib_rs::enums::{
    self, BasicGroupFullInfo, ChatMemberStatus, ChatMembers, MessageSender, SupergroupFullInfo,
    SupergroupMembersFilter as Super,
};
use tdlib_rs::functions;
use tdlib_rs::types::{
    ChatMember, MessageSenderChat, MessageSenderUser, SupergroupMembersFilterBanned,
    SupergroupMembersFilterRestricted, SupergroupMembersFilterSearch,
};

use super::{Group, GroupKind};
use crate::components::chat_tile::ChatTileData;
use crate::libs::tdlib::{TdError, call, client_id};
use crate::modules::store::SharedStore;

/// The most that Telegram answers at once.
const PAGE_SIZE: i32 = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    Everyone,
    Administrators,
    /// Members with fewer rights than the others.
    Restricted,
    Removed,
}

#[derive(Debug)]
pub struct Page {
    pub members: Vec<ChatMember>,
    pub next_offset: Option<i32>,
}

pub async fn page(
    group: Group,
    filter: Filter,
    query: String,
    offset: i32,
) -> Result<Page, TdError> {
    if group.is_basic() {
        // A basic group has at most 200 members, all in one answer.
        let request = functions::get_basic_group_full_info(group.id, client_id());
        let BasicGroupFullInfo::BasicGroupFullInfo(info) = call(request).await?;
        let mut members = info.members;
        members.retain(|member| is_listed(filter, &member.status));
        return Ok(Page {
            members,
            next_offset: None,
        });
    }

    let filter = match filter {
        Filter::Everyone if query.is_empty() => Super::Recent,
        Filter::Everyone => Super::Search(SupergroupMembersFilterSearch { query }),
        Filter::Administrators => Super::Administrators,
        Filter::Restricted => Super::Restricted(SupergroupMembersFilterRestricted { query }),
        Filter::Removed => Super::Banned(SupergroupMembersFilterBanned { query }),
    };
    let request =
        functions::get_supergroup_members(group.id, Some(filter), offset, PAGE_SIZE, client_id());
    let ChatMembers::ChatMembers(found) = call(request).await?;
    let next = offset + PAGE_SIZE;
    // `total_count` is approximate, and pages can be short of members TDLib leaves out.
    let is_last = found.members.is_empty() || next >= found.total_count;
    Ok(Page {
        members: found.members,
        next_offset: (!is_last).then_some(next),
    })
}

fn is_listed(filter: Filter, status: &ChatMemberStatus) -> bool {
    match filter {
        Filter::Everyone => true,
        Filter::Administrators => matches!(
            status,
            ChatMemberStatus::Creator(_) | ChatMemberStatus::Administrator(_)
        ),
        Filter::Restricted => matches!(status, ChatMemberStatus::Restricted(_)),
        Filter::Removed => matches!(status, ChatMemberStatus::Banned(_)),
    }
}

/// What a supergroup or channel tells its members, or its administrators, about itself.
#[derive(Clone, Copy, Debug, Default)]
pub struct Details {
    pub can_get_members: bool,
    pub administrators: i32,
    pub removed: i32,
    pub slow_mode_delay: i32,
    pub is_history_visible: bool,
}

pub async fn details(group: Group) -> Result<Details, TdError> {
    match group.kind {
        GroupKind::Basic => {
            let request = functions::get_basic_group_full_info(group.id, client_id());
            let BasicGroupFullInfo::BasicGroupFullInfo(info) = call(request).await?;
            let is_admin = |member: &&ChatMember| is_listed(Filter::Administrators, &member.status);
            Ok(Details {
                can_get_members: true,
                administrators: info.members.iter().filter(is_admin).count() as i32,
                ..Details::default()
            })
        }
        GroupKind::Super => {
            let request = functions::get_supergroup_full_info(group.id, client_id());
            let SupergroupFullInfo::SupergroupFullInfo(info) = call(request).await?;
            Ok(Details {
                can_get_members: info.can_get_members,
                administrators: info.administrator_count,
                removed: info.banned_count,
                slow_mode_delay: info.slow_mode_delay,
                is_history_visible: info.is_all_history_available,
            })
        }
    }
}

pub fn id_of(sender: &MessageSender) -> i64 {
    match sender {
        MessageSender::User(user) => user.user_id,
        MessageSender::Chat(chat) => chat.chat_id,
    }
}

/// Chats have negative ids, so they never meet a user's.
pub fn sender_of(id: i64) -> MessageSender {
    if id > 0 {
        MessageSender::User(MessageSenderUser { user_id: id })
    } else {
        MessageSender::Chat(MessageSenderChat { chat_id: id })
    }
}

/// The updates with new people can still be on their way to the store.
pub async fn know_people(store: &SharedStore, members: &[ChatMember]) {
    for member in members {
        if let MessageSender::User(user) = &member.member_id {
            know_person(store, user.user_id).await;
        }
    }
}

pub async fn know_person(store: &SharedStore, user_id: i64) {
    if store.borrow().users.contains_key(&user_id) {
        return;
    }
    let request = functions::get_user(user_id, client_id());
    if let Ok(enums::User::User(user)) = call(request).await {
        store.borrow_mut().users.insert(user.id, user);
    }
}

/// `None` for someone Telegram tells nothing about.
pub fn tile(store: &SharedStore, id: i64) -> Option<ChatTileData> {
    let store = store.borrow();
    match store.users.get(&id) {
        Some(user) => Some(ChatTileData::from_user(user)),
        None => store.chats.get(&id).map(|chat| ChatTileData {
            subtitle: store.chat_subtitle(chat),
            ..ChatTileData::from_chat(&store, chat, false)
        }),
    }
}
