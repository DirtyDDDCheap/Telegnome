use gettextrs::gettext;
use std::cell::RefCell;
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};

use crate::libs::format::{self, format_last_seen};
use crate::modules::albums::Albums;
use crate::modules::communities::{self, Communities};
use crate::modules::identity::{Identity, Special, identity_of};
use crate::modules::permissions::{
    is_channel, status_can_create_topics, status_can_delete, status_can_edit_info, status_can_join,
    status_can_manage_topics, status_can_pin, status_can_record, status_can_send,
};
use crate::modules::saved::Saved;
use tdlib_rs::enums::{
    ChatAction, ChatList, ChatMemberStatus, ChatType, DraftMessageContent, MessageOrigin,
    MessageSender, NotificationSettingsScope, ReactionType, Update, UserStatus,
};
use tdlib_rs::types::{
    AccentColor, Background, BasicGroup, Chat, ChatFolderInfo, ChatPosition, DraftMessage,
    EmojiChatTheme, File, FormattedText, Message, MessageSenderChat, MessageSenderUser,
    ScopeNotificationSettings, Supergroup, UpdateAvailableMessageEffects, UpdateChatAction,
    UpdateScopeNotificationSettings, User, Usernames,
};

pub type SharedStore = Rc<RefCell<Store>>;

thread_local! {
    static SHARED: RefCell<Weak<RefCell<Store>>> = const { RefCell::new(Weak::new()) };
}

/// The store for menus that open on a row of a list, which has only its own data.
pub fn share(store: &SharedStore) {
    SHARED.set(Rc::downgrade(store));
}

pub fn shared() -> Option<SharedStore> {
    SHARED.with_borrow(Weak::upgrade)
}

#[derive(Default)]
pub struct Store {
    pub chats: HashMap<i64, Chat>,
    /// Chats that leave the lists already, while their removal can be undone.
    pub removed_chats: HashSet<i64>,
    pub users: HashMap<i64, User>,
    /// Chat folders in TDLib's order, and the position of the main list among them.
    pub chat_folders: Vec<ChatFolderInfo>,
    /// The rows of chats name their folders.
    pub are_folder_tags_shown: bool,
    pub main_chat_list_position: i32,
    /// What each kind of chat does by default, from `updateScopeNotificationSettings`.
    default_notifications: Vec<(NotificationSettingsScope, ScopeNotificationSettings)>,
    /// Unread chats of each list, from `updateUnreadChatCount`.
    unread_counts: Vec<(ChatList, i32)>,
    /// Of the main list.
    pub unread_totals: UnreadTotals,
    /// Who is typing (or recording, uploading…) in each chat. TDLib sends `Cancel` when it stops.
    actions: HashMap<i64, Vec<(MessageSender, ChatAction)>>,
    /// Groups as TDLib last sent them, by supergroup / basic group id.
    supergroups: HashMap<i64, Supergroup>,
    basic_groups: HashMap<i64, BasicGroup>,
    pub communities: Communities,
    pub albums: Albums,
    pub saved: Saved,
    pub effects: UpdateAvailableMessageEffects,
    /// The wallpapers of all chats, for the light and the dark theme.
    pub default_backgrounds: [Option<Background>; 2],
    pub chat_themes: Vec<EmojiChatTheme>,
    /// The colors of names after Telegram's first seven, and those the user may take.
    pub accent_colors: Vec<AccentColor>,
    pub own_accent_ids: Vec<i32>,
    /// What a double click gives, if the user chose so.
    pub quick_reaction: Option<ReactionType>,
    /// The supergroups and channels whose statistics the user may see.
    with_statistics: HashSet<i64>,
    /// The chat of each group, learned from `updateNewChat`.
    supergroup_chats: HashMap<i64, i64>,
    basic_group_chats: HashMap<i64, i64>,
    /// Online members by chat id; TDLib sends it for opened group chats.
    online_members: HashMap<i64, i32>,
    /// The user's own id and the Replies bot chat id, from `updateOption`.
    my_id: i64,
    replies_chat_id: i64,
}

/// Telegram itself writes there.
pub const SERVICE_CHAT: i64 = 777_000;

/// Telegram's id of the sound that each app has of its own.
pub const DEFAULT_SOUND: i64 = -1;

/// What is unread in the main list. Muted chats count only in the totals.
#[derive(Clone, Copy, Debug, Default)]
pub struct UnreadTotals {
    pub chats: i32,
    pub unmuted_chats: i32,
    pub messages: i32,
    pub unmuted_messages: i32,
}

