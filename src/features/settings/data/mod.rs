//! Data and Storage: what the app keeps on the computer, and the way to Telegram.

mod auto_download;
mod storage;
mod traffic;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::{Sender, adw};

use super::{SettingsMsg, opening_row, section_page, toast_error};
use crate::features::{media, proxy};
use crate::libs::format::format_file_size;
use crate::modules::auto_download::Place;
use crate::modules::preferences::{self, Preferences};

#[derive(Clone)]
pub struct Data {
    page: adw::PreferencesPage,
    storage: adw::ActionRow,
    traffic: adw::ActionRow,
    proxy: adw::ActionRow,
    toast: Sender<SettingsMsg>,
}

impl Data {
    pub fn new(navigation: &adw::NavigationView, toast: Sender<SettingsMsg>) -> Self {
        let data = Self {
            page: adw::PreferencesPage::new(),
            storage: opening_row(&gettext("Storage Usage")),
            traffic: opening_row(&gettext("Data Usage")),
            proxy: opening_row(&gettext("Proxy")),
            toast,
        };
        let usage = adw::PreferencesGroup::new();
        usage.add(&data.storage);
        usage.add(&data.traffic);
        usage.add(&data.proxy);
        data.page.add(&usage);
        data.page.add(&download_group(navigation));
        data.page.add(&super::general::autoplay_group());

        let (pages, opened) = (navigation.clone(), data.clone());
        data.storage.connect_activated(move |row| {
            let changed = opened.clone();
            let content = storage::page(opened.toast.clone(), move || changed.load());
            pages.push(&section_page(&row.title(), &content));
        });
        let (pages, opened) = (navigation.clone(), data.clone());
        data.traffic.connect_activated(move |row| {
            let changed = opened.clone();
            let content = traffic::page(opened.toast.clone(), move || changed.load());
            pages.push(&section_page(&row.title(), &content));
        });
        let opened = data.clone();
        data.proxy.connect_activated(move |row| {
            let changed = opened.clone();
            proxy::present(row, move || changed.load());
        });
        data
    }

    pub fn page(&self) -> &adw::PreferencesPage {
        &self.page
    }

    pub fn load(&self) {
        let data = self.clone();
        relm4::spawn_local(async move {
            match storage::total().await {
                Ok(size) => data.storage.set_subtitle(&format_file_size(size)),
                Err(error) => toast_error(&data.toast, &error),
            }
            match traffic::total().await {
                Ok(size) => data.traffic.set_subtitle(&format_file_size(size)),
                Err(error) => toast_error(&data.toast, &error),
            }
            match proxy::is_on().await {
                Ok(true) => data.proxy.set_subtitle(&gettext("On")),
                Ok(false) => data.proxy.set_subtitle(&gettext("Off")),
                Err(error) => toast_error(&data.toast, &error),
            }
        });
    }
}

fn download_group(navigation: &adw::NavigationView) -> adw::PreferencesGroup {
    let settings = preferences::load().auto_download;
    let group = adw::PreferencesGroup::builder()
        .title(gettext("Auto-Download"))
        .build();
    let switch = adw::SwitchRow::builder()
        .title(gettext("Auto-Download Media"))
        .active(settings.is_on)
        .build();
    group.add(&switch);
    for place in Place::ALL {
        let row = opening_row(&auto_download::title_of(place));
        row.set_subtitle(&auto_download::summary(&settings, place));
        switch
            .bind_property("active", &row, "sensitive")
            .sync_create()
            .build();
        let navigation = navigation.clone();
        row.connect_activated(move |row| {
            let shown = row.clone();
            let page = auto_download::page(place, move || {
                let preferences = preferences::load();
                media::automatic::apply(&preferences);
                let summary = auto_download::summary(&preferences.auto_download, place);
                shown.set_subtitle(&summary);
            });
            navigation.push(&section_page(&row.title(), &page));
        });
        group.add(&row);
    }
    switch.connect_active_notify(|row| {
        let is_on = row.is_active();
        change(|preferences| preferences.auto_download.is_on = is_on);
    });
    group
}

fn change(change: impl FnOnce(&mut Preferences)) {
    media::automatic::apply(&preferences::update(change));
}
