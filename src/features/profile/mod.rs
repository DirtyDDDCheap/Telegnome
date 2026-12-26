mod rows;
mod shared_media;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::{gdk, gio, glib};
use relm4::{
    Component, ComponentController, ComponentParts, ComponentSender, Controller, RelmWidgetExt,
    adw, gtk,
};

use crate::components::avatar;
use crate::components::chat_tile::{IdentityBadge, avatar_text};
use crate::components::widgets::{close_only_layout, sidebar_button};
use crate::libs::tdlib::fire;
use crate::modules::chats;
use crate::modules::preferences;
use crate::modules::store::{self, SharedStore};
use shared_media::{SharedMedia, SharedMediaMsg, SharedMediaOutput};

/// How a profile is shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// Beside its open chat.
    Panel,
    /// In place of the chat it was opened from.
    Page,
}

/// The side panel's width; fixed, so the chat pane's width only changes with the window.
pub const PANEL_WIDTH: f64 = 360.0;

/// Wide enough for a comfortable column on a page; the panel is narrower.
const PAGE_CONTENT_WIDTH: i32 = 560;

/// With less room than this beside the chat list, the header button opens the profile as a page
/// instead: the chat pane would be narrower than its minimum otherwise.
const COLLAPSE_CONTENT_WIDTH: i32 = 720;

pub struct Profile {
    store: SharedStore,
    chat_id: Option<i64>,
    title: String,
    subtitle: String,
    avatar: Option<gdk::Texture>,
    is_muted: bool,
    badge: IdentityBadge,
    shared: Controller<SharedMedia>,
}

#[derive(Debug)]
pub enum ProfileMsg {
    Open(i64),
    Close,
    /// Title, status, mute or photo of the chat changed in the store.
    ChatChanged,
    /// The window shows one pane at a time.
    SetCollapsed(bool),
    ToggleMute,
    Message,
    Search,
    Hide,
    Link(String),
    Toast(String),
}

#[derive(Debug)]
pub enum ProfileOutput {
    Message,
    Search,
    /// The panel's close button, or the page's back button.
    Hide,
    /// A link in the bio or description.
    Link(String),
    Toast(String),
}

#[relm4::component(pub)]
impl Component for Profile {
    type Init = (SharedStore, Shape);
    type Input = ProfileMsg;
    type Output = ProfileOutput;
    type CommandOutput = ();

