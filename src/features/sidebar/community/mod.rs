//! The chats of a community in the place of the chat list: those the user is in, and those to
//! look into or to ask for.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gettextrs::{gettext, ngettext};
use relm4::adw::prelude::*;
use relm4::gtk::{gio, glib};
use relm4::typed_view::list::TypedListView;
use relm4::{Component, ComponentParts, ComponentSender, adw, gtk};
use tdlib_rs::enums::{ChatList as TdChatList, ChatType};
use tdlib_rs::types::{Chat, CommunityChat};

use super::RowKey;
use super::chat_list::row::ChatRow;
use super::chat_list::{Highlight, open_row_click};
use super::row_actions::row_actions;
use crate::components::chat_tile::{ChatTile, ChatTileData, TileLayout, bind_avatar};
use crate::components::widgets::{
    IdAction, MenuEntry, confirm, fill_menu, icon_button, id_actions, popup_menu,
};
use crate::features::{communities as dialogs, folder_editor};
use crate::libs::tdlib::TdError;
use crate::modules::communities::{self, Powers};
use crate::modules::store::{SharedStore, Store};

pub struct CommunityList {
    store: SharedStore,
    id: Option<i64>,
    rows: TypedListView<ChatRow, gtk::SingleSelection>,
    /// The chats the user isn't in, below the rows.
    others: gtk::Box,
    open_chat_id: Option<i64>,
    highlight: Highlight,
    is_refresh_due: bool,
    name: String,
    avatar: adw::Avatar,
    avatar_file: Rc<Cell<i32>>,
    powers: Powers,
    request_count: i32,
}

#[derive(Debug)]
pub enum CommunityListMsg {
    Open(i64),
    Close,
    /// A chat or the community itself changed.
    Changed(i64),
    Refresh,
    Loaded(Result<(), TdError>),
    /// The chat page shows this chat now.
    Mark(Option<i64>),
    SelectionChanged,
    ClickedOpen,
    Key(RowKey),
    /// A chat the user isn't in.
    Look {
        chat_id: i64,
        can_view: bool,
    },
    Menu,
    AddChat,
    Edit,
    ReviewRequests,
    AskRemove(i64),
    Remove(i64),
    Back,
    Toast(String),
}

#[derive(Debug)]
pub enum CommunityListOutput {
    Open(i64),
    /// Back to the chats.
    Back,
    Toast(String),
}

/// Where a chat of the community stands for the user.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Section {
    Joined,
    Viewable,
    InviteOnly,
}

impl Section {
    fn of(store: &Store, chat: &Chat, place: &CommunityChat) -> Self {
        let is_joined = match &chat.r#type {
            ChatType::Private(_) | ChatType::Secret(_) => chat.last_message.is_some(),
            _ => store.is_member(chat),
        };
        let has_username = store
            .usernames(chat)
            .is_some_and(|names| !names.active_usernames.is_empty());
        if is_joined {
            Section::Joined
        } else if place.can_view_history || has_username {
            Section::Viewable
        } else {
            Section::InviteOnly
        }
    }
}

const ACTIONS: &[IdAction<CommunityListMsg>] = &[
    IdAction {
        name: "edit",
        msg: |_| CommunityListMsg::Edit,
    },
    IdAction {
        name: "add",
        msg: |_| CommunityListMsg::AddChat,
    },
    IdAction {
        name: "remove",
        msg: CommunityListMsg::AskRemove,
    },
];

#[relm4::component(pub)]
impl Component for CommunityList {
    type Init = SharedStore;
    type Input = CommunityListMsg;
    type Output = CommunityListOutput;
    type CommandOutput = ();

