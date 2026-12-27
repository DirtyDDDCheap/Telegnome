//! What an administrator may do, what a member may not, and what the user may change about both.

use gettextrs::gettext;
use tdlib_rs::enums::ChatMemberStatus;
use tdlib_rs::types::{ChatAdministratorRights, ChatPermissions};

use super::Group;

/// A switch of a dialog: its label and its place in the rights.
pub struct Right<R> {
    pub label: fn() -> String,
    pub flag: fn(&mut R) -> &mut bool,
}

pub type AdminRight = Right<ChatAdministratorRights>;
pub type Permission = Right<ChatPermissions>;

impl<R: Clone> Right<R> {
    pub fn is_on(&self, rights: &R) -> bool {
        *(self.flag)(&mut rights.clone())
    }
}

macro_rules! right {
    ($label:expr, $flag:ident) => {
        Right {
            label: || $label,
            flag: |rights| &mut rights.$flag,
        }
    };
}

const GROUP_RIGHTS: &[AdminRight] = &[
    right!(gettext("Change Group Info"), can_change_info),
    right!(gettext("Delete Messages"), can_delete_messages),
    right!(gettext("Ban Users"), can_restrict_members),
    right!(gettext("Invite Users via Link"), can_invite_users),
    right!(gettext("Pin Messages"), can_pin_messages),
    right!(gettext("Manage Video Chats"), can_manage_video_chats),
    right!(gettext("Remain Anonymous"), is_anonymous),
    right!(gettext("Add New Admins"), can_promote_members),
];

const TOPIC_RIGHT: AdminRight = right!(gettext("Manage Topics"), can_manage_topics);

const CHANNEL_RIGHTS: &[AdminRight] = &[
    right!(gettext("Change Channel Info"), can_change_info),
    right!(gettext("Post Messages"), can_post_messages),
    right!(gettext("Edit Messages"), can_edit_messages),
    right!(gettext("Delete Messages"), can_delete_messages),
    right!(gettext("Add Subscribers"), can_invite_users),
    right!(
        gettext("Manage Direct Messages"),
        can_manage_direct_messages
    ),
    right!(gettext("Manage Video Chats"), can_manage_video_chats),
    right!(gettext("Add New Admins"), can_promote_members),
];

const PERMISSIONS: &[Permission] = &[
    right!(gettext("Send Messages"), can_send_basic_messages),
    right!(gettext("Send Photos"), can_send_photos),
    right!(gettext("Send Videos"), can_send_videos),
    right!(gettext("Send Files"), can_send_documents),
    right!(gettext("Send Music"), can_send_audios),
    right!(gettext("Send Voice Messages"), can_send_voice_notes),
    right!(gettext("Send Video Messages"), can_send_video_notes),
    right!(gettext("Send Stickers & GIFs"), can_send_other_messages),
    right!(gettext("Send Polls"), can_send_polls),
    right!(gettext("Embed Links"), can_add_link_previews),
    right!(gettext("Send Reactions"), can_react_to_messages),
    right!(gettext("Add Members"), can_invite_users),
    right!(gettext("Pin Messages"), can_pin_messages),
    right!(gettext("Change Group Info"), can_change_info),
];

const TOPIC_PERMISSION: Permission = right!(gettext("Create Topics"), can_create_topics);

pub fn admin_rights(group: Group) -> Vec<&'static AdminRight> {
    if group.is_channel {
        return CHANNEL_RIGHTS.iter().collect();
    }
    let topics = group.is_forum.then_some(&TOPIC_RIGHT);
    GROUP_RIGHTS.iter().chain(topics).collect()
}

pub fn permissions(group: Group) -> Vec<&'static Permission> {
    let topics = group.is_forum.then_some(&TOPIC_PERMISSION);
    PERMISSIONS.iter().chain(topics).collect()
}

/// The rights the user can give away: all of them as the owner, else their own ones.
pub fn can_grant(own: &ChatMemberStatus, right: &AdminRight) -> bool {
    match own {
        ChatMemberStatus::Creator(_) => true,
        ChatMemberStatus::Administrator(own) => right.is_on(&own.rights),
        _ => false,
    }
}

/// What a new administrator starts with, as in the other clients: everything the user can give
/// but the right to name more administrators and to stay anonymous.
pub fn suggested(group: Group, own: &ChatMemberStatus) -> ChatAdministratorRights {
    let mut rights = ChatAdministratorRights {
        can_manage_chat: true,
        ..ChatAdministratorRights::default()
    };
    for right in admin_rights(group) {
        *(right.flag)(&mut rights) = can_grant(own, right);
    }
    rights.is_anonymous = false;
    rights.can_promote_members = false;
    rights
}

/// What the user can do to one member.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Powers {
    pub can_promote: bool,
    /// The member is an administrator whose rights the user can change.
    pub can_edit_rights: bool,
    pub can_restrict: bool,
    pub can_remove: bool,
    pub can_unban: bool,
}

