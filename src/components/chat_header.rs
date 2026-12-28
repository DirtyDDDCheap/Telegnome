use gettextrs::gettext;
use std::sync::Arc;

use relm4::adw::prelude::*;
use relm4::gtk::{gdk, gio, graphene};
use relm4::{Component, ComponentParts, ComponentSender, adw, gtk};
use tdlib_rs::enums::ChatType;
use tdlib_rs::functions;

use crate::components::avatar;
use crate::components::chat_tile::{IdentityBadge, avatar_text};
use crate::components::classes::Classes;
use crate::components::message_bubble;
use crate::components::topic_icon::{TopicIcon, TopicMark};
use crate::components::widgets::{
    MenuEntry, MenuParts, PlainAction, animations_enabled, drag_moves_window, fill_menu,
    plain_actions, popup_menu, sidebar_button,
};
use crate::features::auto_delete;
use crate::features::chat::history::thread::{Kind, Thread};
use crate::features::chat_removal;
use crate::features::mute;
use crate::features::wallpaper;
use crate::libs::format;
use crate::libs::tdlib::{self, MUTE_FOREVER_S, call, fire};
use crate::modules::chats;
use crate::modules::identity::Special;
use crate::modules::saved;
use crate::modules::store;
use crate::modules::store::SharedStore;

pub struct Header {
    store: SharedStore,
    chat_id: Option<i64>,
    /// The header is that of a post's comments.
    thread: Option<Arc<Thread>>,
    /// Or that of the messages which wait for their time.
    is_schedule: bool,
    title: String,
    subtitle: String,
    /// The subtitle is a typing status: it ends with the animated dots.
    is_typing: bool,
    /// Typing or online: the status is in the accent colour, as in the design.
    is_accented: bool,
    avatar: Option<gdk::Texture>,
    /// Its icon stands in place of a photo.
    special: Option<Special>,
    badge: IdentityBadge,
    /// In place of the photo, for a topic.
    topic_icon: TopicIcon,
    has_back: bool,
    is_searching: bool,
    /// The selection bar replaces the header.
    is_selecting: bool,
}

#[derive(Debug)]
pub enum HeaderMsg {
    Open(i64),
    OpenThread(Arc<Thread>),
    ThreadChanged(Arc<Thread>),
    OpenSchedule(i64),
    Close,
    /// Title, status, typing or photo of the chat changed in the store.
    ChatChanged,
    /// Back leads to the previous place, or to the chat list in a narrow window.
    SetBack(bool),
    SetSearching(bool),
    /// The menu button makes room for the one that ends the selection.
    SetSelecting(bool),
    Profile,
    Back,
    SearchToggled(bool),
    Menu,
    /// Seconds; 0 lets it be heard again.
    MuteFor(i32),
    Wallpaper,
    Theme,
    CreateGroup,
    Schedule,
    ClearSchedule,
    /// Brings the translation bar back.
    Translate,
    ViewAsTopics,
}

#[derive(Debug)]
pub enum HeaderOutput {
    Back,
    StopSelecting,
    Schedule,
    ViewAsTopics,
    /// A new group with the person of this chat.
    CreateGroup,
    ClearSchedule,
    /// The profile button: the page shows its side panel or the profile as a page.
    Profile,
    SearchToggled(bool),
    Toast(String),
}

#[relm4::component(pub)]
impl Component for Header {
    type Init = SharedStore;
    type Input = HeaderMsg;
    type Output = HeaderOutput;
    type CommandOutput = ();