impl Store {
    /// Applies a cache update. Returns the id of the chat whose row or header changed.
    /// A private chat has the same id as its user, so user updates return that id.
    pub fn apply(&mut self, update: Update) -> Option<i64> {
        match update {
            Update::NewChat(u) => {
                let id = u.chat.id;
                match &u.chat.r#type {
                    ChatType::Supergroup(t) => self.supergroup_chats.insert(t.supergroup_id, id),
                    ChatType::BasicGroup(t) => self.basic_group_chats.insert(t.basic_group_id, id),
                    _ => None,
                };
                self.chats.insert(id, u.chat);
                Some(id)
            }
            Update::Community(u) => {
                let id = u.community.id;
                self.communities.set(u.community);
                Some(communities::row_id(id))
            }
            Update::CommunityFullInfo(u) => {
                self.communities
                    .set_full(u.community_id, u.community_full_info);
                Some(communities::row_id(u.community_id))
            }
            Update::ChatTitle(u) => {
                self.chats.get_mut(&u.chat_id)?.title = u.title;
                Some(u.chat_id)
            }
            Update::ChatLastMessage(u) => {
                let chat = self.chats.get_mut(&u.chat_id)?;
                chat.last_message = u.last_message;
                chat.positions = u.positions;
                Some(u.chat_id)
            }
            Update::ChatMessageSender(u) => {
                self.chats.get_mut(&u.chat_id)?.message_sender_id = u.message_sender_id;
                Some(u.chat_id)
            }
            Update::ChatPermissions(u) => {
                self.chats.get_mut(&u.chat_id)?.permissions = u.permissions;
                Some(u.chat_id)
            }
            Update::ChatActionBar(u) => {
                self.chats.get_mut(&u.chat_id)?.action_bar = u.action_bar;
                Some(u.chat_id)
            }
            Update::ChatPendingJoinRequests(u) => {
                self.chats.get_mut(&u.chat_id)?.pending_join_requests = u.pending_join_requests;
                Some(u.chat_id)
            }
            Update::ChatMessageAutoDeleteTime(u) => {
                self.chats.get_mut(&u.chat_id)?.message_auto_delete_time =
                    u.message_auto_delete_time;
                Some(u.chat_id)
            }
            Update::ChatHasScheduledMessages(u) => {
                self.chats.get_mut(&u.chat_id)?.has_scheduled_messages = u.has_scheduled_messages;
                Some(u.chat_id)
            }
            Update::ChatViewAsTopics(u) => {
                self.chats.get_mut(&u.chat_id)?.view_as_topics = u.view_as_topics;
                Some(u.chat_id)
            }
            Update::SupergroupFullInfo(u) => {
                let id = u.supergroup_id;
                let is_new = if u.supergroup_full_info.can_get_statistics {
                    self.with_statistics.insert(id)
                } else {
                    self.with_statistics.remove(&id)
                };
                self.chat_of_supergroup(id).filter(|_| is_new)
            }
            Update::AvailableMessageEffects(u) => {
                self.effects = u;
                None
            }
            Update::SavedMessagesTopic(u) => {
                self.saved.set_chat(u.topic);
                Some(self.my_id)
            }
            Update::SavedMessagesTags(u) => {
                if u.saved_messages_topic_id != 0 {
                    return None;
                }
                self.saved.set_tags(u.tags.tags);
                Some(self.my_id)
            }
            Update::ChatPosition(u) => {
                let chat = self.chats.get_mut(&u.chat_id)?;
                set_position(chat, u.position);
                Some(u.chat_id)
            }
            Update::ChatReadInbox(u) => {
                self.chats.get_mut(&u.chat_id)?.unread_count = u.unread_count;
                Some(u.chat_id)
            }
            Update::ChatReadOutbox(u) => {
                self.chats.get_mut(&u.chat_id)?.last_read_outbox_message_id =
                    u.last_read_outbox_message_id;
                Some(u.chat_id)
            }
            Update::ChatPhoto(u) => {
                self.chats.get_mut(&u.chat_id)?.photo = u.photo;
                Some(u.chat_id)
            }
            Update::ChatNotificationSettings(u) => {
                self.chats.get_mut(&u.chat_id)?.notification_settings = u.notification_settings;
                Some(u.chat_id)
            }
            Update::ChatIsMarkedAsUnread(u) => {
                self.chats.get_mut(&u.chat_id)?.is_marked_as_unread = u.is_marked_as_unread;
                Some(u.chat_id)
            }
            Update::ChatDraftMessage(u) => {
                let chat = self.chats.get_mut(&u.chat_id)?;
                chat.draft_message = u.draft_message;
                chat.positions = u.positions;
                Some(u.chat_id)
            }
            Update::ChatAddedToList(u) => {
                let chat = self.chats.get_mut(&u.chat_id)?;
                if !chat.chat_lists.contains(&u.chat_list) {
                    chat.chat_lists.push(u.chat_list);
                }
                Some(u.chat_id)
            }
            Update::ChatRemovedFromList(u) => {
                self.chats
                    .get_mut(&u.chat_id)?
                    .chat_lists
                    .retain(|list| *list != u.chat_list);
                Some(u.chat_id)
            }
            Update::Supergroup(u) => {
                let id = u.supergroup.id;
                self.supergroups.insert(id, u.supergroup);
                self.supergroup_chats.get(&id).copied()
            }
            Update::BasicGroup(u) => {
                let id = u.basic_group.id;
                self.basic_groups.insert(id, u.basic_group);
                self.basic_group_chats.get(&id).copied()
            }
            Update::ChatOnlineMemberCount(u) => {
                self.online_members.insert(u.chat_id, u.online_member_count);
                Some(u.chat_id)
            }
            Update::ChatAction(u) => {
                let chat_id = u.chat_id;
                self.set_action(u);
                Some(chat_id)
            }
            Update::User(u) => {
                let id = u.user.id;
                self.users.insert(id, u.user);
                // The user's own badge shows without a chat.
                (self.chats.contains_key(&id) || id == self.my_id).then_some(id)
            }
            Update::DefaultBackground(u) => {
                self.default_backgrounds[usize::from(u.for_dark_theme)] = u.background;
                None
            }
            Update::EmojiChatThemes(u) => {
                self.chat_themes = u.chat_themes;
                None
            }
            Update::DefaultReactionType(u) => {
                self.quick_reaction = Some(u.reaction_type);
                None
            }
            Update::AccentColors(u) => {
                self.accent_colors = u.colors;
                self.own_accent_ids = u.available_accent_color_ids;
                None
            }
            Update::ChatBackground(u) => {
                self.chats.get_mut(&u.chat_id)?.background = u.background;
                Some(u.chat_id)
            }
            Update::ChatTheme(u) => {
                self.chats.get_mut(&u.chat_id)?.theme = u.theme;
                Some(u.chat_id)
            }
            Update::ChatEmojiStatus(u) => {
                self.chats.get_mut(&u.chat_id)?.emoji_status = u.emoji_status;
                Some(u.chat_id)
            }
            Update::Option(u) => {
                let tdlib_rs::enums::OptionValue::Integer(value) = u.value else {
                    return None;
                };
                match u.name.as_str() {
                    "my_id" => self.my_id = value.value,
                    "replies_bot_chat_id" => self.replies_chat_id = value.value,
                    _ => return None,
                }
                self.chats.contains_key(&value.value).then_some(value.value)
            }
            Update::ChatIsTranslatable(u) => {
                self.chats.get_mut(&u.chat_id)?.is_translatable = u.is_translatable;
                Some(u.chat_id)
            }
            Update::ChatBlockList(u) => {
                self.chats.get_mut(&u.chat_id)?.block_list = u.block_list;
                Some(u.chat_id)
            }
            Update::ChatReplyMarkup(u) => {
                self.chats.get_mut(&u.chat_id)?.reply_markup_message_id =
                    u.reply_markup_message.map_or(0, |message| message.id);
                Some(u.chat_id)
            }
            Update::ChatUnreadMentionCount(u) => {
                self.chats.get_mut(&u.chat_id)?.unread_mention_count = u.unread_mention_count;
                Some(u.chat_id)
            }
            Update::MessageMentionRead(u) => {
                self.chats.get_mut(&u.chat_id)?.unread_mention_count = u.unread_mention_count;
                Some(u.chat_id)
            }
            Update::MessageUnreadReactions(u) => {
                self.chats.get_mut(&u.chat_id)?.unread_reaction_count = u.unread_reaction_count;
                Some(u.chat_id)
            }
            Update::ChatUnreadReactionCount(u) => {
                self.chats.get_mut(&u.chat_id)?.unread_reaction_count = u.unread_reaction_count;
                Some(u.chat_id)
            }
            Update::UserStatus(u) => {
                self.users.get_mut(&u.user_id)?.status = u.status;
                self.chats.contains_key(&u.user_id).then_some(u.user_id)
            }
            Update::ChatFolders(u) => {
                self.chat_folders = u.chat_folders;
                self.are_folder_tags_shown = u.are_tags_enabled;
                self.main_chat_list_position = u.main_chat_list_position;
                None
            }
            Update::UnreadMessageCount(u) if u.chat_list == ChatList::Main => {
                self.unread_totals.messages = u.unread_count;
                self.unread_totals.unmuted_messages = u.unread_unmuted_count;
                None
            }
            Update::UnreadChatCount(u) => {
                if u.chat_list == ChatList::Main {
                    self.unread_totals.chats = u.unread_count;
                    self.unread_totals.unmuted_chats = u.unread_unmuted_count;
                }
                self.unread_counts.retain(|(list, _)| *list != u.chat_list);
                self.unread_counts.push((u.chat_list, u.unread_count));
                None
            }
            _ => None,
        }
    }

    /// Returns the chats that follow the changed default.
    pub fn set_default_notifications(
        &mut self,
        update: UpdateScopeNotificationSettings,
    ) -> Vec<i64> {
        let UpdateScopeNotificationSettings {
            scope,
            notification_settings,
        } = update;
        let followers = self
            .chats
            .values()
            .filter(|chat| chat.notification_settings.use_default_mute_for)
            .filter(|chat| notification_scope(chat) == scope)
            .map(|chat| chat.id)
            .collect();
        self.default_notifications
            .retain(|(known, _)| *known != scope);
        self.default_notifications
            .push((scope, notification_settings));
        followers
    }

    pub fn is_muted(&self, chat: &Chat) -> bool {
        let settings = &chat.notification_settings;
        if !settings.use_default_mute_for {
            return settings.mute_for > 0;
        }
        let shared = self.communities.settings_of(chat.id);
        if let Some(settings) = shared.filter(|settings| !settings.use_default_mute_for) {
            return settings.mute_for > 0;
        }

        self.default_notifications(chat)
            .is_some_and(|settings| settings.mute_for > 0)
    }

    fn default_notifications(&self, chat: &Chat) -> Option<&ScopeNotificationSettings> {
        let scope = notification_scope(chat);
        let mut known = self.default_notifications.iter();
        let settings = known.find(|(known, _)| *known == scope);
        settings.map(|(_, settings)| settings)
    }

    /// The id of the sound that a message in the chat makes; 0 is none.
    pub fn notification_sound(&self, chat: &Chat) -> i64 {
        let own = &chat.notification_settings;
        if !own.use_default_sound {
            return own.sound_id;
        }
        let shared = self.default_notifications(chat);
        shared.map_or(DEFAULT_SOUND, |settings| settings.sound_id)
    }

    /// Whether a notification of the chat may tell what a message says.
    pub fn shows_preview(&self, chat: &Chat) -> bool {
        let own = &chat.notification_settings;
        if !own.use_default_show_preview {
            return own.show_preview;
        }
        let shared = self.default_notifications(chat);
        shared.is_none_or(|settings| settings.show_preview)
    }

    pub fn unread_count(&self, list: &ChatList) -> i32 {
        self.unread_counts
            .iter()
            .find(|(counted, _)| counted == list)
            .map_or(0, |(_, count)| *count)
    }

    fn set_action(&mut self, update: UpdateChatAction) {
        let actions = self.actions.entry(update.chat_id).or_default();
        actions.retain(|(sender, _)| *sender != update.sender_id);

        if !matches!(update.action, ChatAction::Cancel) {
            actions.push((update.sender_id, update.action));
        }
    }

    /// "typing…", "Anna is typing…" or "3 people are typing…", while anyone is.
    pub fn chat_activity(&self, chat: &Chat) -> Option<String> {
        let actions = self.actions.get(&chat.id)?;
        let (sender, action) = actions.first()?;
        let verb = action_verb(action);

        if actions.len() > 1 {
            return Some(
                gettext("{count} people are {verb}…")
                    .replace("{count}", &actions.len().to_string())
                    .replace("{verb}", &verb),
            );
        }
        if !is_group(chat) {
            return Some(format!("{verb}…"));
        }
        Some(
            gettext("{name} is {verb}…")
                .replace("{name}", &self.sender_name(sender))
                .replace("{verb}", &verb),
        )
    }

    pub fn message_author(&self, message: &Message) -> String {
        if message.is_outgoing {
            return gettext("You");
        }
        self.sender_name(&message.sender_id)
    }

    /// The sender's name, also for the user's own messages.
    pub fn full_author(&self, message: &Message) -> String {
        let name = self.sender_name(&message.sender_id);
        if name.is_empty() {
            self.message_author(message)
        } else {
            name
        }
    }

    pub fn sender_name(&self, sender: &MessageSender) -> String {
        match sender {
            MessageSender::User(s) => self
                .users
                .get(&s.user_id)
                .map(user_name)
                .unwrap_or_default(),
            MessageSender::Chat(s) => self
                .chats
                .get(&s.chat_id)
                .map(|c| c.title.clone())
                .unwrap_or_default(),
        }
    }

    /// First name or chat title, for "Anna: text" previews.
    fn sender_short_name(&self, sender: &MessageSender) -> String {
        match sender {
            MessageSender::User(s) => self
                .users
                .get(&s.user_id)
                .map(|u| u.first_name.clone())
                .unwrap_or_default(),
            MessageSender::Chat(_) => self.sender_name(sender),
        }
    }

    /// "You" or the sender's first name before a group's last message preview.
    pub fn preview_author(&self, chat: &Chat, message: &Message) -> Option<String> {
        if !is_group(chat) {
            return None;
        }
        if message.is_outgoing {
            return Some(gettext("You"));
        }
        let name = self.sender_short_name(&message.sender_id);
        (!name.is_empty()).then_some(name)
    }

    pub fn sender_photo(&self, sender: &MessageSender) -> Option<&File> {
        match sender {
            MessageSender::User(s) => self
                .users
                .get(&s.user_id)?
                .profile_photo
                .as_ref()
                .map(|p| &p.small),
            MessageSender::Chat(s) => chat_photo(self.chats.get(&s.chat_id)?),
        }
    }

    /// The index of Telegram's color for the name.
    pub fn sender_accent(&self, sender: &MessageSender) -> i32 {
        match sender {
            MessageSender::User(s) => self.users.get(&s.user_id).map_or(0, |u| u.accent_color_id),
            MessageSender::Chat(s) => self.chats.get(&s.chat_id).map_or(0, |c| c.accent_color_id),
        }
    }

    /// The user's own place in a group or channel.
    pub fn member_status(&self, chat: &Chat) -> Option<&ChatMemberStatus> {
        match &chat.r#type {
            ChatType::BasicGroup(t) => self.basic_groups.get(&t.basic_group_id).map(|g| &g.status),
            ChatType::Supergroup(t) => self.supergroups.get(&t.supergroup_id).map(|g| &g.status),
            _ => None,
        }
    }

    pub fn can_pin(&self, chat: &Chat) -> bool {
        match &chat.r#type {
            ChatType::Private(_) | ChatType::Secret(_) => true,
            _ => self
                .member_status(chat)
                .is_some_and(|status| status_can_pin(status, &chat.permissions, is_channel(chat))),
        }
    }

    /// Most discussion groups take comments from people who never joined them.
    pub fn must_join(&self, chat_id: i64) -> bool {
        let chat = self.chats.get(&chat_id);
        let Some(ChatType::Supergroup(t)) = chat.map(|chat| &chat.r#type) else {
            return false;
        };
        self.supergroups
            .get(&t.supergroup_id)
            .is_some_and(|group| group.join_to_send_messages)
    }

    /// `Some(is_channel)` when the chat is a public channel or supergroup the user hasn't joined.
    pub fn can_join(&self, chat: &Chat) -> Option<bool> {
        let ChatType::Supergroup(t) = &chat.r#type else {
            return None;
        };
        self.supergroups
            .get(&t.supergroup_id)
            .is_some_and(|group| {
                // A channel's direct messages are open to people who never joined them.
                !group.is_direct_messages_group && status_can_join(&group.status)
            })
            .then_some(t.is_channel)
    }

    pub fn usernames(&self, chat: &Chat) -> Option<&Usernames> {
        match &chat.r#type {
            ChatType::Private(t) => self.users.get(&t.user_id)?.usernames.as_ref(),
            ChatType::Supergroup(t) => self.supergroups.get(&t.supergroup_id)?.usernames.as_ref(),
            _ => None,
        }
    }

    /// A channel that anyone can find.
    pub fn is_public_channel(&self, chat_id: i64) -> bool {
        self.chats.get(&chat_id).is_some_and(|chat| {
            let usernames = self.usernames(chat);
            is_channel(chat) && usernames.is_some_and(|names| !names.active_usernames.is_empty())
        })
    }

    pub fn username_of(&self, user_id: i64) -> Option<&str> {
        let usernames = self.users.get(&user_id)?.usernames.as_ref()?;
        usernames.active_usernames.first().map(String::as_str)
    }

    pub fn is_member(&self, chat: &Chat) -> bool {
        match self.member_status(chat) {
            Some(ChatMemberStatus::Creator(creator)) => creator.is_member,
            Some(ChatMemberStatus::Restricted(restricted)) => restricted.is_member,
            Some(ChatMemberStatus::Left | ChatMemberStatus::Banned(_)) | None => false,
            Some(ChatMemberStatus::Administrator(_) | ChatMemberStatus::Member(_)) => true,
        }
    }

    /// Whether the user may change the chat's photo, name and description.
    pub fn can_edit_info(&self, chat: &Chat) -> bool {
        self.is_saved_messages(chat)
            || self.member_status(chat).is_some_and(|status| {
                status_can_edit_info(status, &chat.permissions, is_channel(chat))
            })
    }

    pub fn chat_of_supergroup(&self, supergroup_id: i64) -> Option<i64> {
        self.supergroup_chats.get(&supergroup_id).copied()
    }

    pub fn has_statistics(&self, chat: &Chat) -> bool {
        matches!(&chat.r#type, ChatType::Supergroup(t)
            if self.with_statistics.contains(&t.supergroup_id))
    }

    pub fn supergroup(&self, chat: &Chat) -> Option<&Supergroup> {
        match &chat.r#type {
            ChatType::Supergroup(t) => self.supergroups.get(&t.supergroup_id),
            _ => None,
        }
    }

    /// Whether the group's messages are divided into topics.
    pub fn is_forum(&self, chat: &Chat) -> bool {
        self.supergroup(chat).is_some_and(|group| group.is_forum)
    }

    /// Whether a click on the group leads to its topics instead of its messages.
    pub fn shows_topics(&self, chat_id: i64) -> bool {
        self.chats
            .get(&chat_id)
            .is_some_and(|chat| chat.view_as_topics && self.has_topics(chat))
    }

    /// Topics, or the chats that Saved Messages come from.
    pub fn has_topics(&self, chat: &Chat) -> bool {
        self.is_forum(chat) || self.is_saved_messages(chat)
    }

    pub fn can_manage_topics(&self, chat: &Chat) -> bool {
        self.member_status(chat)
            .is_some_and(status_can_manage_topics)
    }

    pub fn can_create_topics(&self, chat: &Chat) -> bool {
        self.member_status(chat)
            .is_some_and(|status| status_can_create_topics(status, &chat.permissions))
    }

    pub fn can_delete_topics(&self, chat: &Chat) -> bool {
        self.member_status(chat).is_some_and(status_can_delete)
    }

    /// Only the owner may, and a basic group has none.
    pub fn can_edit_username(&self, chat: &Chat) -> bool {
        self.is_saved_messages(chat)
            || matches!(chat.r#type, ChatType::Supergroup(_))
                && matches!(self.member_status(chat), Some(ChatMemberStatus::Creator(_)))
    }

    /// "@username, 1,200 subscribers" line of a search result.
    pub fn result_subtitle(&self, chat: &Chat) -> String {
        let username = self
            .usernames(chat)
            .and_then(|usernames| usernames.active_usernames.first());
        let details = match &chat.r#type {
            ChatType::Private(_) | ChatType::Secret(_) => String::new(),
            _ => self.chat_subtitle(chat),
        };

        match username {
            Some(name) if details.is_empty() => format!("@{name}"),
            Some(name) => format!("@{name}, {details}"),
            None if details.is_empty() => self.chat_subtitle(chat),
            None => details,
        }
    }

    /// Whether the user may write to the chat (post, in a channel).
    pub fn can_send(&self, chat: &Chat) -> bool {
        match &chat.r#type {
            ChatType::Private(_) | ChatType::Secret(_) => true,
            ChatType::Supergroup(t)
                if self
                    .supergroups
                    .get(&t.supergroup_id)
                    .is_some_and(|group| group.is_direct_messages_group) =>
            {
                !matches!(self.member_status(chat), Some(ChatMemberStatus::Banned(_)))
            }
            _ => self
                .member_status(chat)
                .is_some_and(|status| status_can_send(status, &chat.permissions, is_channel(chat))),
        }
    }

    /// Whether the chat takes voice messages, or round video messages, from its members.
    pub fn can_record(&self, chat: &Chat, is_video: bool) -> bool {
        self.member_status(chat)
            .is_none_or(|status| status_can_record(status, &chat.permissions, is_video))
    }

    /// A channel the user only reads.
    pub fn is_read_only(&self, chat: &Chat) -> bool {
        is_channel(chat) && !self.can_send(chat)
    }

    /// Whether readers of the channel can write to its admins.
    pub fn has_direct_messages(&self, chat: &Chat) -> bool {
        let ChatType::Supergroup(t) = &chat.r#type else {
            return false;
        };
        self.supergroups
            .get(&t.supergroup_id)
            .is_some_and(|group| group.has_direct_messages_group)
    }

    /// `None` for who hides the account.
    pub fn origin_sender(origin: &MessageOrigin) -> Option<MessageSender> {
        let chat = |chat_id| MessageSender::Chat(MessageSenderChat { chat_id });
        Some(match origin {
            MessageOrigin::User(o) => MessageSender::User(MessageSenderUser {
                user_id: o.sender_user_id,
            }),
            MessageOrigin::HiddenUser(_) => return None,
            MessageOrigin::Chat(o) => chat(o.sender_chat_id),
            MessageOrigin::Channel(o) => chat(o.chat_id),
        })
    }

    pub fn origin_name(&self, origin: &MessageOrigin) -> String {
        let name = match origin {
            MessageOrigin::User(o) => self.users.get(&o.sender_user_id).map(user_name),
            MessageOrigin::HiddenUser(o) => Some(o.sender_name.clone()),
            MessageOrigin::Chat(o) => self.chats.get(&o.sender_chat_id).map(|c| c.title.clone()),
            MessageOrigin::Channel(o) => self.chats.get(&o.chat_id).map(|c| c.title.clone()),
        };

        name.filter(|name| !name.is_empty())
            .unwrap_or_else(|| gettext("Unknown"))
    }

    pub fn is_online(&self, chat: &Chat) -> bool {
        if self.is_saved_messages(chat) {
            return false;
        }
        let ChatType::Private(t) = &chat.r#type else {
            return false;
        };
        self.users
            .get(&t.user_id)
            .is_some_and(|u| matches!(u.status, UserStatus::Online(_)))
    }

    pub fn my_user(&self) -> Option<&User> {
        self.users.get(&self.my_id)
    }

    /// The username of the chat and the phone of its user, for the profile page.
    pub fn profile_details(&self, chat: &Chat) -> Vec<(&'static str, String)> {
        let username = self
            .usernames(chat)
            .and_then(|usernames| usernames.active_usernames.first())
            .map(|name| ("Username", format!("@{name}")));
        let user = match &chat.r#type {
            ChatType::Private(t) => self.users.get(&t.user_id),
            _ => None,
        };
        let phone = user
            .filter(|user| !user.phone_number.is_empty())
            .map(|user| ("Phone", format!("+{}", user.phone_number)));

        username.into_iter().chain(phone).collect()
    }

    pub fn chat_subtitle(&self, chat: &Chat) -> String {
        if self.is_saved_messages(chat) {
            return String::new();
        }
        match &chat.r#type {
            ChatType::Private(t) => self
                .users
                .get(&t.user_id)
                .map(user_status)
                .unwrap_or_default(),
            ChatType::Secret(t) => self
                .users
                .get(&t.user_id)
                .map(user_status)
                .unwrap_or_default(),
            ChatType::Supergroup(t) if t.is_channel => {
                self.supergroups.get(&t.supergroup_id).map_or_else(
                    || gettext("Channel"),
                    |g| format::subscribers(g.member_count),
                )
            }
            ChatType::Supergroup(t) => self.group_subtitle(
                chat.id,
                self.supergroups
                    .get(&t.supergroup_id)
                    .map(|g| g.member_count),
            ),
            ChatType::BasicGroup(t) => self.group_subtitle(
                chat.id,
                self.basic_groups
                    .get(&t.basic_group_id)
                    .map(|g| g.member_count),
            ),
        }
    }

    /// "120 members, 5 online", or "Group" before the count is known.
    fn group_subtitle(&self, chat_id: i64, members: Option<i32>) -> String {
        let Some(members) = members else {
            return gettext("Group");
        };
        let members = format::members(members);

        match self.online_members.get(&chat_id) {
            Some(&online) if online > 1 => gettext("{members}, {online} online")
                .replace("{members}", &members)
                .replace("{online}", &online.to_string()),
            _ => members,
        }
    }
}