    view! {
        adw::ToolbarView {
            #[name = "header"]
            add_top_bar = &adw::HeaderBar {
                pack_start = &gtk::Button {
                    set_icon_name: hide_icon,
                    set_tooltip_text: Some(&hide_label),
                    update_property: &[gtk::accessible::Property::Label(&hide_label)],
                    connect_clicked => ProfileMsg::Hide,
                },

                #[wrap(Some)]
                set_title_widget = &gtk::Label {
                    add_css_class: "heading",
                    set_label: &gettext("Profile"),
                },
            },

            #[wrap(Some)]
            #[name = "toasts"]
            set_content = &adw::ToastOverlay {
                #[wrap(Some)]
                #[name = "column"]
                set_child = &gtk::Box {
                    set_orientation: gtk::Orientation::Vertical,

                    gtk::ScrolledWindow {
                        set_hscrollbar_policy: gtk::PolicyType::Never,
                        set_propagate_natural_height: true,
                        set_max_content_height: 360,

                        #[wrap(Some)]
                        set_child = &gtk::Box {
                            set_orientation: gtk::Orientation::Vertical,
                            set_spacing: 12,
                            set_margin_all: 16,

                            adw::Avatar {
                                set_size: 96,
                                set_show_initials: true,
                                set_halign: gtk::Align::Center,
                                #[watch]
                                set_text: Some(&avatar_text(&model.title)),
                                #[watch]
                                set_custom_image: model.avatar.as_ref(),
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

                                #[local_ref]
                                badge_root -> gtk::Box {},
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
                                    connect_clicked => ProfileMsg::Message,

                                    #[wrap(Some)]
                                    set_child = &adw::ButtonContent {
                                        // Long translations ellipsize instead of widening the fixed panel.
                                        set_can_shrink: true,
                                        set_icon_name: "ggram-compose-symbolic",
                                        set_label: &gettext("Message"),
                                    },
                                },

                                gtk::Button {
                                    connect_clicked => ProfileMsg::ToggleMute,

                                    #[wrap(Some)]
                                    set_child = &adw::ButtonContent {
                                        set_can_shrink: true,
                                        #[watch]
                                        set_icon_name: model.mute_icon(),
                                        #[watch]
                                        set_label: &model.mute_label(),
                                    },
                                },

                                gtk::Button {
                                    set_visible: shape == Shape::Panel,
                                    connect_clicked => ProfileMsg::Search,

                                    #[wrap(Some)]
                                    set_child = &adw::ButtonContent {
                                        set_can_shrink: true,
                                        set_icon_name: "ggram-search-symbolic",
                                        set_label: &gettext("Search"),
                                    },
                                },
                            },

                            #[local_ref]
                            info -> gtk::Box {
                                set_orientation: gtk::Orientation::Vertical,
                                set_spacing: 12,
                            },
                        },
                    },

                    append: model.shared.widget(),
                },
            },
        }
    }

    fn init(
        (store, shape): Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let shared = SharedMedia::builder()
            .launch(())
            .forward(sender.input_sender(), |output| match output {
                SharedMediaOutput::Toast(text) => ProfileMsg::Toast(text),
            });
        let info = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let badge = IdentityBadge::new();
        let badge_root = badge.root.clone();
        let (hide_icon, hide_label) = match shape {
            Shape::Panel => ("ggram-close-symbolic", gettext("Close Profile")),
            Shape::Page => ("ggram-back-symbolic", gettext("Back")),
        };

        let model = Profile {
            store,
            badge,
            chat_id: None,
            title: String::new(),
            subtitle: String::new(),
            avatar: None,
            is_muted: false,
            shared,
        };
        let widgets = view_output!();
        if shape == Shape::Page {
            root.add_css_class("profile-page");
            widgets.toasts.set_child(gtk::Widget::NONE);
            let clamp = adw::Clamp::builder()
                .maximum_size(PAGE_CONTENT_WIDTH)
                .child(&widgets.column)
                .build();
            widgets.toasts.set_child(Some(&clamp));
            widgets.header.pack_start(&sidebar_button(false));
        }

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
        _root: &Self::Root,
    ) {
        match msg {
            ProfileMsg::Open(chat_id) => {
                self.chat_id = Some(chat_id);
                self.refresh(&sender);
                self.show_details(&widgets.info, &widgets.toasts);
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
            ProfileMsg::Toast(text) => {
                let _ = sender.output(ProfileOutput::Toast(text));
            }
        }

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
        self.badge.set(store.identity(chat, false));
        let sender = sender.clone();
        self.avatar = store::chat_photo(chat)
            .and_then(|file| avatar::get(file, move || sender.input(ProfileMsg::ChatChanged)));
    }

    /// The username and phone of a private chat, then the bio or description; rebuilt on open.
    fn show_details(&self, info: &gtk::Box, toasts: &adw::ToastOverlay) {
        clear_box(info);
        let store = self.store.borrow();
        let Some(chat) = self.chat_id.and_then(|id| store.chats.get(&id)) else {
            return;
        };

        let group = adw::PreferencesGroup::new();
        for (label, value) in store.profile_details(chat) {
            group.add(&rows::detail_row(label, &value, toasts));
        }
        rows::add_about(&group, chat, toasts);
        info.append(&group);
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

    fn mute_label(&self) -> String {
        if self.is_muted {
            gettext("Unmute")
        } else {
            gettext("Mute")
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

/// Adds the panel's breakpoint: below it the panel is collapsed and a page takes over.
pub fn add_breakpoint(
    window: &adw::ApplicationWindow,
    panel: &adw::OverlaySplitView,
) -> adw::Breakpoint {
    let breakpoint = adw::Breakpoint::new(collapse_condition(preferences::SIDEBAR_WIDTH));
    collapse_in(&breakpoint, panel);
    window.add_breakpoint(breakpoint.clone());
    breakpoint
}

/// The panel needs the same room beside a chat list of any width.
pub fn collapse_condition(sidebar_width: i32) -> adw::BreakpointCondition {
    adw::BreakpointCondition::new_length(
        adw::BreakpointConditionLengthType::MaxWidth,
        f64::from(sidebar_width + COLLAPSE_CONTENT_WIDTH),
        adw::LengthUnit::Sp,
    )
}

/// Only one breakpoint applies at a time: every narrower window breakpoint must collapse
/// the panel too, or its hidden 360 px adds to the window's minimum width. A collapsed
/// split view still holds its content to the sidebar's minimum width, so that drops to 0.
pub fn collapse_in(breakpoint: &adw::Breakpoint, panel: &adw::OverlaySplitView) {
    breakpoint.add_setter(panel, "collapsed", Some(&true.to_value()));
    breakpoint.add_setter(panel, "min-sidebar-width", Some(&0.0_f64.to_value()));
}