    view! {
        // Chat identity sits at the start, left-aligned, like other messengers.
        adw::HeaderBar {
            set_show_title: false,

            pack_start = &sidebar_button(false),
            pack_start = &gtk::Button {
                set_icon_name: "ggram-back-symbolic",
                set_tooltip_text: Some(&gettext("Back")),
                update_property: &[gtk::accessible::Property::Label(&gettext("Back"))],
                #[watch]
                set_visible: model.has_back,
                connect_clicked => HeaderMsg::Back,
            },

            #[name = "profile_button"]
            pack_start = &gtk::Button {
                add_css_class: "flat",
                add_css_class: "chat-info",
                set_tooltip_text: Some(&gettext("Chat Info")),
                update_property: &[gtk::accessible::Property::Label(&gettext("Chat Info"))],
                #[watch]
                set_visible: model.chat_id.is_some(),
                connect_clicked => HeaderMsg::Profile,

                gtk::Box {
                    set_spacing: 6,

                    append = &model.topic_icon.root.clone() -> gtk::Box {
                        set_margin_start: 3,
                        set_margin_end: 3,
                        #[watch]
                        set_visible: model.has_topic_icon(),
                    },

                    adw::Avatar {
                        #[watch]
                        set_visible: !model.has_topic_icon(),
                        set_size: 34,
                        #[watch]
                        set_show_initials: model.special.is_none(),
                        #[watch]
                        set_icon_name: model.special.map(Special::icon),
                        #[watch]
                        set_text: Some(&avatar_text(model.avatar_name())),
                        #[watch]
                        set_custom_image: model.avatar.as_ref(),
                    },

                    gtk::Box {
                        set_orientation: gtk::Orientation::Vertical,
                        set_valign: gtk::Align::Center,
                        set_margin_start: 4,

                        gtk::Box {
                            gtk::Label {
                                add_css_class: "heading",
                                add_css_class: "chat-title",
                                set_ellipsize: gtk::pango::EllipsizeMode::End,
                                #[watch]
                                set_label: &model.title,
                            },

                            append: &model.badge.root,
                        },

                        // Header bars ignore hexpand, so this asks for more width than there is:
                        // the button then fills the bar, and all of it opens the profile.
                        gtk::Inscription {
                            add_css_class: "chat-title-filler",
                            set_can_target: false,
                            set_nat_chars: 10_000,
                        },

                        gtk::Box {
                            set_spacing: 4,
                            #[watch]
                            set_visible: !model.subtitle.is_empty(),

                            gtk::Label {
                                #[watch]
                                put_css_classes: model.status_classes(),
                                set_xalign: 0.0,
                                set_ellipsize: gtk::pango::EllipsizeMode::End,
                                #[watch]
                                set_label: &model.subtitle,
                            },

                            gtk::Box {
                                set_spacing: 4,
                                set_valign: gtk::Align::Center,
                                #[watch]
                                put_css_classes: model.typing_dots_classes(),
                                #[watch]
                                set_visible: model.is_typing,

                                gtk::Box {
                                    add_css_class: "typing-dot",
                                },
                                gtk::Box {
                                    add_css_class: "typing-dot",
                                    add_css_class: "typing-dot-2",
                                },
                                gtk::Box {
                                    add_css_class: "typing-dot",
                                    add_css_class: "typing-dot-3",
                                },
                            },
                        },
                    },
                },
            },

            #[name = "menu_button"]
            pack_end = &gtk::Button {
                set_icon_name: "ggram-more-symbolic",
                set_tooltip_text: Some(&gettext("Chat Menu")),
                update_property: &[gtk::accessible::Property::Label(&gettext("Chat Menu"))],
                #[watch]
                set_visible: model.chat_id.is_some() && !model.is_selecting,
                connect_clicked => HeaderMsg::Menu,
            },

            pack_end = &gtk::Button {
                set_icon_name: "ggram-check-symbolic",
                set_tooltip_text: Some(&gettext("Done")),
                update_property: &[gtk::accessible::Property::Label(&gettext("Done"))],
                #[watch]
                set_visible: model.is_selecting,
                connect_clicked[sender] => move |_| {
                    let _ = sender.output(HeaderOutput::StopSelecting);
                },
            },

            pack_end = &gtk::ToggleButton {
                set_icon_name: "ggram-search-symbolic",
                set_tooltip_text: Some(&gettext("Search in Chat")),
                update_property: &[gtk::accessible::Property::Label(&gettext("Search in Chat"))],
                #[watch]
                set_visible: model.chat_id.is_some() && model.can_search(),
                #[watch]
                set_active: model.is_searching,
                connect_toggled[sender] => move |button| {
                    sender.input(HeaderMsg::SearchToggled(button.is_active()));
                },
            },
        }
    }

    fn init(
        store: SharedStore,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let model = Header {
            store,
            chat_id: None,
            thread: None,
            is_schedule: false,
            title: String::new(),
            subtitle: String::new(),
            is_typing: false,
            is_accented: false,
            avatar: None,
            special: None,
            badge: IdentityBadge::new(),
            topic_icon: TopicIcon::new(28),
            has_back: false,
            is_searching: false,
            is_selecting: false,
        };
        let widgets = view_output!();
        drag_moves_window(&widgets.profile_button);

        ComponentParts { model, widgets }
    }