pub fn can_promote(own: &ChatMemberStatus) -> bool {
    match own {
        ChatMemberStatus::Creator(_) => true,
        ChatMemberStatus::Administrator(own) => own.rights.can_promote_members,
        _ => false,
    }
}

/// Other members can only add people themselves.
pub fn can_manage_links(own: &ChatMemberStatus) -> bool {
    match own {
        ChatMemberStatus::Creator(_) => true,
        ChatMemberStatus::Administrator(admin) => admin.rights.can_invite_users,
        _ => false,
    }
}

pub fn can_restrict(own: &ChatMemberStatus) -> bool {
    match own {
        ChatMemberStatus::Creator(_) => true,
        ChatMemberStatus::Administrator(own) => own.rights.can_restrict_members,
        _ => false,
    }
}

pub fn can_invite(own: &ChatMemberStatus, everyone: &ChatPermissions, is_channel: bool) -> bool {
    match own {
        ChatMemberStatus::Creator(_) => true,
        ChatMemberStatus::Administrator(own) => own.rights.can_invite_users,
        ChatMemberStatus::Member(_) => !is_channel && everyone.can_invite_users,
        ChatMemberStatus::Restricted(own) => own.is_member && own.permissions.can_invite_users,
        ChatMemberStatus::Left | ChatMemberStatus::Banned(_) => false,
    }
}

impl Powers {
    pub fn over(group: Group, own: &ChatMemberStatus, member: &ChatMemberStatus) -> Self {
        let (promotes, restricts) = (can_promote(own), can_restrict(own));
        match member {
            ChatMemberStatus::Creator(_) => Self::default(),
            ChatMemberStatus::Administrator(admin) => {
                let is_open = admin.can_be_edited
                    || group.is_basic() && matches!(own, ChatMemberStatus::Creator(_));
                Self {
                    can_edit_rights: is_open,
                    can_remove: is_open && restricts,
                    ..Self::default()
                }
            }
            ChatMemberStatus::Member(_) | ChatMemberStatus::Restricted(_) => Self {
                can_promote: promotes,
                can_restrict: restricts && !group.is_basic() && !group.is_channel,
                can_remove: restricts,
                ..Self::default()
            },
            ChatMemberStatus::Banned(_) => Self {
                can_unban: restricts,
                ..Self::default()
            },
            ChatMemberStatus::Left => Self::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tdlib_rs::types::{
        ChatMemberStatusAdministrator, ChatMemberStatusBanned, ChatMemberStatusCreator,
        ChatMemberStatusMember,
    };

    const GROUP: Group = Group {
        chat_id: -1,
        id: 1,
        kind: super::super::GroupKind::Super,
        is_channel: false,
        is_forum: false,
    };

    fn admin(can_be_edited: bool, set: impl Fn(&mut ChatAdministratorRights)) -> ChatMemberStatus {
        let mut rights = ChatAdministratorRights::default();
        set(&mut rights);
        ChatMemberStatus::Administrator(ChatMemberStatusAdministrator {
            can_be_edited,
            rights,
        })
    }

    fn owner() -> ChatMemberStatus {
        ChatMemberStatus::Creator(ChatMemberStatusCreator::default())
    }

    fn member() -> ChatMemberStatus {
        ChatMemberStatus::Member(ChatMemberStatusMember::default())
    }

    #[test]
    fn powers_of_an_owner() {
        let powers = Powers::over(GROUP, &owner(), &member());
        assert!(powers.can_promote && powers.can_restrict && powers.can_remove);
        assert!(!powers.can_unban && !powers.can_edit_rights);

        let banned = ChatMemberStatus::Banned(ChatMemberStatusBanned::default());
        assert!(Powers::over(GROUP, &owner(), &banned).can_unban);
        assert_eq!(Powers::over(GROUP, &owner(), &owner()), Powers::default());
    }

    #[test]
    fn members_have_no_powers() {
        assert_eq!(Powers::over(GROUP, &member(), &member()), Powers::default());
    }

    #[test]
    fn administrators_leave_those_of_others_alone() {
        let own = admin(false, |rights| {
            rights.can_restrict_members = true;
            rights.can_promote_members = true;
        });
        assert_eq!(
            Powers::over(GROUP, &own, &admin(false, |_| {})),
            Powers::default()
        );
        let powers = Powers::over(GROUP, &own, &admin(true, |_| {}));
        assert!(powers.can_edit_rights && powers.can_remove);
    }

    #[test]
    fn channels_restrict_nobody() {
        let channel = Group {
            is_channel: true,
            ..GROUP
        };
        let powers = Powers::over(channel, &owner(), &member());
        assert!(!powers.can_restrict && powers.can_remove);
    }

    #[test]
    fn suggested_rights_are_the_users_own() {
        let own = admin(false, |rights| {
            rights.can_delete_messages = true;
            rights.can_promote_members = true;
        });
        let rights = suggested(GROUP, &own);
        assert!(rights.can_manage_chat && rights.can_delete_messages);
        assert!(!rights.can_promote_members && !rights.can_restrict_members);
    }
}