pub fn chat_photo(chat: &Chat) -> Option<&File> {
    chat.photo.as_ref().map(|p| &p.small)
}

fn set_position(chat: &mut Chat, position: ChatPosition) {
    chat.positions.retain(|p| p.list != position.list);

    if position.order != 0 {
        chat.positions.push(position);
    }
}

/// TDLib's sort order of the chat in `list`; 0 when it isn't in that list.
pub fn list_order(chat: &Chat, list: &ChatList) -> i64 {
    chat.positions
        .iter()
        .find(|p| p.list == *list)
        .map_or(0, |p| p.order)
}

/// From the top down.
pub fn pinned_chats(store: &Store, list: &ChatList) -> Vec<i64> {
    let chats = store.chats.values();
    let mut chats: Vec<_> = chats.filter(|chat| is_pinned(chat, list)).collect();
    chats.sort_by_key(|chat| Reverse(list_order(chat, list)));
    chats.iter().map(|chat| chat.id).collect()
}

pub fn main_list_order(chat: &Chat) -> i64 {
    list_order(chat, &ChatList::Main)
}

pub fn is_pinned(chat: &Chat, list: &ChatList) -> bool {
    chat.positions
        .iter()
        .any(|p| p.list == *list && p.is_pinned)
}

/// The draft's text and date, when the chat has a non-empty text draft.
pub fn draft_text(chat: &Chat) -> Option<(&FormattedText, i32)> {
    let DraftMessage {
        content: DraftMessageContent::Text(content),
        date,
        ..
    } = chat.draft_message.as_ref()?
    else {
        return None;
    };

    (!content.text.text.trim().is_empty()).then_some((&content.text, *date))
}

