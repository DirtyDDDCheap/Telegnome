use tdlib_rs::enums::{ChatMemberStatus, ChatType};
use tdlib_rs::types::{Chat, ChatPermissions};

pub fn status_can_pin(
    status: &ChatMemberStatus,
    permissions: &ChatPermissions,
    is_channel: bool,
) -> bool {
    match status {
        ChatMemberStatus::Creator(_) => true,
        // TDLib documents `can_pin_messages` for groups only: channels use `can_edit_messages`.
        ChatMemberStatus::Administrator(a) if is_channel => a.rights.can_edit_messages,
        ChatMemberStatus::Administrator(a) => a.rights.can_pin_messages,
        ChatMemberStatus::Member(_) => !is_channel && permissions.can_pin_messages,
        ChatMemberStatus::Restricted(r) => !is_channel && r.permissions.can_pin_messages,
        ChatMemberStatus::Left | ChatMemberStatus::Banned(_) => false,
    }
}

pub fn status_can_send(
    status: &ChatMemberStatus,
    permissions: &ChatPermissions,
    is_channel: bool,
) -> bool {
    match status {
        ChatMemberStatus::Creator(_) => true,
        ChatMemberStatus::Administrator(a) if is_channel => a.rights.can_post_messages,
        ChatMemberStatus::Administrator(_) => true,
        ChatMemberStatus::Member(_) => !is_channel && permissions.can_send_basic_messages,
        ChatMemberStatus::Restricted(r) => !is_channel && r.permissions.can_send_basic_messages,
        ChatMemberStatus::Left | ChatMemberStatus::Banned(_) => false,
    }
}

/// Whether a group lets its member send voice or round video messages.
pub fn status_can_record(
    status: &ChatMemberStatus,
    permissions: &ChatPermissions,
    is_video: bool,
) -> bool {
    let permissions = match status {
        ChatMemberStatus::Member(_) => permissions,
        ChatMemberStatus::Restricted(r) => &r.permissions,
        _ => return true,
    };
    if is_video {
        permissions.can_send_video_notes
    } else {
        permissions.can_send_voice_notes
    }
}

pub fn status_can_edit_info(
    status: &ChatMemberStatus,
    permissions: &ChatPermissions,
    is_channel: bool,
) -> bool {
    match status {
        ChatMemberStatus::Creator(_) => true,
        ChatMemberStatus::Administrator(a) => a.rights.can_change_info,
        ChatMemberStatus::Member(_) => !is_channel && permissions.can_change_info,
        ChatMemberStatus::Restricted(r) => !is_channel && r.permissions.can_change_info,
        ChatMemberStatus::Left | ChatMemberStatus::Banned(_) => false,
    }
}

pub fn status_can_manage_topics(status: &ChatMemberStatus) -> bool {
    match status {
        ChatMemberStatus::Creator(_) => true,
        ChatMemberStatus::Administrator(a) => a.rights.can_manage_topics,
        _ => false,
    }
}

pub fn status_can_create_topics(status: &ChatMemberStatus, permissions: &ChatPermissions) -> bool {
    match status {
        ChatMemberStatus::Member(_) => permissions.can_create_topics,
        ChatMemberStatus::Restricted(r) => r.permissions.can_create_topics,
        _ => status_can_manage_topics(status),
    }
}

/// The messages of others.
pub fn status_can_delete(status: &ChatMemberStatus) -> bool {
    match status {
        ChatMemberStatus::Creator(_) => true,
        ChatMemberStatus::Administrator(a) => a.rights.can_delete_messages,
        _ => false,
    }
}

pub fn is_channel(chat: &Chat) -> bool {
    matches!(&chat.r#type, ChatType::Supergroup(t) if t.is_channel)
}
pub fn status_can_join(status: &ChatMemberStatus) -> bool {
    matches!(status, ChatMemberStatus::Left)
}