    fn update_with_view(
        &mut self,
        widgets: &mut Self::Widgets,
        msg: HeaderMsg,
        sender: ComponentSender<Self>,
        _root: &Self::Root,
    ) {
        match msg {
            HeaderMsg::Open(chat_id) => {
                self.chat_id = Some(chat_id);
                self.refresh(&sender);
            }
            HeaderMsg::OpenThread(thread) => {
                self.chat_id = Some(thread.chat_id);
                self.thread = Some(thread);
                self.refresh(&sender);
            }
            HeaderMsg::ThreadChanged(thread) => {
                self.thread = Some(thread);
                self.refresh(&sender);
            }
            HeaderMsg::OpenSchedule(chat_id) => {
                self.chat_id = Some(chat_id);
                self.is_schedule = true;
                self.refresh(&sender);
            }
            HeaderMsg::Close => {
                self.is_schedule = false;
                self.chat_id = None;
                self.thread = None;
                self.title.clear();
                self.subtitle.clear();
                self.is_typing = false;
                self.avatar = None;
                self.special = None;
            }
            HeaderMsg::ChatChanged => self.refresh(&sender),
            HeaderMsg::SetBack(has_back) => self.has_back = has_back,
            HeaderMsg::SetSearching(is_searching) => self.is_searching = is_searching,
            HeaderMsg::SetSelecting(is_selecting) => self.is_selecting = is_selecting,
            HeaderMsg::Menu => self.open_menu(&widgets.menu_button, &sender),
            HeaderMsg::MuteFor(seconds) => self.mute_for(seconds, &sender),
            HeaderMsg::Profile => {
                let _ = sender.output(HeaderOutput::Profile);
            }
            HeaderMsg::Wallpaper => self.pick_wallpaper(&widgets.menu_button),
            HeaderMsg::Theme => self.pick_theme(&widgets.menu_button, &sender),
            HeaderMsg::CreateGroup => {
                let _ = sender.output(HeaderOutput::CreateGroup);
            }
            HeaderMsg::Schedule => {
                let _ = sender.output(HeaderOutput::Schedule);
            }
            HeaderMsg::Translate => {
                if let Some(chat_id) = self.chat_id {
                    let client_id = tdlib::client_id();
                    fire(functions::toggle_chat_is_translatable(
                        chat_id, true, client_id,
                    ));
                }
            }
            HeaderMsg::ViewAsTopics => self.view_as_topics(&sender),
            HeaderMsg::ClearSchedule => {
                let _ = sender.output(HeaderOutput::ClearSchedule);
            }
            HeaderMsg::Back => {
                let _ = sender.output(HeaderOutput::Back);
            }
            HeaderMsg::SearchToggled(is_searching) => {
                self.is_searching = is_searching;
                let _ = sender.output(HeaderOutput::SearchToggled(is_searching));
            }
        }

        self.update_view(widgets, sender);
    }
}

impl Header {
    /// Only some of the chat's messages are shown.
    fn is_part(&self) -> bool {
        self.thread.is_some() || self.is_schedule
    }

    fn has_topic_icon(&self) -> bool {
        let thread = self.thread.as_ref();
        thread.is_some_and(|thread| thread.forum_topic().is_some())
    }

    fn is_topic(&self) -> bool {
        let thread = self.thread.as_ref();
        thread.is_some_and(|thread| thread.is_topic())
    }

    fn can_search(&self) -> bool {
        !self.is_part() || self.is_topic()
    }

