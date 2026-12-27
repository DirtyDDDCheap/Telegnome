//! What is known about communities. Telegram only remembers which of them the user wants to see
//! as one chat; putting their chats behind one row is up to the app.

use std::collections::HashMap;

use tdlib_rs::enums::{ChatList, CommunityMemberStatus};
use tdlib_rs::functions;
use tdlib_rs::types::{ChatNotificationSettings, Community, CommunityFullInfo};

use crate::libs::tdlib::{MUTE_FOREVER_S, TdError, call, client_id};

#[derive(Default)]
pub struct Communities {
    known: HashMap<i64, Community>,
    /// Asked for only when a community is shown.
    full: HashMap<i64, CommunityFullInfo>,
    /// The community of each chat of the communities in `full`.
    of_chat: HashMap<i64, i64>,
    /// The chats that each community had before its last change.
    former: HashMap<i64, Vec<i64>>,
}

impl Communities {
    pub fn set(&mut self, community: Community) {
        self.known.insert(community.id, community);
    }

    pub fn set_full(&mut self, id: i64, info: CommunityFullInfo) {
        let of_chat = std::mem::take(&mut self.of_chat);
        let (former, others): (HashMap<i64, i64>, _) = of_chat
            .into_iter()
            .partition(|(_, community)| *community == id);
        self.of_chat = others;
        self.former.insert(id, former.into_keys().collect());
        for chat in &info.chats {
            self.of_chat.insert(chat.chat_id, id);
        }
        self.full.insert(id, info);
    }

    pub fn get(&self, id: i64) -> Option<&Community> {
        self.known.get(&id)
    }

    pub fn full(&self, id: i64) -> Option<&CommunityFullInfo> {
        self.full.get(&id)
    }

    /// The chats whose rows a change of the community may show or hide.
    pub fn touched_chats(&self, id: i64) -> impl Iterator<Item = i64> {
        let chats = self.full.get(&id).into_iter().flat_map(|info| &info.chats);
        let former = self.former.get(&id).into_iter().flatten().copied();
        chats.map(|chat| chat.chat_id).chain(former)
    }

    /// The communities with a row in the chat list.
    pub fn collapsed(&self) -> impl Iterator<Item = i64> {
        self.known
            .values()
            .filter(|known| is_collapsed(known) && self.full.contains_key(&known.id))
            .map(|known| known.id)
    }

    /// The community whose row stands for the chat.
    pub fn collapsed_of(&self, chat_id: i64) -> Option<i64> {
        let id = *self.of_chat.get(&chat_id)?;
        self.known.get(&id).is_some_and(is_collapsed).then_some(id)
    }

    /// Its chats have to be known before they can go behind one row.
    pub fn is_missing(&self, id: i64) -> bool {
        self.known.get(&id).is_some_and(is_collapsed) && !self.full.contains_key(&id)
    }

    pub fn is_muted(&self, id: i64) -> bool {
        self.full.get(&id).is_some_and(|info| {
            let settings = &info.notification_settings;
            !settings.use_default_mute_for && settings.mute_for > 0
        })
    }

    /// What the chat's community sets for all of its chats.
    pub fn settings_of(&self, chat_id: i64) -> Option<&ChatNotificationSettings> {
        let info = self.full.get(self.of_chat.get(&chat_id)?)?;
        Some(&info.notification_settings)
    }
}

fn is_collapsed(community: &Community) -> bool {
    community.are_chats_collapsed && community.have_access
}

/// Folders name their chats one by one, so a community stays unfolded in them.
pub fn is_grouped_in(list: &ChatList) -> bool {
    !matches!(list, ChatList::Folder(_))
}

/// Far below every chat id of Telegram.
const FIRST_ROW_ID: i64 = i64::MIN;

/// The id of a community among the chats of a list.
pub fn row_id(community_id: i64) -> i64 {
    FIRST_ROW_ID + community_id
}

pub fn from_row_id(row_id: i64) -> Option<i64> {
    (row_id < FIRST_ROW_ID / 2).then(|| row_id - FIRST_ROW_ID)
}

/// What the user may do in a community.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Powers {
    pub is_owner: bool,
    pub is_admin: bool,
    pub can_change_info: bool,
    /// Adds and removes chats, and answers the requests to add one.
    pub can_edit_chats: bool,
    /// Adds a chat without asking.
    pub can_add_chats: bool,
    pub can_promote: bool,
    pub can_ban: bool,
}

