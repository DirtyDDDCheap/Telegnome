mod block;
mod chat_rows;
pub mod edit;
mod rows;
mod shared_media;

use std::rc::Rc;

use gettextrs::{gettext, pgettext};
use relm4::adw::prelude::*;
use relm4::gtk::{gdk, gio, glib};
use relm4::{
    Component, ComponentController, ComponentParts, ComponentSender, Controller, RelmWidgetExt,
    adw, gtk,
};

use crate::components::avatar;
use crate::components::chat_tile::{IdentityBadge, avatar_text};
use crate::components::custom_emoji;
use crate::components::widgets::{close_only_layout, sidebar_button};
use crate::features::media::animation::set_resting;
use crate::features::media::photos;
use crate::features::members;
use crate::features::picker::set_dialog;
use crate::features::player;
use crate::features::statistics;
use crate::libs::tdlib::fire;
use crate::modules::chats;
use crate::modules::identity::Identity;
use crate::modules::store::{self, SharedStore};
use tdlib_rs::enums::MessageSender;

use block::Action;
use shared_media::{SharedMedia, SharedMediaMsg, SharedMediaOutput};

/// As wide as the pages of the settings.
const CONTENT_WIDTH: i32 = 600;

/// A profile takes the place of the chat it was opened from.
pub struct Profile {
    store: SharedStore,
    chat_id: Option<i64>,
    title: String,
    subtitle: String,
    avatar: Option<gdk::Texture>,
    face: adw::Avatar,
    is_muted: bool,
    can_search: bool,
    has_photo: bool,
    can_edit: bool,
    has_statistics: bool,
    block: Option<Action>,
    badge: IdentityBadge,
    identity: Option<Identity>,
    shared: Controller<SharedMedia>,
}

#[derive(Debug)]
pub enum ProfileMsg {
    Open {
        chat_id: i64,
        /// The profile is of the chat below it, so its messages can be searched.
        can_search: bool,
    },
    Close,
    /// Title, status, mute or photo of the chat changed in the store.
    ChatChanged,
    /// The window shows one pane at a time.
    SetCollapsed(bool),
    ToggleMute,
    Message,
    Search,
    Hide,
    ShowEmojiSet,
    ShowPhotos,
    Block,
    Edit,
    ShowStatistics,
    /// The bio, description or username was changed here.
    Edited,
    Link(String),
    /// A member of the group.
    Person(i64),
    Chat(i64),
    Toast(String),
}

#[derive(Debug)]
pub enum ProfileOutput {
    Message,
    Search,
    /// The back button.
    Hide,
    /// A link in the bio or description.
    Link(String),
    Person(MessageSender),
    /// A group in common.
    Chat(i64),
    /// A post that was forwarded.
    OpenMessage {
        chat_id: i64,
        message_id: i64,
    },
    /// Its chats show in the sidebar.
    Community(i64),
    Toast(String),
}

#[relm4::component(pub)]
impl Component for Profile {
    type Init = SharedStore;
    type Input = ProfileMsg;
    type Output = ProfileOutput;
    type CommandOutput = ();