    fn refresh(&mut self, sender: &ComponentSender<Self>) {
        let store = self.store.borrow();
        let shown_id = self.thread.as_ref().map(|thread| match thread.kind {
            Kind::Comments { channel_id, .. } => channel_id,
            Kind::Topic(_) => thread.chat_id,
            Kind::Saved(_) => thread
                .saved_from()
                .and_then(|from| saved::source_chat(&store, from))
                .map_or(thread.chat_id, |chat| chat.id),
        });
        let Some(chat) = shown_id
            .or(self.chat_id)
            .and_then(|id| store.chats.get(&id))
        else {
            return;
        };

        self.title = store.display_title(chat);
        let identity = store.identity(chat, false);
        let has_badge = !self.is_part() && !store.is_saved_messages(chat);
        self.badge.set(identity.filter(|_| has_badge));
        let activity = store.chat_activity(chat);
        self.is_typing = activity.is_some();
        self.is_accented = self.is_typing || store.is_online(chat);
        self.subtitle = activity.unwrap_or_else(|| store.chat_subtitle(chat));
        let sender = sender.clone();
        let source = self.thread.as_ref().and_then(|thread| thread.saved_from());
        self.special = match source {
            Some(source) => saved::identity(&store, source).1,
            None => store.special(chat),
        };
        self.avatar = store::chat_photo(chat)
            .filter(|_| self.special.is_none())
            .and_then(|file| avatar::get(file, move || sender.input(HeaderMsg::ChatChanged)));
        if self.is_schedule {
            self.is_typing = false;
            self.is_accented = false;
            self.subtitle = std::mem::take(&mut self.title);
            self.title = if store.is_saved_messages(chat) {
                gettext("Reminders")
            } else {
                gettext("Scheduled Messages")
            };
        }
        if let Some(thread) = &self.thread {
            self.is_typing = false;
            self.is_accented = false;
            self.subtitle = std::mem::take(&mut self.title);
            if let Some(topic) = thread.forum_topic() {
                self.title.clone_from(&topic.name);
                self.topic_icon.set(&TopicMark::of(topic));
                return;
            }
            if let Some(source) = thread.saved_from() {
                (self.title, _) = saved::identity(&store, source);
                self.subtitle = if thread.count > 0 {
                    format::messages(thread.count)
                } else {
                    Special::SavedMessages.name()
                };
                return;
            }
            self.title = if thread.count > 0 {
                format::comments(thread.count)
            } else {
                gettext("Comments")
            };
        }
    }

    fn open_menu(&self, button: &gtk::Button, sender: &ComponentSender<Self>) {
        let store = self.store.borrow();
        let Some(chat) = self.chat_id.and_then(|id| store.chats.get(&id)) else {
            return;
        };
        let entry = |label, action| MenuEntry {
            label,
            action,
            target: None,
        };
        let (mute, mute_action) = if store.is_muted(chat) {
            (gettext("Unmute"), "header.unmute")
        } else {
            (gettext("Mute"), "header.mute")
        };
        let mut entries = vec![
            entry(gettext("Chat Info"), "header.info"),
            // A topic has its own switch, in the list of topics.
            entry(mute, mute_action),
            entry(gettext("Close Chat"), "win.close-chat"),
        ];
        if chat.has_scheduled_messages && !self.is_part() {
            let label = gettext("Scheduled Messages");
            entries.insert(2, entry(label, "header.schedule"));
        }
        if self.is_topic() {
            entries.remove(1);
        }
        if !self.is_part() && store.is_forum(chat) {
            entries.push(entry(gettext("View as Topics"), "header.topics"));
        }
        if !self.is_part() && store.is_saved_messages(chat) {
            entries.push(entry(gettext("View as Chats"), "header.topics"));
        }
        if !self.is_part() && matches!(chat.r#type, ChatType::Private(_)) {
            if !store.is_saved_messages(chat) && chat.id != store::SERVICE_CHAT {
                entries.push(entry(gettext("Create Group"), "header.create-group"));
            }
            if !message_bubble::is_list_mode() {
                entries.push(entry(gettext("Change Wallpaper"), "header.wallpaper"));
            }
            entries.push(entry(gettext("Select Theme"), "header.theme"));
        }
        // Hidden from the bar itself. Without Premium there is no bar.
        if !self.is_schedule && !chat.is_translatable && store.is_premium() {
            entries.push(entry(gettext("Translate"), "header.translate"));
        }
        if self.is_schedule {
            entries.push(entry(gettext("Clear All"), "header.delete"));
        }
        if !self.is_part() {
            if auto_delete::can_change(&store, chat) {
                entries.push(entry(gettext("Auto-Delete Messages"), auto_delete::ACTION));
            }
            entries.extend(chat_removal::menu_entries(&store, chat));
        }
        let timer = chat.message_auto_delete_time;
        drop(store);
        let menu = gio::Menu::new();
        fill_menu(&menu, &entries);

        // Not in the header, whose buttons have their own style.
        let page = button.ancestor(adw::ToolbarView::static_type());
        let corner = graphene::Point::new(0.0, button.height() as f32);
        let place = page
            .as_ref()
            .and_then(|page| button.compute_point(page, &corner));
        let Some(place) = place else {
            return;
        };
        let input = sender.input_sender().clone();
        let actions = plain_actions(ACTIONS, move |msg| input.emit(msg));
        let (x, y) = (f64::from(place.x()), f64::from(place.y()));
        let input = sender.input_sender().clone();
        actions.add_action(&mute::action(move |_, seconds| {
            input.emit(HeaderMsg::MuteFor(seconds));
        }));
        // The page outlives the menu, and picking a date does too.
        if let Some(page) = &page {
            page.insert_action_group("header", Some(&actions));
        }
        // A topic has settings of its own.
        let chat_id = self.chat_id.filter(|_| !self.is_part());
        popup_menu(page.as_ref(), &menu, x, y, &|menu: &MenuParts| {
            mute::attach_to(menu, "header.mute", chat_id);
            if let Some(chat_id) = chat_id {
                let output = sender.output_sender().clone();
                auto_delete::attach_to(menu, chat_id, timer, move |error| {
                    output.emit(HeaderOutput::Toast(error));
                });
            }
        });
    }

