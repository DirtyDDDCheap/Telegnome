//! The menu that leads to everything beside the chats. Every page of the sidebar has its button.

use std::cell::RefCell;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::{self, gio, glib};

use super::archive;
use crate::components::widgets::popup_menu;
use crate::features::lock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Chats,
    Contacts,
    Calls,
    Settings,
}

impl Page {
    pub fn stack_name(self) -> &'static str {
        match self {
            Page::Contacts => "contacts",
            Page::Calls => "calls",
            Page::Chats | Page::Settings => "chats",
        }
    }
}

pub struct MainMenu {
    accounts: Rc<RefCell<Vec<String>>>,
    buttons: RefCell<Vec<glib::WeakRef<gtk::MenuButton>>>,
}

impl MainMenu {
    pub fn new() -> Self {
        Self {
            accounts: Rc::default(),
            buttons: RefCell::default(),
        }
    }

    pub fn button(&self) -> gtk::MenuButton {
        let button = gtk::MenuButton::builder()
            // Our own: themes like Fluent draw open-menu-symbolic as three dots.
            .icon_name("ggram-menu-symbolic")
            .tooltip_text(gettext("Main Menu"))
            // Square: the header is taller than its buttons.
            .valign(gtk::Align::Center)
            .primary(true)
            .menu_model(&main_menu(&self.accounts.borrow()))
            .build();
        button.update_property(&[gtk::accessible::Property::Label(&gettext("Main Menu"))]);
        let accounts = self.accounts.clone();
        button.set_create_popup_func(move |button| {
            // It also runs as the menu closes, when a picked item is still needed.
            if button.is_active() {
                button.set_menu_model(Some(&main_menu(&accounts.borrow())));
            }
        });
        self.buttons.borrow_mut().push(button.downgrade());
        button
    }

    pub fn set_accounts(&self, names: Vec<String>) {
        self.accounts.replace(names);
    }

    pub fn show_accounts(&self) {
        let buttons = self.buttons.borrow();
        let mut buttons = buttons.iter().filter_map(glib::WeakRef::upgrade);
        let Some(button) = buttons.find(WidgetExt::is_mapped) else {
            return;
        };
        let menu = accounts_menu(&self.accounts.borrow());
        if lock::is_set() {
            menu.append(Some(&gettext("Lock Telegnome")), Some("win.lock"));
        }
        let below = f64::from(button.height());
        popup_menu(Some(button.upcast_ref()), &menu, 0.0, below, &|_| {});
    }
}

fn main_menu(accounts: &[String]) -> gio::Menu {
    let section = |entries: &[(String, &str)]| {
        let section = gio::Menu::new();
        for (label, action) in entries {
            section.append(Some(label), Some(action));
        }
        section
    };
    let menu = gio::Menu::new();
    menu.append_section(
        None,
        &section(&[
            (gettext("Chats"), "win.chats"),
            (gettext("Contacts"), "win.contacts"),
            (gettext("Calls"), "win.calls"),
            (gettext("Settings"), "win.settings"),
        ]),
    );

    let chats = section(&[
        (gettext("New Group"), "win.new-group"),
        (gettext("New Channel"), "win.new-channel"),
    ]);
    if archive::is_hidden() {
        chats.append(Some(&gettext("Archived Chats")), Some(archive::OPEN));
        chats.append(
            Some(&gettext("Show Archive in Chat List")),
            Some(archive::KEEP_IN_LIST),
        );
    }
    menu.append_section(None, &chats);

    let account = gio::Menu::new();
    account.append_submenu(Some(&gettext("Accounts")), &accounts_menu(accounts));
    if lock::is_set() {
        account.append(Some(&gettext("Lock Telegnome")), Some("win.lock"));
    }
    menu.append_section(None, &account);

    menu.append_section(
        None,
        &section(&[
            (gettext("Keyboard Shortcuts"), "win.shortcuts"),
            (gettext("About Telegnome"), "win.about"),
            (gettext("Log Out"), "win.log-out"),
        ]),
    );
    menu
}

fn accounts_menu(names: &[String]) -> gio::Menu {
    let menu = gio::Menu::new();
    for (position, name) in names.iter().enumerate() {
        let label = if name.is_empty() {
            gettext("Not logged in")
        } else {
            name.clone()
        };
        let item = gio::MenuItem::new(Some(&label), None);
        let target = (position as u32).to_variant();
        item.set_action_and_target_value(Some("win.account"), Some(&target));
        menu.append_item(&item);
    }
    menu.append(Some(&gettext("Add Account")), Some("win.add-account"));
    menu
}
