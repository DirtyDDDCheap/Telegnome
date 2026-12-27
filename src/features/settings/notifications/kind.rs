//! The notifications of one kind of chats, and the chats that differ from it.

use std::cell::RefCell;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::{Sender, adw, gtk};
use tdlib_rs::enums::{self, Chats, NotificationSettingsScope};
use tdlib_rs::functions;
use tdlib_rs::types::ScopeNotificationSettings;

use super::{RowGroup, SettingsMsg, exception, sounds, toast_error};
use crate::components::chat_tile::bind_avatar;
use crate::components::widgets::confirm;
use crate::features::forward::pick_chat;
use crate::libs::tdlib::{MUTE_FOREVER_S, TdError, call, client_id};
use crate::modules::chats;
use crate::modules::store::{self, SharedStore, notification_scope};

pub async fn settings_of(
    scope: NotificationSettingsScope,
) -> Result<ScopeNotificationSettings, TdError> {
    let enums::ScopeNotificationSettings::ScopeNotificationSettings(settings) = call(
        functions::get_scope_notification_settings(scope, client_id()),
    )
    .await?;
    Ok(settings)
}

pub async fn exceptions_of(scope: NotificationSettingsScope) -> Result<Vec<i64>, TdError> {
    let request =
        functions::get_chat_notification_settings_exceptions(Some(scope), true, client_id());
    let Chats::Chats(found) = call(request).await?;
    Ok(found.chat_ids)
}

struct Kind {
    scope: NotificationSettingsScope,
    settings: RefCell<ScopeNotificationSettings>,
    sound: adw::ActionRow,
    exceptions: RowGroup,
    delete_all: adw::ButtonRow,
    store: SharedStore,
    toast: Sender<SettingsMsg>,
}

pub fn page(
    scope: NotificationSettingsScope,
    settings: ScopeNotificationSettings,
    store: &SharedStore,
    toast: &Sender<SettingsMsg>,
) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();
    let group = adw::PreferencesGroup::new();
    let shows = adw::SwitchRow::builder()
        .title(gettext("Show Notifications"))
        .active(settings.mute_for == 0)
        .build();
    let preview = adw::SwitchRow::builder()
        .title(gettext("Message Preview"))
        .active(settings.show_preview)
        .build();
    let kind = Rc::new(Kind {
        scope,
        settings: RefCell::new(settings),
        sound: adw::ActionRow::builder()
            .title(gettext("Sound"))
            .activatable(true)
            .build(),
        exceptions: RowGroup::new(&gettext("Exceptions")),
        delete_all: adw::ButtonRow::builder()
            .title(gettext("Delete All Exceptions"))
            .css_classes(["button", "destructive-action"])
            .build(),
        store: store.clone(),
        toast: toast.clone(),
    });
    kind.sound
        .add_suffix(&gtk::Image::from_icon_name("ggram-forward-arrow-symbolic"));
    group.add(&shows);
    group.add(&preview);
    group.add(&kind.sound);
    page.add(&group);

    let add = adw::ButtonRow::builder()
        .title(gettext("Add an Exception"))
        .start_icon_name("list-add-symbolic")
        .build();
    kind.exceptions.widget().add(&add);
    page.add(kind.exceptions.widget());
    let end = adw::PreferencesGroup::new();
    end.add(&kind.delete_all);
    page.add(&end);

    let this = kind.clone();
    shows.connect_active_notify(move |row| {
        let is_on = row.is_active();
        this.change(|settings| settings.mute_for = if is_on { 0 } else { MUTE_FOREVER_S });
    });
    let this = kind.clone();
    preview.connect_active_notify(move |row| {
        let is_on = row.is_active();
        this.change(|settings| settings.show_preview = is_on);
    });
    let this = Rc::downgrade(&kind);
    kind.sound.connect_activated(move |row| {
        let Some(kind) = this.upgrade() else { return };
        let current = kind.settings.borrow().sound_id;
        sounds::present(row, current, move |id| {
            kind.change(|settings| settings.sound_id = id);
            kind.show_sound();
        });
    });
    let this = kind.clone();
    add.connect_activated(move |row| this.add_exception(row));
    let this = Rc::downgrade(&kind);
    kind.delete_all.connect_activated(move |row| {
        let this = this.clone();
        confirm(
            row,
            &gettext("Delete All Exceptions?"),
            &gettext("These chats will notify like all others of their kind."),
            &gettext("_Delete"),
            move || {
                if let Some(kind) = this.upgrade() {
                    kind.delete_exceptions();
                }
            },
        );
    });
    kind.show_sound();
    kind.load_exceptions();
    page
}

