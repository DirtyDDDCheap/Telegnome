//! The Appearance page: a piece of a chat, and everything that changes its look.

mod auto_night;
mod look;
mod name_color;
mod preview;
mod themes;

use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::gdk;
use relm4::{Sender, adw, gtk};

use super::{SettingsMsg, section_page};
use crate::features::wallpaper;
use crate::modules::preferences::{self, Accent, Preferences, Theme};
use crate::modules::store::SharedStore;
use look::change;
use preview::Preview;
use themes::ColorThemes;

pub use look::{apply, follow_system_accent};

/// The sizes of a message's text to pick from, in pixels.
const TEXT_SIZES: [i32; 9] = [12, 13, 14, 15, 16, 17, 18, 20, 22];

fn theme_labels() -> [String; 4] {
    [
        gettext("System"),
        gettext("Light"),
        gettext("Dark"),
        "AMOLED".to_owned(),
    ]
}

fn accent_labels() -> [String; 7] {
    [
        gettext("Blue"),
        gettext("Teal"),
        gettext("Purple"),
        gettext("Pink"),
        gettext("Orange"),
        gettext("Same as the System"),
        gettext("Another Color"),
    ]
}

pub struct Appearance {
    page: adw::PreferencesPage,
}

impl Appearance {
    pub fn new(
        store: &SharedStore,
        navigation: &adw::NavigationView,
        settings: &Sender<SettingsMsg>,
    ) -> Self {
        let preferences = preferences::load();
        let preview = Rc::new(Preview::new(store));
        let on_look = {
            let (preview, settings) = (preview.clone(), settings.clone());
            move || {
                preview.update(None);
                settings.emit(SettingsMsg::MessageStyleChanged);
            }
        };
        let look = adw::PreferencesGroup::new();
        look.add(&preview.root);
        let text = adw::PreferencesGroup::new();
        text.add(&text_size_row(preferences.text_size, on_look.clone()));
        text.add(&emoji_row(preferences.big_emoji, on_look.clone()));

        let colors = adw::PreferencesGroup::new();
        colors.add(&theme_row(preferences.theme));
        let themes = Rc::new(ColorThemes::new(store, settings));
        colors.add(&themes.row);
        colors.add(&accent_row(&preferences, &themes));

        let chats = adw::PreferencesGroup::new();
        let wallpaper = {
            let shown = preview.clone();
            wallpaper_row(store, settings, move || shown.update(None))
        };
        chats.add(&bubbles_row(preferences.bubbles, &wallpaper, on_look));
        chats.add(&wallpaper);

        let more = adw::PreferencesGroup::new();
        let night = link_row(&gettext("Auto-Night Mode"));
        night.connect_map(|row| row.set_subtitle(&auto_night::summary()));
        let (pages, toast) = (navigation.clone(), settings.clone());
        night.connect_activated(move |_| pages.push(&auto_night::page(&toast)));
        let name = link_row(&gettext("Your Name Color"));
        let (pages, toast, own) = (navigation.clone(), settings.clone(), store.clone());
        name.connect_activated(move |_| pages.push(&name_color::page(&own, &toast)));
        more.add(&night);
        more.add(&name);

        let page = adw::PreferencesPage::new();
        for group in [&look, &text, &colors, &chats, &more] {
            page.add(group);
        }
        let refresh = move || {
            preview.update(None);
            themes.update();
        };
        let (shown, refresh_dark) = (page.downgrade(), refresh.clone());
        page.connect_map(move |_| refresh());
        adw::StyleManager::default().connect_dark_notify(move |_| {
            if shown.upgrade().is_some_and(|page| page.is_mapped()) {
                refresh_dark();
            }
        });
        Self { page }
    }

    pub fn page(&self) -> &adw::PreferencesPage {
        &self.page
    }
}

fn link_row(title: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(title)
        .activatable(true)
        .build();
    row.add_suffix(&gtk::Image::from_icon_name("ggram-forward-arrow-symbolic"));
    row
}