    view! {
        adw::ToolbarView {
            add_css_class: "profile-page",
            add_css_class: "page-pane",

            #[name = "header"]
            add_top_bar = &adw::HeaderBar {
                pack_start = &sidebar_button(false),
                pack_start = &gtk::Button {
                    set_icon_name: "ggram-back-symbolic",
                    set_tooltip_text: Some(&gettext("Back")),
                    update_property: &[gtk::accessible::Property::Label(&gettext("Back"))],
                    connect_clicked => ProfileMsg::Hide,
                },

                pack_end = &gtk::Button {
                    set_icon_name: "ggram-edit-symbolic",
                    set_tooltip_text: Some(&gettext("Edit")),
                    update_property: &[gtk::accessible::Property::Label(&gettext("Edit"))],
                    #[watch]
                    set_visible: model.can_edit,
                    connect_clicked => ProfileMsg::Edit,
                },

                #[wrap(Some)]
                set_title_widget = &gtk::Label {
                    add_css_class: "heading",
                    set_label: &gettext("Profile"),
                },
            },
            add_top_bar: &player_bar,

            #[wrap(Some)]
            #[name = "toasts"]
            set_content = &adw::ToastOverlay {
                // The information is always shown in full, the shared media take the rest of
                // the height. The page scrolls only when that would be too little.
                #[wrap(Some)]
                set_child = &gtk::ScrolledWindow {
                set_hscrollbar_policy: gtk::PolicyType::Never,

                #[wrap(Some)]
                set_child = &adw::Clamp {
                set_maximum_size: CONTENT_WIDTH,

                #[wrap(Some)]
                set_child = &gtk::Box {
                    set_orientation: gtk::Orientation::Vertical,

                        gtk::Box {
                            set_orientation: gtk::Orientation::Vertical,
                            set_spacing: 12,
                            set_margin_top: 16,
                            set_margin_bottom: 8,
                            set_margin_start: 12,
                            set_margin_end: 12,

                            #[local_ref]
                            photo -> gtk::Button {
                                connect_clicked => ProfileMsg::ShowPhotos,
                            },

                            gtk::Box {
                                set_halign: gtk::Align::Center,

                                gtk::Label {
                                    add_css_class: "title-2",
                                    set_wrap: true,
                                    set_justify: gtk::Justification::Center,
                                    #[watch]
                                    set_label: &model.title,
                                },

                                // Opens the set that the emoji beside the name is from.
                                gtk::Button {
                                    add_css_class: "flat",
                                    add_css_class: "profile-badge",
                                    set_valign: gtk::Align::Center,
                                    set_child: Some(&model.badge.root),
                                    #[watch]
                                    set_visible: model.identity.is_some(),
                                    #[watch]
                                    set_can_target: model.emoji_id().is_some(),
                                    #[watch]
                                    set_focusable: model.emoji_id().is_some(),
                                    set_tooltip_text: Some(&gettext("Emoji Status")),
                                    update_property: &[gtk::accessible::Property::Label(&gettext("Emoji Status"))],
                                    connect_clicked => ProfileMsg::ShowEmojiSet,
                                },
                            },

                            gtk::Label {
                                add_css_class: "dim-label",
                                #[watch]
                                set_label: &model.subtitle,
                            },

                            gtk::Box {
                                set_spacing: 8,
                                set_homogeneous: true,
                                set_margin_top: 4,

                                gtk::Button {
                                    add_css_class: "stacked-action",
                                    connect_clicked => ProfileMsg::Message,

                                    #[wrap(Some)]
                                    set_child = &gtk::Box {
                                            set_orientation: gtk::Orientation::Vertical,
                                            set_spacing: 4,

                                            gtk::Image {
                                                set_icon_name: Some("ggram-compose-symbolic"),
                                            },

                                            gtk::Label {
                                                set_ellipsize: gtk::pango::EllipsizeMode::End,
                                                set_label: &gettext("Message"),
                                            },
                                        },
                                },

                                gtk::Button {
                                    add_css_class: "stacked-action",
                                    connect_clicked => ProfileMsg::ToggleMute,

                                    #[wrap(Some)]
                                    set_child = &gtk::Box {
                                            set_orientation: gtk::Orientation::Vertical,
                                            set_spacing: 4,

                                            gtk::Image {
                                                #[watch]
                                                set_icon_name: Some(model.mute_icon()),
                                            },

                                            gtk::Label {
                                                set_ellipsize: gtk::pango::EllipsizeMode::End,
                                                #[watch]
                                                set_label: &model.mute_label(),
                                            },
                                        },
                                },

                                gtk::Button {
                                    #[watch]
                                    set_visible: model.can_search,
                                    add_css_class: "stacked-action",
                                    connect_clicked => ProfileMsg::Search,

                                    #[wrap(Some)]
                                    set_child = &gtk::Box {
                                            set_orientation: gtk::Orientation::Vertical,
                                            set_spacing: 4,

                                            gtk::Image {
                                                set_icon_name: Some("ggram-search-symbolic"),
                                            },

                                            gtk::Label {
                                                set_ellipsize: gtk::pango::EllipsizeMode::End,
                                                set_label: &gettext("Search"),
                                            },
                                        },
                                },

                                gtk::Button {
                                    #[watch]
                                    set_visible: model.has_statistics,
                                    add_css_class: "stacked-action",
                                    connect_clicked => ProfileMsg::ShowStatistics,

                                    #[wrap(Some)]
                                    set_child = &gtk::Box {
                                            set_orientation: gtk::Orientation::Vertical,
                                            set_spacing: 4,

                                            gtk::Image {
                                                set_icon_name: Some("ggram-poll-symbolic"),
                                            },

                                            gtk::Label {
                                                set_ellipsize: gtk::pango::EllipsizeMode::End,
                                                set_label: &gettext("Statistics"),
                                            },
                                        },
                                },
                            },

                            #[local_ref]
                            info -> gtk::Box {
                                set_orientation: gtk::Orientation::Vertical,
                                set_spacing: 12,
                            },

                            adw::PreferencesGroup {
                                #[watch]
                                set_visible: model.block.is_some(),

                                adw::ButtonRow {
                                    #[watch]
                                    set_title: &model.block.map(Action::label).unwrap_or_default(),
                                    #[watch]
                                    set_class_active: (
                                        "destructive-action",
                                        model.block.is_some_and(Action::is_blocking),
                                    ),
                                    connect_activated => ProfileMsg::Block,
                                },
                            },
                        },

                    append: model.shared.widget(),
                },
                },
                },
            },
        }
    }

