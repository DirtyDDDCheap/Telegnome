mod accounts;
mod appearance;
mod data;
mod devices;
mod folders;
mod general;
mod notifications;
mod privacy;
mod profile;
mod stickers;

use std::cell::RefCell;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::{ComponentParts, ComponentSender, Sender, SimpleComponent, adw, gtk};

use crate::components::widgets::{icon_button, sidebar_button};
use crate::features::player;
use crate::features::translate;
use crate::libs::tdlib;
use crate::modules::preferences::{self, Language};
use crate::modules::store::SharedStore;
use accounts::Accounts;
use appearance::Appearance;
use data::Data;
use devices::Devices;
use folders::Folders;
use notifications::Notifications;
use privacy::Privacy;
use profile::Profile;
use stickers::Stickers;

pub use accounts::{AccountRow, LIMIT as ACCOUNT_LIMIT};
pub use appearance::{apply as apply_appearance, follow_system_accent};
pub use notifications::present_for_chat;

pub struct Settings {
    navigation: adw::NavigationView,
    is_collapsed: bool,
    profile: Profile,
    accounts: Accounts,
    notifications: Notifications,
    privacy: Privacy,
    data: Data,
    devices: Devices,
    folders: Folders,
    stickers: Stickers,
}

#[derive(Debug)]
pub enum SettingsMsg {
    Load,
    FoldersChanged,
    /// The sticker sets, or the quick reaction.
    StickersChanged,
    Accounts(Vec<AccountRow>),
    SetCollapsed(bool),
    /// Out of the open section, or of the settings.
    Back,
    Toast(String),
    MessageStyleChanged,
    /// Another wallpaper.
    LookChanged,
    /// The unread counter counts something else.
    BadgeChanged,
}

#[derive(Debug)]
pub enum SettingsOutput {
    Back,
    Toast(String),
    /// Bubbles were switched on or off.
    MessageStyleChanged,
    /// Another wallpaper.
    LookChanged,
    BadgeChanged,
}

#[relm4::component(pub)]
impl SimpleComponent for Settings {
    type Init = SharedStore;
    type Input = SettingsMsg;
    type Output = SettingsOutput;

    view! {
        // The design's single page; each section below the appearance card opens as its own page.
        #[name = "navigation"]
        adw::NavigationView {
            add = &adw::NavigationPage {
                set_title: &gettext("Settings"),

                #[wrap(Some)]
                set_child = &adw::ToolbarView {
                    add_css_class: "page-pane",
                    add_top_bar = &adw::HeaderBar {
                        pack_start = &sidebar_button(false),
                        pack_start = &gtk::Button {
                            set_icon_name: "ggram-back-symbolic",
                            add_css_class: "flat",
                            set_tooltip_text: Some(&gettext("Back")),
                            update_property: &[gtk::accessible::Property::Label(&gettext("Back"))],
                            #[watch]
                            set_visible: model.is_collapsed,
                            connect_clicked[sender] => move |_| {
                                let _ = sender.output(SettingsOutput::Back);
                            },
                        },
                    },

                    add_top_bar: &player_bar,

                    #[wrap(Some)]
                    #[name = "page"]
                    set_content = &adw::PreferencesPage {
                        add_css_class: "settings-page",
                    },
                },
            },
        }
    }

