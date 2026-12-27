//! The Notifications and Sounds page.

mod exception;
mod kind;
mod sounds;

use std::cell::Cell;
use std::rc::Rc;

use gettextrs::{gettext, ngettext};
use relm4::adw::prelude::*;
use relm4::{Sender, adw, gtk};
use tdlib_rs::enums::{NotificationSettingsScope, OptionValue};
use tdlib_rs::functions;
use tdlib_rs::types::{OptionValueBoolean, ScopeNotificationSettings};

use super::{RowGroup, SettingsMsg, section_page, toast_error};
use crate::components::widgets::confirm;
use crate::libs::tdlib::{call, client_id};
use crate::modules::preferences::{self, Preferences};
use crate::modules::store::SharedStore;

pub use exception::present as present_for_chat;

/// Telegram's option says the opposite of the switch.
const HIDES_NEW_CONTACTS: &str = "disable_contact_registered_notifications";

fn scopes() -> [(NotificationSettingsScope, String, &'static str); 3] {
    [
        (
            NotificationSettingsScope::PrivateChats,
            gettext("Private Chats"),
            "ggram-person-symbolic",
        ),
        (
            NotificationSettingsScope::GroupChats,
            gettext("Groups"),
            "ggram-users-symbolic",
        ),
        (
            NotificationSettingsScope::ChannelChats,
            gettext("Channels"),
            "ggram-channel-symbolic",
        ),
    ]
}

#[derive(Clone)]
pub struct Notifications {
    page: adw::PreferencesPage,
    kinds: RowGroup,
    new_contacts: adw::SwitchRow,
    /// The switch is being set to what Telegram knows.
    is_loading: Rc<Cell<bool>>,
    navigation: adw::NavigationView,
    store: SharedStore,
    toast: Sender<SettingsMsg>,
}

impl Notifications {
    pub fn new(
        store: &SharedStore,
        navigation: &adw::NavigationView,
        toast: Sender<SettingsMsg>,
    ) -> Self {
        let this = Self {
            page: adw::PreferencesPage::new(),
            kinds: RowGroup::new(&gettext("Notifications for Chats")),
            new_contacts: adw::SwitchRow::builder()
                .title(gettext("New Contacts"))
                .subtitle(gettext(
                    "When one of your contacts becomes available on Telegram",
                ))
                .build(),
            is_loading: Rc::default(),
            navigation: navigation.clone(),
            store: store.clone(),
            toast,
        };
        let now = preferences::load();
        let shows = switch(
            &gettext("Show Notifications"),
            now.show_notifications,
            |preferences, is_on| preferences.show_notifications = is_on,
        );
        let preview = switch(
            &gettext("Message Preview"),
            now.show_preview,
            |preferences, is_on| preferences.show_preview = is_on,
        );
        preview.set_subtitle(&gettext("Show message text in notifications"));
        let in_focus = switch(
            &gettext("Also While Telegnome Is in Focus"),
            now.notifies_in_focus,
            |preferences, is_on| preferences.notifies_in_focus = is_on,
        );
        let accounts = switch(
            &gettext("From All Accounts"),
            now.notifies_all_accounts,
            |preferences, is_on| preferences.notifies_all_accounts = is_on,
        );
        let general = adw::PreferencesGroup::new();
        for row in [&shows, &preview, &in_focus, &accounts, &this.new_contacts] {
            general.add(row);
        }
        this.page.add(&general);
        this.page.add(this.kinds.widget());
        this.page.add(&this.badge_group(&now));
        this.page.add(&this.reset_group());

        let known = this.clone();
        this.new_contacts.connect_active_notify(move |row| {
            if !known.is_loading.get() {
                known.set_new_contacts(row.is_active());
            }
        });
        this
    }

    pub fn page(&self) -> &adw::PreferencesPage {
        &self.page
    }

    fn badge_group(&self, now: &Preferences) -> adw::PreferencesGroup {
        let counts = switch(
            &gettext("Show the Counter"),
            now.unread_badge.is_on,
            |preferences, is_on| preferences.unread_badge.is_on = is_on,
        );
        let muted = switch(
            &gettext("Include Muted Chats"),
            now.unread_badge.counts_muted,
            |preferences, is_on| preferences.unread_badge.counts_muted = is_on,
        );
        let messages = switch(
            &gettext("Count Unread Messages"),
            now.unread_badge.counts_messages,
            |preferences, is_on| preferences.unread_badge.counts_messages = is_on,
        );
        messages.set_subtitle(&gettext(
            "Switch off to show the number of unread chats instead of messages",
        ));
        let group = adw::PreferencesGroup::builder()
            .title(gettext("Unread Counter"))
            .description(gettext(
                "On the Chats button, and on the app's icon in docks that support it",
            ))
            .build();
        for row in [&muted, &messages] {
            counts
                .bind_property("active", row, "sensitive")
                .sync_create()
                .build();
        }
        for row in [&counts, &muted, &messages] {
            let settings = self.toast.clone();
            row.connect_active_notify(move |_| settings.emit(SettingsMsg::BadgeChanged));
            group.add(row);
        }
        group
    }

    fn reset_group(&self) -> adw::PreferencesGroup {
        let reset = adw::ButtonRow::builder()
            .title(gettext("Reset All Notifications"))
            .css_classes(["button", "destructive-action"])
            .build();
        let this = self.clone();
        reset.connect_activated(move |row| {
            let this = this.clone();
            confirm(
                row,
                &gettext("Reset All Notifications?"),
                &gettext("All kinds of chats notify again, and all exceptions go."),
                &gettext("_Reset"),
                move || this.reset(),
            );
        });
        let group = adw::PreferencesGroup::new();
        group.add(&reset);
        group
    }

    fn reset(&self) {
        let this = self.clone();
        relm4::spawn_local(async move {
            match call(functions::reset_all_notification_settings(client_id())).await {
                Ok(()) => this.load(),
                Err(error) => toast_error(&this.toast, &error),
            }
        });
    }

    pub fn load(&self) {
        let this = self.clone();
        relm4::spawn_local(async move {
            let hides = functions::get_option(HIDES_NEW_CONTACTS.to_owned(), client_id()).await;
            let hides = matches!(hides, Ok(OptionValue::Boolean(option)) if option.value);
            this.is_loading.set(true);
            this.new_contacts.set_active(!hides);
            this.is_loading.set(false);
        });
        let this = self.clone();
        relm4::spawn_local(async move {
            let mut rows = Vec::new();
            for (scope, title, icon) in scopes() {
                match kind::settings_of(scope.clone()).await {
                    Ok(settings) => {
                        let exceptions = kind::exceptions_of(scope.clone()).await;
                        let count = exceptions.map_or(0, |ids| ids.len());
                        rows.push(this.kind_row(scope, &title, icon, settings, count).upcast());
                    }
                    Err(error) => return toast_error(&this.toast, &error),
                }
            }
            this.kinds.replace(rows);
        });
    }

    fn kind_row(
        &self,
        scope: NotificationSettingsScope,
        title: &str,
        icon: &str,
        settings: ScopeNotificationSettings,
        exceptions: usize,
    ) -> adw::ActionRow {
        let state = if settings.mute_for == 0 {
            gettext("On")
        } else {
            gettext("Off")
        };
        let subtitle = if exceptions == 0 {
            state
        } else {
            let count = ngettext("{n} exception", "{n} exceptions", exceptions as u32);
            format!("{state}, {}", count.replace("{n}", &exceptions.to_string()))
        };
        let row = adw::ActionRow::builder()
            .title(title)
            .subtitle(subtitle)
            .activatable(true)
            .build();
        row.add_prefix(&gtk::Image::from_icon_name(icon));
        row.add_suffix(&gtk::Image::from_icon_name("ggram-forward-arrow-symbolic"));
        let this = self.clone();
        row.connect_activated(move |row| {
            let page = kind::page(scope.clone(), settings.clone(), &this.store, &this.toast);
            let page = section_page(&row.title(), &page);
            let opened = this.clone();
            // The row tells how many exceptions there are.
            page.connect_hidden(move |_| opened.load());
            this.navigation.push(&page);
        });
        row
    }

    fn set_new_contacts(&self, is_on: bool) {
        let toast = self.toast.clone();
        relm4::spawn_local(async move {
            let value = OptionValue::Boolean(OptionValueBoolean { value: !is_on });
            let name = HIDES_NEW_CONTACTS.to_owned();
            if let Err(error) = call(functions::set_option(name, Some(value), client_id())).await {
                toast_error(&toast, &error);
            }
        });
    }
}

fn switch(
    title: &str,
    is_on: bool,
    set: impl Fn(&mut Preferences, bool) + 'static,
) -> adw::SwitchRow {
    let row = adw::SwitchRow::builder().title(title).active(is_on).build();
    row.connect_active_notify(move |row| {
        let is_on = row.is_active();
        preferences::update(|preferences| set(preferences, is_on));
    });
    row
}
