//! Stickers and emoji: the installed sets in their order, the archived and the trending ones,
//! and the quick reaction.

mod installed;
mod others;
mod quick_reaction;
mod row;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::{Sender, adw, gtk};
use tdlib_rs::enums::StickerType;

use super::general::motion_switch;
use super::{SettingsMsg, opening_row, section_page};
use crate::modules::power::Motion;
use crate::modules::store::SharedStore;
use installed::Installed;
use others::{Kind, Others};
use quick_reaction::QuickReaction;

#[derive(Clone)]
pub struct Stickers {
    page: adw::PreferencesPage,
    installed: Installed,
    quick_reaction: QuickReaction,
    trending: gtk::Label,
}

impl Stickers {
    pub fn new(
        navigation: &adw::NavigationView,
        store: &SharedStore,
        toast: &Sender<SettingsMsg>,
    ) -> Self {
        let this = Self {
            page: adw::PreferencesPage::new(),
            installed: Installed::new(StickerType::Regular, toast),
            quick_reaction: QuickReaction::new(store, toast),
            trending: gtk::Label::builder()
                .css_classes(["dim-label", "numeric"])
                .build(),
        };

        let general = adw::PreferencesGroup::new();
        general.add(this.quick_reaction.row());
        general.add(&motion_switch(
            Motion::Stickers,
            &gettext("Loop Animated Stickers"),
            "",
        ));
        this.page.add(&general);

        let pages = adw::PreferencesGroup::new();
        let trending = adw::ActionRow::builder()
            .title(gettext("Trending Stickers"))
            .activatable(true)
            .build();
        trending.add_suffix(&this.trending);
        trending.add_suffix(&gtk::Image::from_icon_name("ggram-forward-arrow-symbolic"));
        let archived = opening_row(&gettext("Archived Stickers"));
        let emoji = opening_row(&gettext("Custom Emoji"));
        for (row, kind) in [(&trending, Kind::Trending), (&archived, Kind::Archived)] {
            let (navigation, toast) = (navigation.clone(), toast.clone());
            row.connect_activated(move |row| {
                let others = Others::new(kind, StickerType::Regular, &toast);
                navigation.push(&section_page(&row.title(), others.page()));
            });
        }
        let (opened, errors) = (navigation.clone(), toast.clone());
        emoji.connect_activated(move |row| {
            opened.push(&section_page(&row.title(), &emoji_page(&opened, &errors)));
        });
        for row in [&trending, &archived, &emoji] {
            pages.add(row);
        }
        this.page.add(&pages);
        this.page.add(this.installed.widget());
        this
    }

    pub fn page(&self) -> &adw::PreferencesPage {
        &self.page
    }

    pub fn load(&self) {
        self.installed.load();
        self.quick_reaction.show();
        let trending = self.trending.clone();
        relm4::spawn_local(async move {
            let count = others::unseen_count().await;
            let label = count.to_string();
            trending.set_label(if count > 0 { &label } else { "" });
        });
    }
}

fn emoji_page(
    navigation: &adw::NavigationView,
    toast: &Sender<SettingsMsg>,
) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();
    let group = adw::PreferencesGroup::new();
    for (title, kind) in [
        (gettext("Trending Emoji"), Kind::Trending),
        (gettext("Archived Emoji"), Kind::Archived),
    ] {
        let row = opening_row(&title);
        let (navigation, toast) = (navigation.clone(), toast.clone());
        row.connect_activated(move |row| {
            let others = Others::new(kind, StickerType::CustomEmoji, &toast);
            navigation.push(&section_page(&row.title(), others.page()));
        });
        group.add(&row);
    }
    page.add(&group);
    let installed = Installed::new(StickerType::CustomEmoji, toast);
    page.add(installed.widget());
    // Also after another page that adds or removes sets.
    page.connect_map(move |_| installed.load());
    page
}
