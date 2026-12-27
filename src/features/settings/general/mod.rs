//! How messages are written and what the app does by itself.

mod power_saving;
mod shortcuts;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::{adw, gtk};

use super::{opening_row, section_page};
use crate::modules::power::Motion;
use crate::modules::preferences::{self, DoubleClick, Preferences};

pub use power_saving::motion_switch;

pub fn page(navigation: &adw::NavigationView) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();
    page.add(&writing_group());
    page.add(&double_click_group());
    page.add(&pages_group(navigation));
    page
}

fn writing_group() -> adw::PreferencesGroup {
    let now = preferences::load();
    let enter = gtk::CheckButton::new();
    let ctrl_enter = gtk::CheckButton::builder().group(&enter).build();
    ctrl_enter.set_active(now.sends_with_ctrl);
    enter.set_active(!now.sends_with_ctrl);
    ctrl_enter.connect_toggled(|check| {
        let is_on = check.is_active();
        preferences::update(|preferences| preferences.sends_with_ctrl = is_on);
    });

    let group = adw::PreferencesGroup::builder()
        .title(gettext("Message Box"))
        .build();
    let ways = [
        (gettext("Send with Enter"), &enter),
        (gettext("Send with Ctrl + Enter"), &ctrl_enter),
    ];
    for (title, check) in ways {
        check.set_valign(gtk::Align::Center);
        let row = adw::ActionRow::builder()
            .title(title)
            .activatable_widget(check)
            .build();
        row.add_prefix(check);
        group.add(&row);
    }
    let replaces = switch(
        &gettext("Replace Emoji Automatically"),
        &gettext("Turns :) into an emoji. Undo brings the characters back."),
        now.replaces_emoticons,
        |preferences, is_on| preferences.replaces_emoticons = is_on,
    );
    let suggests = switch(
        &gettext("Suggest Emoji"),
        &gettext("Lists matching emoji after a colon, as in :heart"),
        now.suggests_emoji,
        |preferences, is_on| preferences.suggests_emoji = is_on,
    );
    group.add(&replaces);
    group.add(&suggests);
    group
}

fn double_click_group() -> adw::PreferencesGroup {
    let labels = DoubleClick::ALL.map(|click| match click {
        DoubleClick::Reply => gettext("Reply to Message"),
        DoubleClick::Edit => gettext("Edit Message"),
        DoubleClick::Forward => gettext("Forward"),
        DoubleClick::React => gettext("Add Reaction"),
    });
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let now = preferences::load().double_click;
    let row = adw::ComboRow::builder()
        .title(gettext("Double Click Beside a Message"))
        .model(&gtk::StringList::new(&labels))
        .build();
    let selected = DoubleClick::ALL.iter().position(|click| *click == now);
    row.set_selected(selected.unwrap_or_default() as u32);
    row.connect_selected_notify(|row| {
        if let Some(&click) = DoubleClick::ALL.get(row.selected() as usize) {
            preferences::update(|preferences| preferences.double_click = click);
        }
    });
    let group = adw::PreferencesGroup::new();
    group.add(&row);
    group
}

fn pages_group(navigation: &adw::NavigationView) -> adw::PreferencesGroup {
    let saving = opening_row(&gettext("Power Saving"));
    saving.connect_map(|row| row.set_subtitle(&power_saving::state()));
    let opened = navigation.clone();
    saving.connect_activated(move |row| {
        opened.push(&section_page(&row.title(), &power_saving::page()));
    });
    let keys = opening_row(&gettext("Keyboard Shortcuts"));
    let opened = navigation.clone();
    keys.connect_activated(move |row| {
        opened.push(&section_page(&row.title(), &shortcuts::page()));
    });
    let group = adw::PreferencesGroup::new();
    group.add(&saving);
    group.add(&keys);
    group
}

fn switch(
    title: &str,
    subtitle: &str,
    is_on: bool,
    set: impl Fn(&mut Preferences, bool) + 'static,
) -> adw::SwitchRow {
    let row = adw::SwitchRow::builder()
        .title(title)
        .subtitle(subtitle)
        .active(is_on)
        .build();
    row.connect_active_notify(move |row| {
        let is_on = row.is_active();
        preferences::update(|preferences| set(preferences, is_on));
    });
    row
}

/// The switches that the data page shows too.
pub fn autoplay_group() -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title(gettext("Autoplay Media"))
        .build();
    for (motion, title) in [
        (Motion::Gifs, gettext("GIFs")),
        (Motion::Videos, gettext("Videos")),
    ] {
        group.add(&motion_switch(motion, &title, ""));
    }
    group
}
