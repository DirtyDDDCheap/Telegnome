//! Telegram's ready-made themes. The light and the dark theme have one of their own each.

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::{Sender, gtk};
use tdlib_rs::types::EmojiChatTheme;

use super::look::change;
use super::{SettingsMsg, card_row};
use crate::components::widgets::choice_buttons;
use crate::features::wallpaper;
use crate::modules::preferences;
use crate::modules::store::SharedStore;

pub struct ColorThemes {
    pub row: gtk::ListBoxRow,
    tiles: gtk::Box,
    store: SharedStore,
    settings: Sender<SettingsMsg>,
}

impl ColorThemes {
    pub fn new(store: &SharedStore, settings: &Sender<SettingsMsg>) -> Self {
        let tiles = gtk::Box::builder().spacing(16).build();
        let scroller = gtk::ScrolledWindow::builder()
            .vscrollbar_policy(gtk::PolicyType::Never)
            .child(&tiles)
            .css_classes(["theme-strip"])
            .build();
        Self {
            row: card_row(&gettext("Color Theme"), None, &scroller),
            tiles,
            store: store.clone(),
            settings: settings.clone(),
        }
    }

    /// The tiles of the theme that shows, light or dark.
    pub fn update(&self) {
        while let Some(tile) = self.tiles.first_child() {
            self.tiles.remove(&tile);
        }
        let themes = self.store.borrow().chat_themes.clone();
        self.row.set_visible(!themes.is_empty());
        let shade = usize::from(wallpaper::is_dark());
        let current = preferences::load().color_themes[shade].take();
        let mut buttons = vec![tile_button(
            &wallpaper::no_theme_tile(),
            &gettext("Default"),
        )];
        for theme in &themes {
            buttons.push(tile_button(&wallpaper::tile(theme), &theme.name));
        }
        for button in &buttons {
            self.tiles.append(button);
        }
        let selected = current.as_ref().map_or(Some(0), |current| {
            let place = themes.iter().position(|theme| theme.name == current.name);
            place.map(|place| place + 1)
        });
        let (store, settings) = (self.store.clone(), self.settings.clone());
        choice_buttons(&buttons, selected, move |index| {
            let theme = index.checked_sub(1).and_then(|index| themes.get(index));
            pick(shade, theme.cloned(), &store, &settings);
        });
    }
}

fn tile_button(tile: &impl IsA<gtk::Widget>, label: &str) -> gtk::Button {
    let button = gtk::Button::builder()
        .child(tile)
        .tooltip_text(label)
        .css_classes(["flat", "wallpaper-choice"])
        .build();
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button
}

fn pick(
    shade: usize,
    theme: Option<EmojiChatTheme>,
    store: &SharedStore,
    settings: &Sender<SettingsMsg>,
) {
    let mut previous = None;
    change(|preferences| {
        let chosen = theme.as_ref().map(wallpaper::chosen_theme);
        previous = std::mem::replace(&mut preferences.color_themes[shade], chosen);
    });
    settings.emit(SettingsMsg::LookChanged);
    let (store, settings) = (store.clone(), settings.clone());
    relm4::spawn_local(async move {
        let previous = previous.map(|theme| theme.name);
        if let Err(error) = wallpaper::set_for_all(&store, theme, previous).await {
            settings.emit(SettingsMsg::Toast(error.to_string()));
        }
        change(|_| {});
        settings.emit(SettingsMsg::LookChanged);
    });
}