pub fn notification_scope(chat: &Chat) -> NotificationSettingsScope {
    match &chat.r#type {
        ChatType::Private(_) | ChatType::Secret(_) => NotificationSettingsScope::PrivateChats,
        ChatType::Supergroup(t) if t.is_channel => NotificationSettingsScope::ChannelChats,
        ChatType::BasicGroup(_) | ChatType::Supergroup(_) => NotificationSettingsScope::GroupChats,
    }
}

pub fn is_private(chat: &Chat) -> bool {
    matches!(chat.r#type, ChatType::Private(_))
}

pub fn is_group(chat: &Chat) -> bool {
    match &chat.r#type {
        ChatType::BasicGroup(_) => true,
        ChatType::Supergroup(t) => !t.is_channel,
        _ => false,
    }
}

pub fn user_name(user: &User) -> String {
    format!("{} {}", user.first_name, user.last_name)
        .trim()
        .to_owned()
}

pub fn user_status(user: &User) -> String {
    match &user.status {
        UserStatus::Online(_) => gettext("online"),
        UserStatus::Offline(s) => {
            gettext("last seen {when}").replace("{when}", &format_last_seen(s.was_online))
        }
        UserStatus::Recently(_) => gettext("last seen recently"),
        UserStatus::LastWeek(_) => gettext("last seen within a week"),
        UserStatus::LastMonth(_) => gettext("last seen within a month"),
        UserStatus::Empty => gettext("last seen a long time ago"),
    }
}

