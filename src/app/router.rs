use gettextrs::gettext;
use relm4::{ComponentController, ComponentSender, adw};
use tdlib_rs::enums::{ConnectionState, Update};
use tdlib_rs::types::User;

use super::App;
use crate::components::name_colors;
use crate::features::chat::ChatPageMsg;
use crate::features::communities as communities_ui;
use crate::features::language;
use crate::features::media::{self, viewer::pip};
use crate::features::picker::favorites;
use crate::features::player;
use crate::features::settings::SettingsMsg;
use crate::features::sidebar::SidebarMsg;
use crate::features::transcript;
use crate::libs::frame_log;
use crate::modules::albums;
use crate::modules::{communities, preferences};

impl App {
    pub(super) fn route(
        &mut self,
        update: Update,
        window: &adw::ApplicationWindow,
        sender: &ComponentSender<Self>,
    ) {
        let _step = frame_log::step("update");
        self.track_scheduled(&update, self.is_active(window), sender);
        transcript::follow(&update);
        if topics_of(&update).is_some_and(|id| self.store.borrow().shows_topics(id)) {
            self.sidebar
                .emit(SidebarMsg::TopicUpdate(Box::new(update.clone())));
        }
        match update {
            Update::AuthorizationState(u) => {
                self.set_authorization_state(u.authorization_state, sender)
            }
            Update::ConnectionState(u) => self
                .sidebar
                .emit(SidebarMsg::Connection(connection_text(&u.state))),
            Update::NewMessage(ref u) => {
                let is_wanted = !self.is_active(window) || preferences::load().notifies_in_focus;
                if is_wanted && u.message.scheduling_state.is_none() {
                    self.notify(&u.message);
                }
                self.tell_update(update);
            }
            Update::File(u) => media::downloads::file_updated(u.file),
            Update::LanguagePackStrings(_) => language::refresh(),
            Update::UnreadMessageCount(_) => {
                self.store.borrow_mut().apply(update);
                self.sidebar.emit(SidebarMsg::UnreadChanged);
            }
            Update::ChatFolders(_) | Update::UnreadChatCount(_) => {
                self.store.borrow_mut().apply(update);
                self.sidebar.emit(SidebarMsg::FoldersChanged);
                self.settings.emit(SettingsMsg::FoldersChanged);
            }
            Update::ScopeNotificationSettings(u) => {
                let chat_ids = self.store.borrow_mut().set_default_notifications(u);
                for chat_id in chat_ids {
                    self.sidebar.emit(SidebarMsg::Changed(chat_id));
                    self.tell_chats(|| ChatPageMsg::ChatChanged(chat_id));
                }
            }
            Update::DeleteMessages(ref u) => {
                if u.is_permanent {
                    player::forget(u.chat_id, &u.message_ids);
                    pip::forget(u.chat_id, &u.message_ids);
                }
                self.refresh_album(&update);
                self.tell_update(update);
            }
            Update::MessageSendSucceeded(_)
            | Update::MessageSendFailed(_)
            | Update::MessageIsPinned(_)
            | Update::MessageInteractionInfo(_)
            | Update::MessageContent(_)
            | Update::MessageEdited(_)
            | Update::ForumTopicInfo(_) => {
                self.refresh_album(&update);
                self.tell_update(update);
            }
            Update::MessageUnreadReactions(_)
            | Update::MessageMentionRead(_)
            | Update::SupergroupFullInfo(_) => {
                self.tell_update(update.clone());
                self.apply_to_chat(update);
            }
            Update::FavoriteStickers(u) => favorites::set(u.sticker_ids),
            Update::InstalledStickerSets(_) | Update::DefaultReactionType(_) => {
                self.store.borrow_mut().apply(update);
                self.settings.emit(SettingsMsg::StickersChanged);
            }
            Update::AccentColors(ref u) => {
                name_colors::load(&u.colors);
                self.store.borrow_mut().apply(update);
            }
            Update::User(ref u) if self.has_new_color(&u.user) => {
                self.apply_to_chat(update);
                self.tell_chats(|| ChatPageMsg::MessageStyleChanged);
            }
            Update::DefaultBackground(_) | Update::EmojiChatThemes(_) => {
                self.store.borrow_mut().apply(update);
                self.tell_chats(|| ChatPageMsg::LookChanged);
            }
            _ => self.apply_to_chat(update),
        }
    }

    /// The user picked another color for the own name.
    fn has_new_color(&self, user: &User) -> bool {
        let store = self.store.borrow();
        let me = store.my_user().filter(|me| me.id == user.id);
        me.is_some_and(|me| me.accent_color_id != user.accent_color_id)
    }

    fn apply_to_chat(&self, update: Update) {
        let Some(chat_id) = self.store.borrow_mut().apply(update) else {
            return;
        };
        self.sidebar.emit(SidebarMsg::Changed(chat_id));
        if let Some(id) = communities::from_row_id(chat_id) {
            self.load_community(id);
        } else {
            self.tell_chats(|| ChatPageMsg::ChatChanged(chat_id));
            self.complete_album(chat_id);
        }
    }

    /// For a chat of a list that ends with an album.
    fn complete_album(&self, chat_id: i64) {
        let store = self.store.borrow();
        let Some(chat) = store.chats.get(&chat_id) else {
            return;
        };
        let order = chat.positions.iter().map(|position| position.order).max();
        if let (Some(last), Some(order)) = (&chat.last_message, order) {
            let sidebar = self.sidebar.sender().clone();
            albums::ask(&self.store, last, order, move || {
                sidebar.emit(SidebarMsg::Changed(chat_id));
            });
        }
    }

    fn refresh_album(&self, update: &Update) {
        let changed = self.store.borrow_mut().albums.apply(update);
        if let Some(chat_id) = changed {
            self.sidebar.emit(SidebarMsg::Changed(chat_id));
        }
    }

    fn load_community(&self, id: i64) {
        if !self.store.borrow().communities.is_missing(id) {
            return;
        }
        let (store, sidebar) = (self.store.clone(), self.sidebar.sender().clone());
        relm4::spawn_local(async move {
            if communities_ui::load(&store, id).await.is_ok() {
                sidebar.emit(SidebarMsg::Changed(communities::row_id(id)));
            }
        });
    }
}

/// The group that the update may change the list of topics of.
fn topics_of(update: &Update) -> Option<i64> {
    match update {
        Update::NewMessage(u) => Some(u.message.chat_id),
        Update::MessageSendSucceeded(u) => Some(u.message.chat_id),
        Update::MessageContent(u) => Some(u.chat_id),
        Update::DeleteMessages(u) => Some(u.chat_id),
        Update::ForumTopicInfo(u) => Some(u.info.chat_id),
        Update::ForumTopic(u) => Some(u.chat_id),
        _ => None,
    }
}

fn connection_text(state: &ConnectionState) -> Option<String> {
    match state {
        ConnectionState::WaitingForNetwork => Some(gettext("Waiting for network…")),
        ConnectionState::ConnectingToProxy => Some(gettext("Connecting to proxy…")),
        ConnectionState::Connecting => Some(gettext("Connecting…")),
        ConnectionState::Updating => Some(gettext("Updating…")),
        ConnectionState::Ready => None,
    }
}