    fn init(
        store: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let shared =
            SharedMedia::builder()
                .launch(store.clone())
                .forward(sender.input_sender(), |output| match output {
                    SharedMediaOutput::Person(id) => ProfileMsg::Person(id),
                    SharedMediaOutput::Chat(id) => ProfileMsg::Chat(id),
                    SharedMediaOutput::Toast(text) => ProfileMsg::Toast(text),
                });
        let info = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let face = adw::Avatar::builder().size(96).show_initials(true).build();
        let photo = avatar::photo_button(&face);
        let badge = IdentityBadge::new();
        set_resting(&badge.root, false);

        let model = Profile {
            store,
            face,
            badge,
            identity: None,
            chat_id: None,
            title: String::new(),
            subtitle: String::new(),
            avatar: None,
            has_photo: false,
            can_edit: false,
            has_statistics: false,
            block: None,
            is_muted: false,
            can_search: false,
            shared,
        };
        let player_bar = player::bar::bar();
        let widgets = view_output!();

        let link = gio::SimpleAction::new("link", Some(glib::VariantTy::STRING));
        link.connect_activate(move |_, uri| {
            if let Some(uri) = uri.and_then(|uri| uri.get::<String>()) {
                sender.input(ProfileMsg::Link(uri));
            }
        });
        let actions = gio::SimpleActionGroup::new();
        actions.add_action(&link);
        root.insert_action_group("profile", Some(&actions));

        ComponentParts { model, widgets }
    }

    fn update_with_view(
        &mut self,
        widgets: &mut Self::Widgets,
        msg: ProfileMsg,
        sender: ComponentSender<Self>,
        root: &Self::Root,
    ) {
        match msg {
            ProfileMsg::Open {
                chat_id,
                can_search,
            } => {
                self.chat_id = Some(chat_id);
                self.can_search = can_search;
                self.refresh(&sender);
                self.show_details(&widgets.info, &widgets.toasts, &sender);
                self.shared.emit(SharedMediaMsg::Open(chat_id));
            }
            ProfileMsg::Close => {
                self.chat_id = None;
                self.title.clear();
                self.subtitle.clear();
                self.avatar = None;
                self.shared.emit(SharedMediaMsg::Close);
                clear_box(&widgets.info);
            }
            ProfileMsg::ChatChanged => self.refresh(&sender),
            ProfileMsg::SetCollapsed(is_collapsed) => {
                let layout = is_collapsed.then(close_only_layout).flatten();
                widgets.header.set_decoration_layout(layout.as_deref());
            }
            ProfileMsg::Link(uri) => {
                let _ = sender.output(ProfileOutput::Link(uri));
            }
            ProfileMsg::Chat(id) => {
                let _ = sender.output(ProfileOutput::Chat(id));
            }
            ProfileMsg::Person(id) => {
                let _ = sender.output(ProfileOutput::Person(members::sender_of(id)));
            }
            ProfileMsg::ToggleMute => self.toggle_mute(),
            ProfileMsg::Message => {
                let _ = sender.output(ProfileOutput::Message);
            }
            ProfileMsg::Search => {
                let _ = sender.output(ProfileOutput::Search);
            }
            ProfileMsg::Hide => {
                let _ = sender.output(ProfileOutput::Hide);
            }
            ProfileMsg::ShowPhotos => self.show_photos(&widgets.photo, &sender),
            ProfileMsg::Block => {
                if let (Some(chat_id), Some(action)) = (self.chat_id, self.block) {
                    action.run(chat_id, &self.title, root, &sender);
                }
            }
            ProfileMsg::Edit => {
                if let Some(chat_id) = self.chat_id {
                    let saved = sender.clone();
                    let on_saved = move || saved.input(ProfileMsg::Edited);
                    let sender = sender.clone();
                    let on_person = move |id| sender.input(ProfileMsg::Person(id));
                    edit::present(root, &self.store, chat_id, on_saved, on_person);
                }
            }
            ProfileMsg::ShowStatistics => {
                if let Some(chat_id) = self.chat_id {
                    let (person, output) = (sender.clone(), sender.output_sender().clone());
                    let leave = statistics::Leave {
                        to_person: Box::new(move |id| person.input(ProfileMsg::Person(id))),
                        to_message: Box::new(move |chat_id, message_id| {
                            output.emit(ProfileOutput::OpenMessage {
                                chat_id,
                                message_id,
                            });
                        }),
                    };
                    statistics::present(root, &self.store, chat_id, leave);
                }
            }
            ProfileMsg::Edited => {
                self.refresh(&sender);
                self.show_details(&widgets.info, &widgets.toasts, &sender);
            }
            ProfileMsg::ShowEmojiSet => self.show_emoji_set(root, &sender),
            ProfileMsg::Toast(text) => {
                let _ = sender.output(ProfileOutput::Toast(text));
            }
        }

        self.face.set_text(Some(&avatar_text(&self.title)));
        self.face.set_custom_image(self.avatar.as_ref());
        avatar::set_has_photo(&widgets.photo, self.has_photo);
        self.update_view(widgets, sender);
    }
}