    fn pick_wallpaper(&self, button: &gtk::Button) {
        let store = self.store.borrow();
        let Some(chat) = self.chat_id.and_then(|id| store.chats.get(&id)) else {
            return;
        };
        let target = wallpaper::Target::Chat {
            id: chat.id,
            name: store.display_title(chat),
            can_share: store.is_premium() && !store.is_saved_messages(chat),
        };
        drop(store);
        wallpaper::present(button, &self.store, target, || {});
    }

    fn pick_theme(&self, button: &gtk::Button, sender: &ComponentSender<Self>) {
        let Some(chat_id) = self.chat_id else { return };
        let output = sender.output_sender().clone();
        wallpaper::choose_theme(button, &self.store, chat_id, move |error| {
            output.emit(HeaderOutput::Toast(error));
        });
    }

    fn view_as_topics(&self, sender: &ComponentSender<Self>) {
        let Some(chat_id) = self.chat_id else { return };
        let request = functions::toggle_chat_view_as_topics(chat_id, true, tdlib::client_id());
        let output = sender.output_sender().clone();
        relm4::spawn_local(async move {
            output.emit(match call(request).await {
                Ok(()) => HeaderOutput::ViewAsTopics,
                Err(error) => HeaderOutput::Toast(error.to_string()),
            });
        });
    }

    fn mute_for(&self, seconds: i32, sender: &ComponentSender<Self>) {
        let store = self.store.borrow();
        let Some(chat) = self.chat_id.and_then(|id| store.chats.get(&id)) else {
            return;
        };
        let request = chats::mute_for(chat.id, chat.notification_settings.clone(), seconds);
        let output = sender.output_sender().clone();
        relm4::spawn_local(async move {
            if let Err(error) = request.await {
                output.emit(HeaderOutput::Toast(error.to_string()));
            }
        });
    }

    /// A part of a chat shows the chat's name below the title.
    fn avatar_name(&self) -> &str {
        let is_saved = self
            .thread
            .as_ref()
            .is_some_and(|thread| thread.saved_from().is_some());
        if self.is_part() && !is_saved {
            &self.subtitle
        } else {
            &self.title
        }
    }

    fn status_classes(&self) -> &'static [&'static str] {
        if self.is_accented {
            &["chat-status", "accent"]
        } else {
            &["chat-status", "dim-label"]
        }
    }

    /// The dots pulse only while animations are on; otherwise they stay static.
    fn typing_dots_classes(&self) -> &'static [&'static str] {
        if animations_enabled() {
            &["typing-dots", "accent", "animated"]
        } else {
            &["typing-dots", "accent"]
        }
    }
}

type Emit = fn() -> HeaderMsg;

const ACTIONS: &[PlainAction<HeaderMsg>] = &[
    PlainAction {
        name: "info",
        msg: (|| HeaderMsg::Profile) as Emit,
    },
    PlainAction {
        name: "mute",
        msg: || HeaderMsg::MuteFor(MUTE_FOREVER_S),
    },
    PlainAction {
        name: "unmute",
        msg: || HeaderMsg::MuteFor(0),
    },
    PlainAction {
        name: "wallpaper",
        msg: || HeaderMsg::Wallpaper,
    },
    PlainAction {
        name: "theme",
        msg: || HeaderMsg::Theme,
    },
    PlainAction {
        name: "create-group",
        msg: || HeaderMsg::CreateGroup,
    },
    PlainAction {
        name: "schedule",
        msg: || HeaderMsg::Schedule,
    },
    PlainAction {
        name: "delete",
        msg: || HeaderMsg::ClearSchedule,
    },
    PlainAction {
        name: "translate",
        msg: || HeaderMsg::Translate,
    },
    PlainAction {
        name: "topics",
        msg: || HeaderMsg::ViewAsTopics,
    },
];
