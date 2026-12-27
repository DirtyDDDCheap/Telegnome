use std::cell::RefCell;
use std::rc::Rc;

use gettextrs::{gettext, pgettext};
use relm4::adw::prelude::*;
use relm4::gtk::{self, gio};

use crate::components::badge::Badge;
use crate::components::widgets::{add_context_menu_with, popup_menu};
use crate::features::lock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Chats,
    Contacts,
    Calls,
    Settings,
}

impl Page {
    const ALL: [Page; 4] = [Page::Chats, Page::Contacts, Page::Calls, Page::Settings];

    pub fn stack_name(self) -> &'static str {
        match self {
            Page::Chats => "chats",
            Page::Contacts => "contacts",
            Page::Calls => "calls",
            Page::Settings => "chats",
        }
    }

    fn label(self) -> String {
        match self {
            Page::Chats => gettext("Chats"),
            Page::Contacts => gettext("Contacts"),
            Page::Calls => gettext("Calls"),
            Page::Settings => pgettext("Tab caption", "Settings"),
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Page::Chats => "ggram-chats-symbolic",
            Page::Contacts => "ggram-contacts-symbolic",
            Page::Calls => "ggram-calls-symbolic",
            Page::Settings => "ggram-settings-symbolic",
        }
    }

    fn filled_icon(self) -> &'static str {
        match self {
            Page::Chats => "ggram-chats-filled-symbolic",
            Page::Contacts => "ggram-contacts-filled-symbolic",
            Page::Calls => "ggram-calls-filled-symbolic",
            Page::Settings => "ggram-settings-filled-symbolic",
        }
    }
}

/// One item per page, in a group so one is always active.
pub struct PageButtons {
    pub root: gtk::Box,
    buttons: Vec<(Page, gtk::ToggleButton)>,
    /// The Chats badge: the unread total of the main list.
    unread: Option<Badge>,
    /// The names of the accounts, for the menu of Settings.
    accounts: Rc<RefCell<Vec<String>>>,
    /// Opens the menu of Settings.
    show_accounts: Rc<dyn Fn()>,
}

impl PageButtons {
    pub fn new(on_pick: impl Fn(Page) + Clone + 'static) -> Self {
        let root = gtk::Box::builder()
            // Not homogeneous: one long caption would widen all four.
            .hexpand(true)
            .css_classes(["page-buttons"])
            .build();

        let accounts = Rc::<RefCell<Vec<String>>>::default();
        let mut unread = None;
        let mut show_accounts: Rc<dyn Fn()> = Rc::new(|| ());
        let mut buttons: Vec<(Page, gtk::ToggleButton)> = Vec::with_capacity(Page::ALL.len());
        for page in Page::ALL {
            let (button, badge) = page_tab(page);
            if page == Page::Chats {
                unread = Some(badge);
            }
            if page == Page::Settings {
                show_accounts = add_settings_menu(&button, accounts.clone());
            }
            button.set_group(buttons.first().map(|(_, first)| first));
            button.update_property(&[gtk::accessible::Property::Label(&page.label())]);

            let pick = on_pick.clone();
            button.connect_toggled(move |button| {
                if button.is_active() {
                    pick(page);
                }
            });

            root.append(&button);
            buttons.push((page, button));
        }

        let nav = Self {
            root,
            buttons,
            unread,
            accounts,
            show_accounts,
        };
        nav.show(Page::Chats);
        nav
    }

    pub fn show(&self, page: Page) {
        for (candidate, button) in &self.buttons {
            button.set_active(*candidate == page);
        }
    }

    pub fn set_accounts(&self, names: Vec<String>) {
        self.accounts.replace(names);
    }

    pub fn show_accounts(&self) {
        (self.show_accounts)();
    }

    pub fn set_unread(&self, count: i32) {
        if let Some(badge) = &self.unread {
            badge.set_count(count);
        }
    }
}

/// The accounts and the lock, on a right click as in Telegram for macOS.
fn add_settings_menu(
    button: &gtk::ToggleButton,
    accounts: Rc<RefCell<Vec<String>>>,
) -> Rc<dyn Fn()> {
    let menu = gio::Menu::new();
    let shown = menu.clone();
    let fill = move || {
        menu.remove_all();
        for (position, name) in accounts.borrow().iter().enumerate() {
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
        if lock::is_set() {
            menu.append(Some(&gettext("Lock Telegnome")), Some("win.lock"));
        }
    };
    let fill = Rc::new(fill);
    let refill = fill.clone();
    let _ = add_context_menu_with(button, &shown, move |_, _| refill(), |_| {});
    let button = button.downgrade();
    Rc::new(move || {
        if let Some(button) = button.upgrade() {
            fill();
            popup_menu(Some(button.upcast_ref()), &shown, 0.0, 0.0, &|_| {});
        }
    })
}

/// A tab: an icon in a 56 × 30 box with the caption under it. The badge sits on its corner.
fn page_tab(page: Page) -> (gtk::ToggleButton, Badge) {
    let pill = gtk::Box::builder()
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .css_classes(["page-tab-pill"])
        .build();
    pill.set_size_request(56, 30);
    // Room in the overlay's corner for the badge to overlap the pill's corner.
    pill.set_margin_top(6);
    pill.set_margin_start(3);
    pill.set_margin_end(3);
    // The outline while the page is away, the filled glyph while it is the active one.
    let icons = gtk::Stack::builder()
        .transition_type(gtk::StackTransitionType::None)
        .hexpand(true)
        .build();
    for (name, icon) in [("outline", page.icon()), ("filled", page.filled_icon())] {
        icons.add_named(
            &gtk::Image::builder().icon_name(icon).pixel_size(22).build(),
            Some(name),
        );
    }
    pill.append(&icons);

    let badge = Badge::default();
    badge.add_css_class("page-tab-badge");
    badge.set_halign(gtk::Align::End);
    badge.set_valign(gtk::Align::Start);
    badge.set_visible(false);
    let pill_overlay = gtk::Overlay::builder()
        .child(&pill)
        .halign(gtk::Align::Center)
        .build();
    pill_overlay.add_overlay(&badge);

    let caption = gtk::Label::builder()
        .label(page.label())
        .css_classes(["page-tab-caption"])
        .halign(gtk::Align::Center)
        .build();
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(2)
        .build();
    content.append(&pill_overlay);
    content.append(&caption);

    let button = gtk::ToggleButton::builder()
        .child(&content)
        .tooltip_text(page.label())
        .css_classes(["flat", "page-tab"])
        .hexpand(true)
        .valign(gtk::Align::Center)
        .build();
    button.connect_toggled(move |button| {
        icons.set_visible_child_name(if button.is_active() {
            "filled"
        } else {
            "outline"
        });
    });
    (button, badge)
}