impl Kind {
    fn change(self: &Rc<Self>, change: impl FnOnce(&mut ScopeNotificationSettings)) {
        change(&mut self.settings.borrow_mut());
        let (kind, settings) = (self.clone(), self.settings.borrow().clone());
        relm4::spawn_local(async move {
            let scope = kind.scope.clone();
            let request = functions::set_scope_notification_settings(scope, settings, client_id());
            if let Err(error) = call(request).await {
                toast_error(&kind.toast, &error);
            }
        });
    }

    fn show_sound(self: &Rc<Self>) {
        let kind = self.clone();
        relm4::spawn_local(async move {
            let saved = sounds::saved().await.unwrap_or_default();
            let id = kind.settings.borrow().sound_id;
            kind.sound.set_subtitle(&sounds::name_of(id, &saved));
        });
    }

    fn add_exception(self: &Rc<Self>, row: &adw::ButtonRow) {
        let (kind, parent) = (self.clone(), row.downgrade());
        let scope = self.scope.clone();
        pick_chat(
            row,
            &self.store.borrow(),
            &gettext("Add an Exception"),
            move |chat| notification_scope(chat) == scope,
            move |chat_id| {
                if let Some(parent) = parent.upgrade() {
                    kind.edit(&parent, chat_id);
                }
            },
        );
    }

    fn edit(self: &Rc<Self>, parent: &impl IsA<gtk::Widget>, chat_id: i64) {
        let kind = self.clone();
        exception::present(parent, &self.store, chat_id, move || kind.load_exceptions());
    }

    fn load_exceptions(self: &Rc<Self>) {
        let kind = self.clone();
        relm4::spawn_local(async move {
            match exceptions_of(kind.scope.clone()).await {
                Ok(ids) => kind.show_exceptions(&ids),
                Err(error) => toast_error(&kind.toast, &error),
            }
        });
    }

    fn show_exceptions(self: &Rc<Self>, ids: &[i64]) {
        let store = self.store.borrow();
        let rows: Vec<gtk::Widget> = ids
            .iter()
            .filter_map(|id| store.chats.get(id))
            .map(|chat| {
                let title = store.display_title(chat);
                let avatar = adw::Avatar::new(32, None, true);
                let photo = store::chat_photo(chat);
                bind_avatar(&avatar, &Rc::default(), &title, photo, store.special(chat));
                let row = adw::ActionRow::builder()
                    .title(&title)
                    .use_markup(false)
                    .subtitle(exception::summary(chat, &store))
                    .activatable(true)
                    .build();
                row.add_prefix(&avatar);
                let (kind, chat_id) = (Rc::downgrade(self), chat.id);
                row.connect_activated(move |row| {
                    if let Some(kind) = kind.upgrade() {
                        kind.edit(row, chat_id);
                    }
                });
                row.upcast()
            })
            .collect();
        self.delete_all.set_visible(!rows.is_empty());
        self.exceptions.replace(rows);
    }

    fn delete_exceptions(self: &Rc<Self>) {
        let kind = self.clone();
        relm4::spawn_local(async move {
            let ids = exceptions_of(kind.scope.clone()).await.unwrap_or_default();
            for chat_id in ids {
                if let Err(error) = chats::use_default_notifications(chat_id).await {
                    toast_error(&kind.toast, &error);
                    break;
                }
            }
            kind.load_exceptions();
        });
    }
}
