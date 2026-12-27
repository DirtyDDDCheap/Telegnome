//! Data and Storage: what the app keeps on the computer, and the way to Telegram.

mod storage;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::{Sender, adw, gtk};

use super::{SettingsMsg, section_page, toast_error};
use crate::features::{media, proxy};
use crate::libs::format::format_file_size;
use crate::modules::preferences;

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

fn autoplay_group() -> adw::PreferencesGroup {
    let gifs = adw::SwitchRow::builder()
        .title(gettext("GIFs"))
        .active(preferences::load().autoplay_gifs)
        .build();
    gifs.connect_active_notify(|row| {
        let is_on = row.is_active();
        preferences::update(|preferences| preferences.autoplay_gifs = is_on);
        media::set_autoplay_gifs(is_on);
    });
    let group = adw::PreferencesGroup::builder()
        .title(gettext("Autoplay Media"))
        .build();
    group.add(&gifs);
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