impl Powers {
    pub fn over(community: &Community) -> Self {
        let can_everyone_add = community.permissions.can_edit_chat_list;
        match &community.status {
            CommunityMemberStatus::Creator => Self {
                is_owner: true,
                is_admin: true,
                can_change_info: true,
                can_edit_chats: true,
                can_add_chats: true,
                can_promote: true,
                can_ban: true,
            },
            CommunityMemberStatus::Administrator(admin) => Self {
                is_owner: false,
                is_admin: true,
                can_change_info: admin.rights.can_change_info,
                can_edit_chats: admin.rights.can_edit_chat_list,
                can_add_chats: admin.rights.can_edit_chat_list || can_everyone_add,
                can_promote: admin.rights.can_promote_members,
                can_ban: admin.rights.can_ban_members,
            },
            CommunityMemberStatus::Member => Self {
                can_add_chats: can_everyone_add,
                ..Self::default()
            },
            CommunityMemberStatus::Left | CommunityMemberStatus::Banned => Self::default(),
        }
    }
}

/// Whether its chats show as one in the chat list.
pub async fn set_collapsed(id: i64, is_collapsed: bool) -> Result<(), TdError> {
    let request = functions::toggle_community_are_chats_collapsed(id, is_collapsed, client_id());
    call(request).await
}

pub async fn set_muted(
    id: i64,
    mut settings: ChatNotificationSettings,
    is_muted: bool,
) -> Result<(), TdError> {
    settings.use_default_mute_for = false;
    settings.mute_for = if is_muted { MUTE_FOREVER_S } else { 0 };
    let request = functions::set_community_notification_settings(id, settings, client_id());
    call(request).await
}

pub async fn remove_chat(id: i64, chat_id: i64) -> Result<(), TdError> {
    call(functions::remove_community_chat(id, chat_id, client_id())).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use tdlib_rs::types::{
        CommunityAdministratorRights, CommunityChat, CommunityMemberStatusAdministrator,
        CommunityPermissions,
    };

    const HIKES: i64 = 7;

    fn community(status: CommunityMemberStatus, are_chats_collapsed: bool) -> Community {
        Community {
            id: HIKES,
            have_access: true,
            name: "Hikes".into(),
            photo: None,
            date: 0,
            status,
            permissions: CommunityPermissions {
                can_edit_chat_list: false,
            },
            are_chats_collapsed,
        }
    }

    fn full(chat_ids: &[i64]) -> CommunityFullInfo {
        let chat = |&chat_id: &i64| CommunityChat {
            chat_id,
            ..CommunityChat::default()
        };
        CommunityFullInfo {
            photo: None,
            chats: chat_ids.iter().map(chat).collect(),
            administrator_count: 0,
            banned_count: 0,
            add_chat_request_count: 0,
            notification_settings: ChatNotificationSettings::default(),
        }
    }

    #[test]
    fn chats_go_behind_a_row_only_while_the_community_is_collapsed() {
        let mut communities = Communities::default();
        communities.set(community(CommunityMemberStatus::Member, true));
        assert!(communities.is_missing(HIKES));
        assert_eq!(communities.collapsed().count(), 0);

        communities.set_full(HIKES, full(&[-1, -2]));
        assert!(!communities.is_missing(HIKES));
        assert_eq!(communities.collapsed_of(-1), Some(HIKES));
        assert_eq!(communities.collapsed_of(-3), None);

        communities.set_full(HIKES, full(&[-2]));
        assert_eq!(communities.collapsed_of(-1), None);
        let touched: Vec<i64> = communities.touched_chats(HIKES).collect();
        assert!(touched.contains(&-1) && touched.contains(&-2));

        communities.set(community(CommunityMemberStatus::Member, false));
        assert_eq!(communities.collapsed_of(-2), None);
    }

    #[test]
    fn rows_of_communities_never_meet_a_chat() {
        assert_eq!(from_row_id(row_id(HIKES)), Some(HIKES));
        for chat_id in [1, -1, -1_002_147_483_647, -4_000_000_000_000] {
            assert_eq!(from_row_id(chat_id), None);
        }
    }

    #[test]
    fn an_admin_has_only_the_rights_that_were_given() {
        let status = CommunityMemberStatus::Administrator(CommunityMemberStatusAdministrator {
            can_be_edited: false,
            rights: CommunityAdministratorRights {
                can_manage_community: true,
                can_edit_chat_list: true,
                ..CommunityAdministratorRights::default()
            },
        });
        let powers = Powers::over(&community(status, false));
        assert!(powers.is_admin && powers.can_edit_chats && powers.can_add_chats);
        assert!(!powers.is_owner && !powers.can_ban && !powers.can_promote);
        let member = Powers::over(&community(CommunityMemberStatus::Member, false));
        assert_eq!(member, Powers::default());
    }
}