fn text_size_row(current: i32, on_change: impl Fn() + 'static) -> gtk::ListBoxRow {
    let last = (TEXT_SIZES.len() - 1) as f64;
    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, last, 1.0);
    scale.set_round_digits(0);
    scale.set_hexpand(true);
    let nearest = (0..TEXT_SIZES.len()).min_by_key(|&index| (TEXT_SIZES[index] - current).abs());
    scale.set_value(nearest.unwrap_or_default() as f64);
    scale.update_property(&[gtk::accessible::Property::Label(&gettext("Text Size"))]);
    let shown = gtk::Label::builder()
        .label(current.to_string())
        .css_classes(["dim-label", "numeric"])
        .width_chars(2)
        .build();
    let label = shown.clone();
    scale.connect_value_changed(move |scale| {
        let Some(&size) = TEXT_SIZES.get(scale.value().round() as usize) else {
            return;
        };
        if preferences::load().text_size != size {
            label.set_label(&size.to_string());
            change(|preferences| preferences.text_size = size);
            on_change();
        }
    });
    let line = gtk::Box::builder().spacing(6).build();
    line.append(&letter("text-size-small"));
    line.append(&scale);
    line.append(&letter("text-size-large"));
    line.append(&shown);
    card_row(&gettext("Text Size"), None, &line)
}

fn letter(class: &str) -> gtk::Label {
    gtk::Label::builder()
        .label("A")
        .css_classes([class])
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build()
}

fn emoji_row(is_on: bool, on_change: impl Fn() + 'static) -> adw::SwitchRow {
    let row = adw::SwitchRow::builder()
        .title(gettext("Large Emoji"))
        .subtitle(gettext("In messages with nothing but emoji"))
        .active(is_on)
        .build();
    row.connect_active_notify(move |row| {
        let is_on = row.is_active();
        change(|preferences| preferences.big_emoji = is_on);
        on_change();
    });
    row
}

fn card_row(
    title: &str,
    subtitle: Option<&gtk::Label>,
    content: &impl IsA<gtk::Widget>,
) -> gtk::ListBoxRow {
    let heading = gtk::Label::builder().label(title).xalign(0.0).build();
    let column = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["appearance-row"])
        .build();
    column.append(&heading);
    if let Some(subtitle) = subtitle {
        column.append(subtitle);
    }
    column.append(content);
    gtk::ListBoxRow::builder()
        .child(&column)
        .activatable(false)
        .selectable(false)
        .build()
}

/// Buttons of one choice: clicking one marks it `selected` and clears the others.
fn choice_buttons(
    buttons: &[gtk::Button],
    selected: Option<usize>,
    on_pick: impl Fn(usize) + Clone + 'static,
) {
    for (index, button) in buttons.iter().enumerate() {
        if Some(index) == selected {
            button.add_css_class("selected");
        }
        let (all, on_pick) = (buttons.to_vec(), on_pick.clone());
        button.connect_clicked(move |_| {
            for (other_index, other) in all.iter().enumerate() {
                if other_index == index {
                    other.add_css_class("selected");
                } else {
                    other.remove_css_class("selected");
                }
            }
            on_pick(index);
        });
    }
}

fn theme_row(current: Theme) -> gtk::ListBoxRow {
    let tiles = gtk::Box::builder().spacing(12).homogeneous(true).build();
    let buttons: Vec<gtk::Button> = Theme::ALL
        .iter()
        .zip(theme_labels())
        .map(|(theme, label)| {
            let preview = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(5)
                .valign(gtk::Align::Fill)
                .css_classes(["theme-preview"])
                .build();
            preview.add_css_class(&format!("theme-{}", theme.key()));
            preview.set_size_request(-1, 64);
            let line = gtk::Box::builder()
                .css_classes(["preview-line"])
                .halign(gtk::Align::Start)
                .valign(gtk::Align::End)
                .vexpand(true)
                .build();
            line.set_size_request(48, 10);
            let bubble = gtk::Box::builder()
                .css_classes(["preview-bubble"])
                .halign(gtk::Align::End)
                .valign(gtk::Align::Start)
                .vexpand(true)
                .build();
            bubble.set_size_request(40, 10);
            preview.append(&line);
            preview.append(&bubble);
            let column = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(6)
                .build();
            column.append(&preview);
            column.append(
                &gtk::Label::builder()
                    .label(&label)
                    .css_classes(["tile-label"])
                    .build(),
            );
            let button = gtk::Button::builder()
                .child(&column)
                .css_classes(["flat", "theme-tile"])
                .tooltip_text(&label)
                .build();
            tiles.append(&button);
            button
        })
        .collect();
    choice_buttons(
        &buttons,
        Theme::ALL.iter().position(|t| *t == current),
        |index| {
            if let Some(&theme) = Theme::ALL.get(index) {
                change(|preferences| {
                    preferences.theme = theme;
                    match theme {
                        Theme::Dark => preferences.prefers_black = false,
                        Theme::Black => preferences.prefers_black = true,
                        Theme::System | Theme::Light => {}
                    }
                });
            }
        },
    );
    card_row(&gettext("Theme"), None, &tiles)
}

