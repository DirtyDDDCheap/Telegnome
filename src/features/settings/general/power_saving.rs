//! What moves, and the switch that stops it all.

use gettextrs::gettext;
use relm4::adw;
use relm4::adw::prelude::*;

use crate::modules::power::{self, Motion, PowerSaving};
use crate::modules::preferences;

pub fn state() -> String {
    if power::is_forced() {
        gettext("On, with the computer's power saver")
    } else if preferences::load().power_saving.is_on {
        gettext("On")
    } else {
        gettext("Off")
    }
}

pub fn page() -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();
    let now = preferences::load().power_saving;

    let saving = adw::SwitchRow::builder()
        .title(gettext("Power Saving Mode"))
        .subtitle(gettext("Reduce all animations that need much power"))
        .active(now.is_on)
        .build();
    let follows = adw::SwitchRow::builder()
        .title(gettext("Turn On With the Computer's Power Saver"))
        .active(now.follows_system)
        .build();
    let mode = adw::PreferencesGroup::new();
    mode.add(&saving);
    mode.add(&follows);
    page.add(&mode);

    let moves = adw::PreferencesGroup::builder()
        .title(gettext("Animations"))
        .build();
    for motion in Motion::ALL {
        let (title, subtitle) = texts(motion);
        moves.add(&motion_switch(motion, &title, &subtitle));
    }
    page.add(&moves);

    let group = moves.clone();
    let show = move || {
        let is_saving = power::is_forced() || preferences::load().power_saving.is_on;
        group.set_sensitive(!is_saving);
    };
    show();
    let update = show.clone();
    saving.connect_active_notify(move |row| {
        let is_on = row.is_active();
        change(|power| power.is_on = is_on);
        update();
    });
    follows.connect_active_notify(move |row| {
        let is_on = row.is_active();
        change(|power| power.follows_system = is_on);
        show();
    });
    page
}

/// Follows a change on another page.
pub fn motion_switch(motion: Motion, title: &str, subtitle: &str) -> adw::SwitchRow {
    let is_on = move || preferences::load().power_saving.moves[motion as usize];
    let row = adw::SwitchRow::builder()
        .title(title)
        .subtitle(subtitle)
        .active(is_on())
        .build();
    row.connect_map(move |row| row.set_active(is_on()));
    row.connect_active_notify(move |row| {
        let is_active = row.is_active();
        if is_active != is_on() {
            change(|power| power.moves[motion as usize] = is_active);
        }
    });
    row
}

fn change(change: impl FnOnce(&mut PowerSaving)) {
    power::apply(&preferences::update(|preferences| {
        change(&mut preferences.power_saving);
    }));
}

fn texts(motion: Motion) -> (String, String) {
    match motion {
        Motion::ReactionEffects => (
            gettext("Emoji Effects"),
            gettext("Show animated effects for reactions"),
        ),
        Motion::Emoji => (
            gettext("Emoji Animations"),
            gettext("Loop animated emoji in messages, reactions and statuses"),
        ),
        Motion::Stickers => (
            gettext("Sticker Animations"),
            gettext("Loop animated stickers in chats and in the panel"),
        ),
        Motion::Gifs => (
            gettext("Autoplay GIFs"),
            gettext("Play GIFs in chats and in the panel"),
        ),
        Motion::Videos => (
            gettext("Autoplay Videos"),
            gettext("Play videos and video messages in chats without sound"),
        ),
        Motion::Interface => (
            gettext("Interface Animations"),
            gettext("Movements of windows, menus and messages"),
        ),
    }
}