    fn init(
        store: SharedStore,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let toast = sender.input_sender().clone();
        let model = Settings {
            navigation: root.clone(),
            is_collapsed: false,
            profile: Profile::new(store.clone(), toast.clone()),
            accounts: Accounts::new(),
            notifications: Notifications::new(&store, &root, toast.clone()),
            privacy: Privacy::new(store.clone(), root.clone(), toast.clone()),
            data: Data::new(&root, toast.clone()),
            devices: Devices::new(toast.clone()),
            folders: Folders::new(store.clone(), toast.clone()),
            stickers: Stickers::new(&root, &store, &toast),
        };
        let player_bar = player::bar::bar();
        let widgets = view_output!();

        widgets.page.add(model.profile.widget());
        widgets.page.add(model.accounts.widget());

        let navigation = widgets.navigation.clone();
        let appearance = Appearance::new(&store, &navigation, &toast);
        let sections = adw::PreferencesGroup::new();
        let add = |icon: &str, title: String, content: adw::PreferencesPage| {
            let page = section_page(&title, &content);
            let row = section_row(icon, &title);
            let navigation = navigation.clone();
            row.connect_activated(move |_| navigation.push(&page));
            sections.add(&row);
        };
        // The order of Telegram for macOS.
        for (icon, title, content) in [
            (
                "ggram-settings-symbolic",
                gettext("General"),
                general::page(&navigation),
            ),
            (
                "ggram-bell-symbolic",
                gettext("Notifications and Sounds"),
                model.notifications.page().clone(),
            ),
            (
                "ggram-lock-symbolic",
                gettext("Privacy"),
                model.privacy.page().clone(),
            ),
            (
                "ggram-storage-symbolic",
                gettext("Data and Storage"),
                model.data.page().clone(),
            ),
            (
                "ggram-device-symbolic",
                gettext("Devices"),
                section_content(model.devices.widget()),
            ),
            (
                "ggram-palette-symbolic",
                gettext("Appearance"),
                appearance.page().clone(),
            ),
        ] {
            add(icon, title, content);
        }
        sections.add(&language_row(&toast));
        sections.add(&kept_languages_row());
        for (icon, title, content) in [
            (
                "ggram-emoji-symbolic",
                gettext("Stickers and Emoji"),
                model.stickers.page().clone(),
            ),
            (
                "ggram-folder-symbolic",
                gettext("Chat Folders"),
                model.folders.page().clone(),
            ),
        ] {
            add(icon, title, content);
        }
        widgets.page.add(&sections);
        widgets.page.add(&account_group());

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: SettingsMsg, sender: ComponentSender<Self>) {
        match msg {
            SettingsMsg::Load => {
                self.profile.load();
                self.notifications.load();
                self.privacy.load();
                self.data.load();
                self.devices.load();
                self.folders.load();
                self.stickers.load();
            }
            SettingsMsg::Back => {
                if !self.navigation.pop() {
                    let _ = sender.output(SettingsOutput::Back);
                }
            }
            SettingsMsg::StickersChanged => self.stickers.load(),
            SettingsMsg::FoldersChanged => self.folders.rebuild(),
            SettingsMsg::Accounts(rows) => self.accounts.show(rows),
            SettingsMsg::SetCollapsed(is_collapsed) => self.is_collapsed = is_collapsed,
            SettingsMsg::Toast(text) => {
                let _ = sender.output(SettingsOutput::Toast(text));
            }
            SettingsMsg::BadgeChanged => {
                let _ = sender.output(SettingsOutput::BadgeChanged);
            }
            SettingsMsg::LookChanged => {
                let _ = sender.output(SettingsOutput::LookChanged);
            }
            SettingsMsg::MessageStyleChanged => {
                let _ = sender.output(SettingsOutput::MessageStyleChanged);
            }
        }
    }
}

/// A group whose rows come from the last load: `replace` swaps them and keeps the others.
#[derive(Clone)]
struct RowGroup {
    group: adw::PreferencesGroup,
    shown: Rc<RefCell<Vec<gtk::Widget>>>,
}

impl RowGroup {
    fn new(title: &str) -> Self {
        Self {
            group: adw::PreferencesGroup::builder().title(title).build(),
            shown: Rc::default(),
        }
    }

    fn widget(&self) -> &adw::PreferencesGroup {
        &self.group
    }

    fn replace(&self, rows: Vec<gtk::Widget>) {
        let previous = std::mem::take(&mut *self.shown.borrow_mut());
        for row in &previous {
            self.group.remove(row);
        }
        for row in &rows {
            self.group.add(row);
        }
        *self.shown.borrow_mut() = rows;
    }
}