/// A picked accent takes the place of the ready-made themes' colors.
fn accent_row(preferences: &Preferences, themes: &Rc<ColorThemes>) -> gtk::ListBoxRow {
    let current = preferences.accent;
    let name = |accent: Accent| {
        let index = Accent::ALL
            .iter()
            .position(|a| *a == accent)
            .unwrap_or_default();
        accent_labels()[index].clone()
    };
    let subtitle = gtk::Label::builder()
        .label(name(current))
        .xalign(0.0)
        .css_classes(["dim-label", "row-subtitle"])
        .build();
    let swatches = gtk::Box::builder().spacing(8).homogeneous(true).build();
    let buttons: Vec<gtk::Button> = Accent::ALL
        .iter()
        .zip(accent_labels())
        .map(|(accent, label)| swatch(&format!("swatch-{}", accent.key()), &label))
        .collect();
    for button in &buttons {
        swatches.append(button);
    }
    let label = subtitle.clone();
    let (own, themes) = (buttons.last().cloned(), themes.clone());
    choice_buttons(
        &buttons,
        Accent::ALL.iter().position(|a| *a == current),
        move |index| {
            let Some(&accent) = Accent::ALL.get(index) else {
                return;
            };
            label.set_label(&name(accent));
            change(|preferences| {
                preferences.accent = accent;
                preferences.color_themes = [None, None];
            });
            themes.update();
            if let Some(own) = own.as_ref().filter(|_| accent == Accent::Own) {
                pick_own_accent(own);
            }
        },
    );
    card_row(&gettext("Accent Color"), Some(&subtitle), &swatches)
}

fn pick_own_accent(button: &gtk::Button) {
    let dialog = gtk::ColorDialog::builder()
        .title(gettext("Accent Color"))
        .with_alpha(false)
        .build();
    let window = button.root().and_downcast::<gtk::Window>();
    let current = wallpaper::rgba(preferences::load().own_accent);
    let on_pick = |color: Result<gdk::RGBA, _>| {
        if let Ok(color) = color {
            change(|preferences| preferences.own_accent = wallpaper::rgb(&color));
        }
    };
    dialog.choose_rgba(
        window.as_ref(),
        Some(&current),
        gtk::gio::Cancellable::NONE,
        on_pick,
    );
}

fn swatch(class: &str, label: &str) -> gtk::Button {
    let button = gtk::Button::builder()
        .css_classes(["accent-swatch", class])
        .tooltip_text(label)
        .valign(gtk::Align::Center)
        .halign(gtk::Align::Center)
        .build();
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button
}

/// Off is macOS Telegram's list mode, which has no wallpaper either.
fn bubbles_row(
    is_on: bool,
    wallpaper: &adw::ActionRow,
    on_change: impl Fn() + 'static,
) -> adw::SwitchRow {
    let row = adw::SwitchRow::builder()
        .title(gettext("Bubble Mode"))
        .active(is_on)
        .build();
    wallpaper.set_sensitive(is_on);
    let wallpaper = wallpaper.clone();
    row.connect_active_notify(move |row| {
        let is_on = row.is_active();
        wallpaper.set_sensitive(is_on);
        change(|preferences| preferences.bubbles = is_on);
        on_change();
    });
    row
}

/// Opens the gallery of wallpapers. The choice is for the light or the dark theme, whichever
/// shows.
fn wallpaper_row(
    store: &SharedStore,
    settings: &Sender<SettingsMsg>,
    on_change: impl Fn() + Clone + 'static,
) -> adw::ActionRow {
    let row = link_row(&gettext("Chat Wallpaper"));
    let (store, settings) = (store.clone(), settings.clone());
    row.connect_activated(move |row| {
        let (settings, on_change) = (settings.clone(), on_change.clone());
        wallpaper::present(row, &store, wallpaper::Target::AllChats, move || {
            change(|_| {});
            on_change();
            settings.emit(SettingsMsg::LookChanged);
        });
    });
    row
}
