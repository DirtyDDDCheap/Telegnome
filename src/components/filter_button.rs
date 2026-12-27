//! A search filter: an icon that opens the choices, and the choice beside it once there is one.

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk;

use crate::components::widgets::icon_button;

#[derive(Clone)]
pub struct FilterButton {
    pub root: gtk::Box,
    menu: gtk::MenuButton,
    choice: gtk::Label,
    clear: gtk::Button,
}

impl FilterButton {
    pub fn new(
        icon: &str,
        name: &str,
        popover: &gtk::Popover,
        on_clear: impl Fn() + 'static,
    ) -> Self {
        let choice = gtk::Label::builder()
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(18)
            .visible(false)
            .build();
        let content = gtk::Box::builder()
            .spacing(6)
            .halign(gtk::Align::Center)
            .build();
        content.append(&gtk::Image::from_icon_name(icon));
        content.append(&choice);
        let menu = gtk::MenuButton::builder()
            .child(&content)
            .popover(popover)
            .tooltip_text(name)
            .css_classes(["flat"])
            .build();
        menu.update_property(&[gtk::accessible::Property::Label(name)]);

        let clear = icon_button("ggram-close-symbolic", &gettext("Clear"));
        clear.set_visible(false);
        clear.connect_clicked(move |_| on_clear());

        let root = gtk::Box::builder()
            .css_classes(["filter-button"])
            .valign(gtk::Align::Center)
            .build();
        root.append(&menu);
        root.append(&clear);
        Self {
            root,
            menu,
            choice,
            clear,
        }
    }

    pub fn show(&self, choice: Option<&str>) {
        self.choice.set_label(choice.unwrap_or_default());
        self.choice.set_visible(choice.is_some());
        self.clear.set_visible(choice.is_some());
        if choice.is_some() {
            self.root.add_css_class("chosen");
        } else {
            self.root.remove_css_class("chosen");
        }
    }

    pub fn open(&self) {
        self.menu.popup();
    }

    pub fn close(&self) {
        self.menu.popdown();
    }
}
