//! When the app turns dark by itself, and how dark.

use std::cell::RefCell;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::glib;
use relm4::{Sender, adw, gtk};

use super::look::{change, is_black};
use super::{SettingsMsg, section_page};
use crate::libs::format::clock_time;
use crate::libs::geolocation::Locator;
use crate::modules::night::{Sun, sun};
use crate::modules::preferences::{self, AutoNight, Preferences, Theme};

/// Minutes between the times to pick from.
const STEP: i32 = 30;
const TIMES: i32 = 24 * 60 / STEP;

/// What the row that leads here says.
pub fn summary() -> String {
    let preferences = preferences::load();
    let hours = |from, to| {
        gettext("From {from} to {to}")
            .replace("{from}", &clock_time(from))
            .replace("{to}", &clock_time(to))
    };
    match preferences.auto_night {
        AutoNight::Off => gettext("Disabled"),
        AutoNight::Hours => hours(preferences.night_from, preferences.night_to),
        AutoNight::Sun => match today(&preferences) {
            Some(Sun::Sets { at, rises }) => hours(at, rises),
            _ => gettext("From Sunset to Sunrise"),
        },
    }
}

fn today(preferences: &Preferences) -> Option<Sun> {
    let now = glib::DateTime::now_local().ok()?;
    preferences.place.map(|place| sun(place, &now))
}

pub fn page(settings: &Sender<SettingsMsg>) -> adw::NavigationPage {
    let preferences = preferences::load();
    let when = adw::PreferencesGroup::new();
    let labels = [
        gettext("Disabled"),
        gettext("Scheduled"),
        gettext("From Sunset to Sunrise"),
    ];
    let mode = adw::ComboRow::builder()
        .title(gettext("Turn On"))
        .model(&gtk::StringList::new(
            &labels.each_ref().map(String::as_str),
        ))
        .selected(position(&AutoNight::ALL, &preferences.auto_night))
        .build();
    let from = time_row(&gettext("From"), preferences.night_from, |minute| {
        change(|preferences| preferences.night_from = minute);
    });
    let to = time_row(&gettext("To"), preferences.night_to, |minute| {
        change(|preferences| preferences.night_to = minute);
    });
    let place = place_row(settings);
    for row in [
        mode.upcast_ref::<gtk::Widget>(),
        from.upcast_ref(),
        to.upcast_ref(),
        place.upcast_ref(),
    ] {
        when.add(row);
    }
    let show_rows = {
        let place = place.clone();
        move |night: AutoNight| {
            from.set_visible(night == AutoNight::Hours);
            to.set_visible(night == AutoNight::Hours);
            place.set_visible(night == AutoNight::Sun);
        }
    };
    show_rows(preferences.auto_night);
    mode.connect_selected_notify(move |mode| {
        let Some(&night) = AutoNight::ALL.get(mode.selected() as usize) else {
            return;
        };
        change(|preferences| preferences.auto_night = night);
        show_rows(night);
        if night == AutoNight::Sun && preferences::load().place.is_none() {
            ActionRowExt::activate(&place);
        }
    });

    let dark = adw::PreferencesGroup::builder()
        .description(gettext(
            "Also used when the system turns dark and the theme follows it.",
        ))
        .build();
    let themes = [gettext("Dark"), "AMOLED".to_owned()];
    let theme = adw::ComboRow::builder()
        .title(gettext("Dark Theme"))
        .model(&gtk::StringList::new(
            &themes.each_ref().map(String::as_str),
        ))
        .selected(u32::from(is_black(&preferences)))
        .build();
    theme.connect_selected_notify(|row| {
        let is_black = row.selected() == 1;
        change(|preferences| {
            preferences.prefers_black = is_black;
            if matches!(preferences.theme, Theme::Dark | Theme::Black) {
                preferences.theme = if is_black { Theme::Black } else { Theme::Dark };
            }
        });
    });
    dark.add(&theme);

    let content = adw::PreferencesPage::new();
    content.add(&when);
    content.add(&dark);
    section_page(&gettext("Auto-Night Mode"), &content)
}

fn position<T: PartialEq>(all: &[T], one: &T) -> u32 {
    all.iter()
        .position(|other| other == one)
        .unwrap_or_default() as u32
}

fn time_row(title: &str, current: i32, on_pick: impl Fn(i32) + 'static) -> adw::ComboRow {
    let times: Vec<String> = (0..TIMES).map(|index| clock_time(index * STEP)).collect();
    let times: Vec<&str> = times.iter().map(String::as_str).collect();
    let row = adw::ComboRow::builder()
        .title(title)
        .model(&gtk::StringList::new(&times))
        .selected((current / STEP) as u32)
        .build();
    row.connect_selected_notify(move |row| on_pick(row.selected() as i32 * STEP));
    row
}

/// Asks where the computer is, once for each click.
fn place_row(settings: &Sender<SettingsMsg>) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(gettext("Update Location"))
        .activatable(true)
        .build();
    row.add_suffix(&gtk::Image::from_icon_name("ggram-location-symbolic"));
    let show = |row: &adw::ActionRow| {
        row.set_subtitle(&match today(&preferences::load()) {
            Some(Sun::Sets { .. }) => summary(),
            Some(Sun::StaysUp) => gettext("The sun does not set there today"),
            Some(Sun::StaysDown) => gettext("The sun does not rise there today"),
            None => {
                gettext("Needed for the times of sunset and sunrise. It stays on this computer.")
            }
        });
    };
    row.connect_map(show);
    let locator: Rc<RefCell<Option<Locator>>> = Rc::default();
    let settings = settings.clone();
    row.connect_activated(move |row| {
        let (row, found, settings) = (row.downgrade(), locator.clone(), settings.clone());
        locator.replace(Some(Locator::start(move |location| {
            match location {
                // An exact place is not needed, so it isn't kept.
                Some(location) => {
                    let rough = |degrees: f64| (degrees * 10.0).round() / 10.0;
                    let place = (rough(location.latitude), rough(location.longitude));
                    change(|preferences| preferences.place = Some(place));
                }
                None => settings.emit(SettingsMsg::Toast(gettext(
                    "Your location is not available",
                ))),
            }
            if let Some(row) = row.upgrade() {
                show(&row);
            }
            let found = found.clone();
            // Not from inside its own answer.
            glib::idle_add_local_once(move || drop(found.take()));
        })));
    });
    row
}
