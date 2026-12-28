mod accounts;
mod appearance;
mod data;
mod debug;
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
use crate::features::language;
use crate::features::player;
use crate::features::translate;
use crate::libs::tdlib;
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
    profile: Profile,
    accounts: Accounts,
    notifications: Notifications,
    privacy: Privacy,
    data: Data,
    devices: Devices,
    folders: Folders,
    stickers: Stickers,
    sticker_page: adw::NavigationPage,
}

#[derive(Debug)]
pub enum SettingsMsg {
    Load,
    FoldersChanged,
    /// The sticker sets, or the quick reaction.
    StickersChanged,
    Accounts(Vec<AccountRow>),
    /// Out of the open section, or of the settings.
    Back,
    Toast(String),
    MessageStyleChanged,
    /// The section of the sticker sets, on top of the settings.
    OpenStickers,
    /// Another wallpaper.
    LookChanged,
    /// The unread counter counts something else.
    BadgeChanged,
}

#[derive(Debug)]
pub enum SettingsOutput {
    Quit,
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
        let stickers = Stickers::new(&root, &store, &toast);
        let sticker_page = section_page(&gettext("Stickers and Emoji"), stickers.page());
        let model = Settings {
            navigation: root.clone(),
            profile: Profile::new(store.clone(), toast.clone()),
            accounts: Accounts::new(),
            notifications: Notifications::new(&store, &root, toast.clone()),
            privacy: Privacy::new(store.clone(), root.clone(), toast.clone()),
            data: Data::new(&root, toast.clone()),
            devices: Devices::new(toast.clone()),
            folders: Folders::new(store.clone(), toast.clone()),
            stickers,
            sticker_page,
        };
        let player_bar = player::bar::bar();
        let widgets = view_output!();

        widgets.page.add(model.profile.widget());
        widgets.page.add(model.accounts.widget());

        let navigation = widgets.navigation.clone();
        let appearance = Appearance::new(&store, &navigation, &toast);
        let sections = adw::PreferencesGroup::new();
        let add_page = |icon: &str, page: adw::NavigationPage| {
            let row = section_row(icon, &page.title());
            let navigation = navigation.clone();
            row.connect_activated(move |_| navigation.push(&page));
            sections.add(&row);
        };
        let add = |icon: &str, title: String, content: adw::PreferencesPage| {
            add_page(icon, section_page(&title, &content));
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
        sections.add(&language_row());
        sections.add(&kept_languages_row());
        add_page("ggram-emoji-symbolic", model.sticker_page.clone());
        add(
            "ggram-folder-symbolic",
            gettext("Chat Folders"),
            model.folders.page().clone(),
        );
        widgets.page.add(&sections);
        widgets.page.add(&account_group());
        let output = sender.output_sender().clone();
        let version = debug::version(&widgets.navigation, move || {
            output.emit(SettingsOutput::Quit)
        });
        widgets.page.add(&version);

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
            SettingsMsg::OpenStickers => {
                let root = self.navigation.navigation_stack().item(0);
                if let Some(root) = root.and_downcast::<adw::NavigationPage>() {
                    self.navigation.replace(&[root, self.sticker_page.clone()]);
                }
            }
            SettingsMsg::StickersChanged => self.stickers.load(),
            SettingsMsg::FoldersChanged => self.folders.rebuild(),
            SettingsMsg::Accounts(rows) => self.accounts.show(rows),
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

/// The interface language.
fn language_row() -> adw::ActionRow {
    let row = section_row("ggram-globe-symbolic", &gettext("Language"));
    // A link can change it too.
    row.connect_map(|row| row.set_subtitle(&language::chosen_name()));
    row.connect_activated(|row| {
        let shown = row.downgrade();
        language::present(row, move || {
            if let Some(row) = shown.upgrade() {
                row.set_subtitle(&language::chosen_name());
            }
        });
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