/// A section with a single group: its page shows the title.
fn section_content(group: &adw::PreferencesGroup) -> adw::PreferencesPage {
    group.set_title("");
    let content = adw::PreferencesPage::new();
    content.add(group);
    content
}

/// A section's own page: the back button returns to the main settings page.
fn section_page(title: &str, content: &adw::PreferencesPage) -> adw::NavigationPage {
    let view = adw::ToolbarView::new();
    view.add_css_class("page-pane");
    // The same Back button as in chats and profiles.
    let header = adw::HeaderBar::builder().show_back_button(false).build();
    let back = icon_button("ggram-back-symbolic", &gettext("Back"));
    back.set_action_name(Some("navigation.pop"));
    header.pack_start(&sidebar_button(false));
    header.pack_start(&back);
    view.add_top_bar(&header);
    view.add_top_bar(&player::bar::bar());
    view.set_content(Some(content));
    adw::NavigationPage::new(&view, title)
}

/// A design row of the sections card: its icon and a chevron.
fn section_row(icon: &str, title: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(title)
        .activatable(true)
        .build();
    row.add_prefix(&section_icon(icon));
    row.add_suffix(&gtk::Image::from_icon_name("ggram-forward-arrow-symbolic"));
    row
}

/// Opens a page; its subtitle is what is chosen there.
fn opening_row(title: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(title)
        .activatable(true)
        .css_classes(["property-row"])
        .build();
    row.add_suffix(&gtk::Image::from_icon_name("ggram-forward-arrow-symbolic"));
    row
}

/// An accent glyph in a tinted square.
fn section_icon(icon: &str) -> gtk::Box {
    let glyph = gtk::Image::builder()
        .icon_name(icon)
        .pixel_size(16)
        .hexpand(true)
        .build();
    let square = gtk::Box::builder()
        .css_classes(["section-icon"])
        .valign(gtk::Align::Center)
        .hexpand(false)
        .build();
    square.set_size_request(32, 32);
    square.append(&glyph);
    square
}

/// The interface language. The catalog is loaded at startup, so a change takes effect on the
/// next launch.
fn language_row(toast: &Sender<SettingsMsg>) -> adw::ComboRow {
    let current = preferences::load().language;
    let labels = Language::ALL.map(Language::label);
    let items: Vec<&str> = labels.iter().map(String::as_str).collect();
    let row = adw::ComboRow::builder()
        .title(gettext("Language"))
        .model(&gtk::StringList::new(&items))
        .selected(
            Language::ALL
                .iter()
                .position(|l| *l == current)
                .unwrap_or_default() as u32,
        )
        .build();
    row.add_prefix(&section_icon("ggram-globe-symbolic"));
    let toast = toast.clone();
    row.connect_selected_notify(move |row| {
        let Some(&language) = Language::ALL.get(row.selected() as usize) else {
            return;
        };
        preferences::update(|preferences| preferences.language = language);
        toast.emit(SettingsMsg::Toast(gettext("Restart to apply")));
    });

    row
}

/// Chats in these languages are never offered to be translated.
fn kept_languages_row() -> adw::ActionRow {
    let row = section_row("insert-text-symbolic", &gettext("Do Not Translate"));
    // The bar above a chat adds languages too.
    row.connect_map(|row| row.set_subtitle(&translate::kept_names()));
    row.connect_activated(|row| {
        let shown = row.downgrade();
        translate::choice::pick_kept(row, move || {
            if let Some(row) = shown.upgrade() {
                row.set_subtitle(&translate::kept_names());
            }
        });
    });
    row
}

fn account_group() -> adw::PreferencesGroup {
    let row = adw::ActionRow::builder()
        .title(gettext("Log Out"))
        .activatable(true)
        .build();
    row.add_css_class("error");
    row.connect_activated(|row| {
        let _ = row.activate_action("win.log-out", None);
    });

    let group = adw::PreferencesGroup::new();
    group.add(&row);
    group
}

fn toast_error(toast: &Sender<SettingsMsg>, error: &tdlib::TdError) {
    toast.emit(SettingsMsg::Toast(error.to_string()));
}