impl Profile {
    fn refresh(&mut self, sender: &ComponentSender<Self>) {
        let store = self.store.borrow();
        let Some(chat) = self.chat_id.and_then(|id| store.chats.get(&id)) else {
            return;
        };

        self.title = store.display_title(chat);
        self.subtitle = store.chat_subtitle(chat);
        self.is_muted = store.is_muted(chat);
        self.has_photo = chat.photo.is_some();
        self.can_edit = store.can_edit_info(chat) || members::manage::is_manager(&store, chat.id);
        self.has_statistics = store.has_statistics(chat);
        self.block = Action::of(&store, chat);
        self.identity = store.identity(chat, false);
        self.badge.set(self.identity);
        let sender = sender.clone();
        self.avatar = store::chat_photo(chat)
            .and_then(|file| avatar::get(file, move || sender.input(ProfileMsg::ChatChanged)));
    }

    /// The username and phone of a private chat, then the bio or description; rebuilt on open.
    fn show_details(
        &self,
        info: &gtk::Box,
        toasts: &adw::ToastOverlay,
        sender: &ComponentSender<Self>,
    ) {
        clear_box(info);
        let store = self.store.borrow();
        let Some(chat) = self.chat_id.and_then(|id| store.chats.get(&id)) else {
            return;
        };

        let group = adw::PreferencesGroup::builder().visible(false).build();
        group
            .bind_property("visible", info, "visible")
            .sync_create()
            .build();
        for (label, value) in store.profile_details(chat) {
            rows::add(&group, &rows::detail_row(label, &value, toasts));
        }
        rows::add_location_access(&group, chat, &store);
        rows::add_about(&group, chat, toasts);
        let sender = sender.clone();
        rows::add_community(&group, chat, &self.store, move |id| {
            let _ = sender.output(ProfileOutput::Community(id));
        });
        info.append(&group);
    }

    fn show_photos(&self, button: &gtk::Button, sender: &ComponentSender<Self>) {
        let store = self.store.borrow();
        let Some(chat) = self.chat_id.and_then(|id| store.chats.get(&id)) else {
            return;
        };
        let owner = photos::Owner::of(chat, store.is_saved_messages(chat));
        let sender = sender.clone();
        photos::present(button, owner, move |error| {
            sender.input(ProfileMsg::Toast(error.to_string()));
        });
    }

    fn toggle_mute(&self) {
        let store = self.store.borrow();
        let Some(chat) = self.chat_id.and_then(|id| store.chats.get(&id)) else {
            return;
        };

        fire(chats::set_muted(
            chat.id,
            chat.notification_settings.clone(),
            !store.is_muted(chat),
        ));
    }

    fn emoji_id(&self) -> Option<i64> {
        self.identity.and_then(Identity::emoji_id)
    }

    fn show_emoji_set(&self, root: &adw::ToolbarView, sender: &ComponentSender<Self>) {
        let Some(id) = self.emoji_id() else {
            return;
        };
        let (root, sender) = (root.clone(), sender.clone());
        custom_emoji::find(id, move |sticker| {
            // The emoji of gifts have no set.
            if sticker.set_id != 0 {
                let on_error = move |error| sender.input(ProfileMsg::Toast(error));
                set_dialog::present(&root, sticker.set_id, None, Rc::new(on_error));
            }
        });
    }

    fn mute_label(&self) -> String {
        if self.is_muted {
            pgettext("Profile button", "Unmute")
        } else {
            pgettext("Profile button", "Mute")
        }
    }

    fn mute_icon(&self) -> &'static str {
        if self.is_muted {
            "audio-volume-high-symbolic"
        } else {
            "ggram-muted-symbolic"
        }
    }
}

fn clear_box(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}
