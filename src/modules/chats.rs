use tdlib_rs::enums::ChatList;
use tdlib_rs::functions;
use tdlib_rs::types::ChatNotificationSettings;

use crate::libs::tdlib;
use crate::libs::tdlib::{MUTE_FOREVER_S, TdError, call};

pub async fn set_muted(
    chat_id: i64,
    settings: ChatNotificationSettings,
    is_muted: bool,
) -> Result<(), TdError> {
    let seconds = if is_muted { MUTE_FOREVER_S } else { 0 };
    mute_for(chat_id, settings, seconds).await
}

pub async fn mute_for(
    chat_id: i64,
    mut settings: ChatNotificationSettings,
    seconds: i32,
) -> Result<(), TdError> {
    settings.use_default_mute_for = false;
    settings.mute_for = seconds;
    call(functions::set_chat_notification_settings(
        chat_id,
        settings,
        tdlib::client_id(),
    ))
    .await
}

/// The chat does what all others of its kind do.
pub async fn use_default_notifications(chat_id: i64) -> Result<(), TdError> {
    let settings = ChatNotificationSettings {
        use_default_mute_for: true,
        use_default_sound: true,
        use_default_show_preview: true,
        use_default_mute_stories: true,
        use_default_story_sound: true,
        use_default_show_story_poster: true,
        use_default_disable_pinned_message_notifications: true,
        use_default_disable_mention_notifications: true,
        ..Default::default()
    };
    let client = tdlib::client_id();
    call(functions::set_chat_notification_settings(
        chat_id, settings, client,
    ))
    .await
}

pub async fn set_marked_unread(chat_id: i64, is_marked: bool) -> Result<(), TdError> {
    call(functions::toggle_chat_is_marked_as_unread(
        chat_id,
        is_marked,
        tdlib::client_id(),
    ))
    .await
}

pub async fn mark_read(chat_id: i64, last_message_id: i64) -> Result<(), TdError> {
    call(functions::view_messages(
        chat_id,
        vec![last_message_id],
        None,
        true,
        tdlib::client_id(),
    ))
    .await
    .map(|_| ())
}

pub async fn set_pinned(list: ChatList, chat_id: i64, is_pinned: bool) -> Result<(), TdError> {
    call(functions::toggle_chat_is_pinned(
        list,
        chat_id,
        is_pinned,
        tdlib::client_id(),
    ))
    .await
}

/// How many chats Telegram lets this account pin in a list; more with Premium.
pub async fn pinned_max(list: &ChatList) -> Option<i64> {
    let option = match list {
        ChatList::Main => "pinned_chat_count_max",
        ChatList::Archive => "pinned_archived_chat_count_max",
        // Pinned chats count as chosen ones there.
        ChatList::Folder(_) => "chat_folder_chosen_chat_count_max",
    };
    tdlib::option_integer(option).await
}

pub async fn set_archived(chat_id: i64, is_archived: bool) -> Result<(), TdError> {
    let list = if is_archived {
        ChatList::Archive
    } else {
        ChatList::Main
    };
    call(functions::add_chat_to_list(
        chat_id,
        list,
        tdlib::client_id(),
    ))
    .await
}
