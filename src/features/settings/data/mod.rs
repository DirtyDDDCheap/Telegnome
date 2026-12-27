//! Data and Storage: what the app keeps on the computer, and the way to Telegram.

mod auto_download;
mod storage;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::{Sender, adw, gtk};

use super::{SettingsMsg, section_page, toast_error};
use crate::features::{media, proxy};
use crate::libs::format::format_file_size;
use crate::modules::auto_download::Place;
use crate::modules::preferences::{self, Preferences};

#[derive(Clone)]
pub struct Data {
    page: adw::PreferencesPage,
    storage: adw::ActionRow,
    proxy: adw::ActionRow,
    toast: Sender<SettingsMsg>,
}

impl Data {
    pub fn new(navigation: &adw::NavigationView, toast: Sender<SettingsMsg>) -> Self {
        let data = Self {
            page: adw::PreferencesPage::new(),
            storage: opening_row(&gettext("Storage Usage")),
            proxy: opening_row(&gettext("Proxy")),
            toast,
        };
        let usage = adw::PreferencesGroup::new();
        usage.add(&data.storage);
        usage.add(&data.proxy);
        data.page.add(&usage);
        data.page.add(&download_group(navigation));
        data.page.add(&autoplay_group());

        let (navigation, opened) = (navigation.clone(), data.clone());
        data.storage.connect_activated(move |row| {
            let changed = opened.clone();
            let content = storage::page(opened.toast.clone(), move || changed.load());
            navigation.push(&section_page(&row.title(), &content));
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

fn autoplay_group() -> adw::PreferencesGroup {
    let now = preferences::load();
    let switch =
        |title: String, is_on: bool| adw::SwitchRow::builder().title(title).active(is_on).build();
    let gifs = switch(gettext("GIFs"), now.autoplay_gifs);
    gifs.connect_active_notify(|row| {
        let is_on = row.is_active();
        change(|preferences| preferences.autoplay_gifs = is_on);
    });
    let videos = switch(gettext("Videos"), now.autoplay_videos);
    videos.connect_active_notify(|row| {
        let is_on = row.is_active();
        change(|preferences| preferences.autoplay_videos = is_on);
    });
    let group = adw::PreferencesGroup::builder()
        .title(gettext("Autoplay Media"))
        .build();
    group.add(&gifs);
    group.add(&videos);
    group
}

fn opening_row(title: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(title)
        .activatable(true)
        .css_classes(["property-row"])
        .build();
    row.add_suffix(&gtk::Image::from_icon_name("ggram-forward-arrow-symbolic"));
    row
}