    view! {
        gtk::Box {
            set_orientation: gtk::Orientation::Vertical,
            set_vexpand: true,

            gtk::Box {
                add_css_class: "topics-head",
                set_spacing: 6,

                append = &icon_button("ggram-back-symbolic", &gettext("Back to Chats")) -> gtk::Button {
                    connect_clicked => CommunityListMsg::Back,
                },

                append: &model.avatar,

                gtk::Label {
                    add_css_class: "heading",
                    set_hexpand: true,
                    set_xalign: 0.0,
                    set_margin_start: 4,
                    set_ellipsize: gtk::pango::EllipsizeMode::End,
                    #[watch]
                    set_label: &model.name,
                },

                append = &icon_button("list-add-symbolic", &gettext("Add a Chat")) -> gtk::Button {
                    #[watch]
                    set_visible: model.powers.can_add_chats,
                    connect_clicked => CommunityListMsg::AddChat,
                },

                #[name = "menu_button"]
                append = &icon_button("ggram-more-symbolic", &gettext("Community Menu")) -> gtk::Button {
                    connect_clicked => CommunityListMsg::Menu,
                },
            },

            gtk::Button {
                add_css_class: "community-requests",
                #[watch]
                set_visible: model.powers.can_edit_chats && model.request_count > 0,
                #[watch]
                set_label: &request_count(model.request_count),
                connect_clicked => CommunityListMsg::ReviewRequests,
            },

            gtk::ScrolledWindow {
                set_hscrollbar_policy: gtk::PolicyType::Never,
                set_vexpand: true,

                #[wrap(Some)]
                set_child = &gtk::Viewport {
                    // The whole list, not only its first rows: the rest comes below it.
                    set_vscroll_policy: gtk::ScrollablePolicy::Natural,

                    #[wrap(Some)]
                    set_child = &gtk::Box {
                        set_orientation: gtk::Orientation::Vertical,
                        add_css_class: "community-chats",

                        append: &model.rows.view,
                        append: &model.others,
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
        let rows = TypedListView::<ChatRow, gtk::SingleSelection>::with_sorting();
        rows.selection_model.set_autoselect(false);
        rows.selection_model.set_can_unselect(true);
        let input = sender.input_sender().clone();
        rows.selection_model
            .connect_selected_notify(move |_| input.emit(CommunityListMsg::SelectionChanged));
        rows.view.add_css_class("navigation-sidebar");
        rows.view.add_css_class("chat-list");
        let input = sender.input_sender().clone();
        rows.view.add_controller(open_row_click(move || {
            input.emit(CommunityListMsg::ClickedOpen);
        }));

        let failed = sender.input_sender().clone();
        let on_error = move |error| failed.emit(CommunityListMsg::Toast(error));
        let shared = dialogs::actions(&store, &root, on_error.clone());
        root.insert_action_group(dialogs::ACTION_GROUP, Some(&shared));
        let input = sender.input_sender().clone();
        let own = id_actions(ACTIONS, move |msg| input.emit(msg));
        root.insert_action_group("community-list", Some(&own));
        let (known, parent) = (store.clone(), root.downgrade());
        let chat_actions = row_actions(
            store.clone(),
            Rc::new(RefCell::new(TdChatList::Main)),
            move |chat_id| {
                if let Some(parent) = parent.upgrade() {
                    folder_editor::present_membership(&parent, &known, chat_id);
                }
            },
            on_error,
        );
        root.insert_action_group("chat", Some(&chat_actions));

        let model = Self {
            store,
            id: None,
            rows,
            others: gtk::Box::new(gtk::Orientation::Vertical, 0),
            open_chat_id: None,
            highlight: Highlight::default(),
            is_refresh_due: false,
            name: String::new(),
            avatar: adw::Avatar::builder().size(32).show_initials(true).build(),
            avatar_file: Rc::default(),
            powers: Powers::default(),
            request_count: 0,
        };
        let widgets = view_output!();
        ComponentParts { model, widgets }
    }

    fn update_with_view(
        &mut self,
        widgets: &mut Self::Widgets,
        msg: CommunityListMsg,
        sender: ComponentSender<Self>,
        root: &Self::Root,
    ) {
        match msg {
            CommunityListMsg::Open(id) => self.open(id, &sender),
            CommunityListMsg::Close => {
                self.id = None;
                self.rows.clear();
                self.show_others(&[], &sender);
            }
            CommunityListMsg::Changed(chat_id) => {
                if self.id.is_some_and(|id| self.concerns(id, chat_id))
                    && !std::mem::replace(&mut self.is_refresh_due, true)
                {
                    let input = sender.input_sender().clone();
                    glib::idle_add_local_once(move || input.emit(CommunityListMsg::Refresh));
                }
            }
            CommunityListMsg::Refresh => {
                self.is_refresh_due = false;
                self.show(&sender);
            }
            CommunityListMsg::Loaded(result) => {
                if let Err(error) = result {
                    let _ = sender.output(CommunityListOutput::Toast(error.to_string()));
                }
                self.show(&sender);
            }
            CommunityListMsg::Mark(chat_id) => {
                self.open_chat_id = chat_id;
                self.select_open();
            }
            CommunityListMsg::SelectionChanged => {
                let selected = self.selected_id();
                if let Some(chat_id) = selected.filter(|_| selected != self.open_chat_id) {
                    self.open_chat_id = selected;
                    let _ = sender.output(CommunityListOutput::Open(chat_id));
                }
            }
            CommunityListMsg::ClickedOpen => {
                if let Some(chat_id) = self.selected_id() {
                    let _ = sender.output(CommunityListOutput::Open(chat_id));
                }
            }
            CommunityListMsg::Key(key) => self.highlight.press(&self.rows, key),
            CommunityListMsg::Look { chat_id, can_view } => {
                let _ = sender.output(if can_view {
                    CommunityListOutput::Open(chat_id)
                } else {
                    CommunityListOutput::Toast(gettext(
                        "This chat is invite-only, only its members can view it",
                    ))
                });
            }
            CommunityListMsg::Menu => self.show_menu(&widgets.menu_button),
            CommunityListMsg::AddChat => {
                if let Some(id) = self.id {
                    let sender = sender.clone();
                    dialogs::add_chat(root, &self.store, id, move |text| {
                        sender.input(CommunityListMsg::Toast(text));
                        sender.input(CommunityListMsg::Refresh);
                    });
                }
            }
            CommunityListMsg::Edit => {
                if let Some(id) = self.id {
                    dialogs::edit(root, &self.store, id);
                }
            }
            CommunityListMsg::ReviewRequests => {
                if let Some(id) = self.id {
                    dialogs::review_requests(root, &self.store, id);
                }
            }
            CommunityListMsg::AskRemove(chat_id) => {
                let input = sender.input_sender().clone();
                confirm(
                    root,
                    &gettext("Remove from Community?"),
                    &gettext("Remove this chat from the community?"),
                    &gettext("_Remove"),
                    move || input.emit(CommunityListMsg::Remove(chat_id)),
                );
            }
            CommunityListMsg::Remove(chat_id) => {
                if let Some(id) = self.id {
                    let (store, input) = (self.store.clone(), sender.input_sender().clone());
                    relm4::spawn_local(async move {
                        let mut result = communities::remove_chat(id, chat_id).await;
                        if result.is_ok() {
                            result = dialogs::load(&store, id).await;
                        }
                        input.emit(CommunityListMsg::Loaded(result));
                    });
                }
            }
            CommunityListMsg::Back => {
                let _ = sender.output(CommunityListOutput::Back);
            }
            CommunityListMsg::Toast(text) => {
                let _ = sender.output(CommunityListOutput::Toast(text));
            }
        }
        self.update_view(widgets, sender);
    }
}

impl CommunityList {
    /// What is known shows at once, the answer of Telegram corrects it.
    fn open(&mut self, id: i64, sender: &ComponentSender<Self>) {
        self.id = Some(id);
        self.show(sender);
        let (store, input) = (self.store.clone(), sender.input_sender().clone());
        relm4::spawn_local(async move {
            input.emit(CommunityListMsg::Loaded(dialogs::load(&store, id).await));
        });
    }

    fn concerns(&self, id: i64, chat_id: i64) -> bool {
        let store = self.store.borrow();
        communities::from_row_id(chat_id) == Some(id)
            || store
                .communities
                .touched_chats(id)
                .any(|touched| touched == chat_id)
    }

    fn show(&mut self, sender: &ComponentSender<Self>) {
        let Some(id) = self.id else { return };
        let mut others = Vec::new();
        let mut rows = Vec::new();
        {
            let store = self.store.borrow();
            let Some(community) = store.communities.get(id) else {
                return;
            };
            self.name.clone_from(&community.name);
            self.powers = Powers::over(community);
            let photo = community.photo.as_ref().map(|photo| &photo.small);
            bind_avatar(&self.avatar, &self.avatar_file, &self.name, photo, None);
            let info = store.communities.full(id);
            self.request_count = info.map_or(0, |info| info.add_chat_request_count);

            for place in info.into_iter().flat_map(|info| &info.chats) {
                let Some(chat) = store.chats.get(&place.chat_id) else {
                    continue;
                };
                if store.removed_chats.contains(&chat.id) {
                    continue;
                }
                match Section::of(&store, chat, place) {
                    Section::Joined => rows.push(self.row(&store, chat)),
                    section => others.push((
                        section,
                        chat.id,
                        ChatTileData {
                            subtitle: store.chat_subtitle(chat),
                            ..ChatTileData::from_chat(&store, chat, true)
                        },
                    )),
                }
            }
        }
        self.rows.clear();
        self.rows.extend_from_iter(rows);
        self.select_open();
        self.show_others(&others, sender);
    }

    fn row(&self, store: &Store, chat: &Chat) -> ChatRow {
        let date = chat.last_message.as_ref().map_or(0, |message| message.date);
        let activity = store.chat_activity(chat);
        let mut row = ChatRow::of(store, chat, i64::from(date), false, activity);
        if self.powers.can_edit_chats {
            let remove = MenuEntry {
                label: gettext("Remove from Community"),
                action: "community-list.remove",
                target: Some(chat.id),
            };
            row.removal.insert(0, remove);
        }
        row
    }

    fn show_others(&self, others: &[(Section, i64, ChatTileData)], sender: &ComponentSender<Self>) {
        while let Some(child) = self.others.first_child() {
            self.others.remove(&child);
        }
        let sections = [
            (Section::Viewable, gettext("Chats You Can View")),
            (
                Section::InviteOnly,
                gettext("Chats You Can Request to Join"),
            ),
        ];
        for (section, title) in sections {
            let mut chats = others.iter().filter(|(of, ..)| *of == section).peekable();
            if chats.peek().is_none() {
                continue;
            }
            let title = gtk::Label::builder()
                .label(title)
                .xalign(0.0)
                .css_classes(["caption-heading", "dim-label", "community-section"])
                .build();
            let list = gtk::ListBox::builder()
                .css_classes(["navigation-sidebar", "chat-list"])
                .selection_mode(gtk::SelectionMode::None)
                .build();
            for (_, chat_id, data) in chats {
                let tile = ChatTile::new(TileLayout {
                    avatar_size: 54,
                    row_spacing: 2,
                    has_subtitle: true,
                    is_heading: true,
                    has_online_dot: false,
                });
                tile.bind(data);
                let row = gtk::ListBoxRow::builder().child(&tile.root).build();
                row.set_widget_name(&chat_id.to_string());
                list.append(&row);
            }
            let input = sender.input_sender().clone();
            let can_view = section == Section::Viewable;
            list.connect_row_activated(move |_, row| {
                if let Ok(chat_id) = row.widget_name().parse() {
                    input.emit(CommunityListMsg::Look { chat_id, can_view });
                }
            });
            self.others.append(&title);
            self.others.append(&list);
        }
    }

    fn show_menu(&self, button: &gtk::Button) {
        let Some(id) = self.id else { return };
        let entry = |label, action| {
            Some(MenuEntry {
                label,
                action,
                target: Some(id),
            })
        };
        let store = self.store.borrow();
        let is_collapsed = store
            .communities
            .get(id)
            .is_some_and(|community| community.are_chats_collapsed);
        let mute = if store.communities.is_muted(id) {
            gettext("Unmute")
        } else {
            gettext("Mute")
        };
        let group = if is_collapsed {
            entry(gettext("Ungroup"), "community.ungroup")
        } else {
            entry(gettext("Show as One Chat"), "community.group")
        };
        let entries: Vec<MenuEntry> = [
            entry(gettext("Edit Community"), "community-list.edit")
                .filter(|_| self.powers.is_admin),
            entry(gettext("Add a Chat"), "community-list.add")
                .filter(|_| self.powers.can_add_chats),
            entry(mute, "community.mute"),
            group,
        ]
        .into_iter()
        .flatten()
        .collect();
        drop(store);
        let menu = gio::Menu::new();
        fill_menu(&menu, &entries);
        let (x, y) = (0.0, f64::from(button.height()));
        popup_menu(Some(button.upcast_ref()), &menu, x, y, &|_| {});
    }

    fn selected_id(&self) -> Option<i64> {
        let position = self.rows.selection_model.selected();
        self.rows.get_visible(position).map(|row| row.borrow().id)
    }

    fn select_open(&self) {
        let model = &self.rows.selection_model;
        let position = (0..model.n_items()).find(|&i| {
            let row = self.rows.get_visible(i);
            row.is_some_and(|row| Some(row.borrow().id) == self.open_chat_id)
        });
        model.set_selected(position.unwrap_or(gtk::INVALID_LIST_POSITION));
    }
}

fn request_count(count: i32) -> String {
    ngettext(
        "{count} Pending Request",
        "{count} Pending Requests",
        count as u32,
    )
    .replace("{count}", &count.to_string())
}