fn action_verb(action: &ChatAction) -> String {
    match action {
        ChatAction::RecordingVoiceNote
        | ChatAction::RecordingVideoNote
        | ChatAction::RecordingVideo => gettext("recording"),
        ChatAction::UploadingPhoto(_)
        | ChatAction::UploadingVideo(_)
        | ChatAction::UploadingDocument(_)
        | ChatAction::UploadingVoiceNote(_)
        | ChatAction::UploadingVideoNote(_) => gettext("sending a file"),
        ChatAction::ChoosingSticker => gettext("choosing a sticker"),
        _ => gettext("typing"),
    }
}
impl Store {
    /// The person shares when exactly they are online.
    pub fn knows_online(&self, chat: &Chat) -> bool {
        let ChatType::Private(t) = &chat.r#type else {
            return false;
        };
        !self.is_saved_messages(chat)
            && self
                .users
                .get(&t.user_id)
                .is_some_and(|u| matches!(u.status, UserStatus::Online(_) | UserStatus::Offline(_)))
    }

    /// 0 where Telegram doesn't tell.
    pub fn member_count(&self, chat_id: i64) -> i32 {
        let Some(ChatType::Supergroup(group)) = self.chats.get(&chat_id).map(|chat| &chat.r#type)
        else {
            return 0;
        };
        let group = self.supergroups.get(&group.supergroup_id);
        group.map_or(0, |group| group.member_count)
    }

    pub fn is_premium(&self) -> bool {
        self.users.get(&self.my_id).is_some_and(|me| me.is_premium)
    }

    pub fn is_saved_messages(&self, chat: &Chat) -> bool {
        chat.id == self.my_id && self.my_id != 0
    }

    pub fn special(&self, chat: &Chat) -> Option<Special> {
        if self.is_saved_messages(chat) {
            return Some(Special::SavedMessages);
        }
        if chat.id == self.replies_chat_id && self.replies_chat_id != 0 {
            return Some(Special::Replies);
        }
        let ChatType::Private(t) = &chat.r#type else {
            return None;
        };
        let user = self.users.get(&t.user_id)?;
        matches!(user.r#type, tdlib_rs::enums::UserType::Deleted).then_some(Special::DeletedAccount)
    }

    /// The title to show: the special name, or the chat's own.
    pub fn display_title(&self, chat: &Chat) -> String {
        self.special(chat)
            .map_or_else(|| chat.title.clone(), |s| s.name().to_owned())
    }

    /// The user's own badge; only Premium users have one.
    pub fn my_id(&self) -> i64 {
        self.my_id
    }

    pub fn my_identity(&self) -> Option<Identity> {
        let me = self.users.get(&self.my_id).filter(|me| me.is_premium)?;
        identity_of_user(me)
    }

    /// Premium is left out of the chat list for the user's own chat.
    pub fn identity(&self, chat: &Chat, in_list: bool) -> Option<Identity> {
        match &chat.r#type {
            ChatType::Private(t) => {
                let user = self.users.get(&t.user_id)?;
                if in_list && user.id == self.my_id {
                    return identity_of(user.verification_status.as_ref(), None, false);
                }
                identity_of_user(user)
            }
            ChatType::Supergroup(t) => {
                let group = self.supergroups.get(&t.supergroup_id)?;
                identity_of(
                    group.verification_status.as_ref(),
                    chat.emoji_status.as_ref(),
                    false,
                )
            }
            _ => None,
        }
    }
}

pub fn identity_of_user(user: &User) -> Option<Identity> {
    identity_of(
        user.verification_status.as_ref(),
        user.emoji_status.as_ref(),
        user.is_premium,
    )
}
