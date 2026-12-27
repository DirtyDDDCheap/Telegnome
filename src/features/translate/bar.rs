//! The card above a chat in another language that translates all of it.

use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::{self, gio};

use super::languages;
use crate::components::widgets::{
    MenuEntry, MenuParts, PlainAction, fill_menu, icon_button, plain_actions, popup_menu,
};

/// What a chat can be translated from and to.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub from: &'static str,
    pub to: String,
    pub is_on: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum Action {
    Toggle,
    ChooseLanguage,
    /// Never offers the chat's language again.
    KeepLanguage,
    Hide,
}

const ACTIONS: &[PlainAction<Action>] = &[
    PlainAction {
        name: "language",
        msg: || Action::ChooseLanguage,
    },
    PlainAction {
        name: "keep",
        msg: || Action::KeepLanguage,
    },
    PlainAction {
        name: "hide",
        msg: || Action::Hide,
    },
];

pub struct TranslateBar {
    pub root: gtk::Box,
    label: gtk::Label,
    menu: gio::Menu,
}

impl TranslateBar {
    pub fn new(on_action: impl Fn(Action) + 'static) -> Self {
        let on_action = Rc::new(on_action);
        let label = gtk::Label::builder()
            .css_classes(["request-count"])
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        let content = gtk::Box::builder()
            .spacing(8)
            .halign(gtk::Align::Center)
            .build();
        content.append(&gtk::Image::from_icon_name("ggram-globe-symbolic"));
        content.append(&label);
        let toggle = gtk::Button::builder()
            .child(&content)
            .hexpand(true)
            .css_classes(["flat"])
            .build();
        let act = on_action.clone();
        toggle.connect_clicked(move |_| act(Action::Toggle));

        let menu = gio::Menu::new();
        let more = icon_button("ggram-more-symbolic", &gettext("Translation Options"));
        more.set_valign(gtk::Align::Fill);
        let actions = plain_actions(ACTIONS, move |action| on_action(action));
        let shown = menu.clone();
        more.connect_clicked(move |button| {
            let (x, y) = (0.0, f64::from(button.height()));
            popup_menu(
                Some(button.upcast_ref()),
                &shown,
                x,
                y,
                &|menu: &MenuParts| {
                    menu.popover
                        .insert_action_group("translation", Some(&actions));
                },
            );
        });

        let row = gtk::Box::builder()
            .css_classes(["player-bar", "player-row", "request-bar"])
            .hexpand(true)
            .build();
        row.append(&toggle);
        row.append(&more);
        let root = gtk::Box::builder()
            .css_classes(["player-slot"])
            .visible(false)
            .build();
        root.append(&row);
        Self { root, label, menu }
    }

    pub fn show(&self, offer: Option<&Offer>) {
        self.root.set_visible(offer.is_some());
        let Some(offer) = offer else {
            return;
        };
        self.label.set_label(&if offer.is_on {
            gettext("Show Original")
        } else {
            gettext("Translate to {language}").replace("{language}", &languages::name(&offer.to))
        });
        let entry = |label, action| MenuEntry {
            label,
            action,
            target: None,
        };
        let keep = gettext("Do Not Translate {language}")
            .replace("{language}", &languages::name(offer.from));
        fill_menu(
            &self.menu,
            &[
                entry(gettext("Choose Another Language"), "translation.language"),
                entry(keep, "translation.keep"),
                entry(gettext("Hide"), "translation.hide"),
            ],
        );
    }
}
