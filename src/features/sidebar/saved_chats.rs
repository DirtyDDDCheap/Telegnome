//! Saved Messages by the chats they came from, in the place of the chat list.

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::{gio, glib};
use relm4::typed_view::list::TypedListView;
use relm4::{Component, ComponentParts, ComponentSender, adw, gtk};
use tdlib_rs::functions;
use tdlib_rs::types::{Chat, SavedMessagesTopic};

use super::RowKey;
use super::chat_list::row::ChatRow;
use super::chat_list::{Highlight, open_row_click, reorder};
use crate::components::chat_tile::{avatar_text, skeleton_rows};
use crate::components::widgets::{
    IdAction, MenuEntry, MenuParts, PlainAction, confirm, fill_menu, icon_button, id_actions,
    plain_actions, popup_menu,
};
use crate::libs::tdlib::{TdError, call, client_id};
use crate::modules::albums;
use crate::modules::identity::Special;
use crate::modules::message_body::Receipt;
use crate::modules::saved;
use crate::modules::store::{SharedStore, Store};

const PAGE_SIZE: i32 = 100;

pub struct SavedChats {
    store: SharedStore,
    /// The id of Saved Messages, while the list shows.
    chat_id: Option<i64>,
    /// Bumped with every opening: late answers are dropped.
    epoch: u64,
    has_answer: bool,
    has_more: bool,
    is_loading: bool,
    is_refresh_due: bool,
    /// The one that is open as a chat.
    open_id: Option<i64>,
    highlight: Highlight,
    rows: TypedListView<ChatRow, gtk::SingleSelection>,
}

#[derive(Debug)]
pub enum SavedChatsMsg {
    Open(i64),
    Close,
    /// Something of Saved Messages changed.
    Changed,
    Refresh,
    Loaded {
        epoch: u64,
        result: Result<(), TdError>,
    },
    LoadMore,
    SelectionChanged,
    ClickedOpen,
    /// The chat page shows something else.
    Unselect,
    Key(RowKey),
    Menu,
    ViewAsMessages,
    Pin(i64),
    AskDelete(i64),
    Delete(i64),
    Back,
    Toast(String),
}

#[derive(Debug)]
pub enum SavedChatsOutput {
    Open(i64),
    /// Back to the chats.
    Back,
    /// All saved messages as one chat.
    OpenAll(i64),
    Toast(String),
}

const ACTIONS: &[IdAction<SavedChatsMsg>] = &[
    IdAction {
        name: "pin",
        msg: SavedChatsMsg::Pin,
    },
    IdAction {
        name: "delete",
        msg: SavedChatsMsg::AskDelete,
    },
];

const LIST_ACTIONS: &[PlainAction<SavedChatsMsg>] = &[PlainAction {
    name: "messages",
    msg: || SavedChatsMsg::ViewAsMessages,
}];

#[relm4::component(pub)]
impl Component for SavedChats {
    type Init = SharedStore;
    type Input = SavedChatsMsg;
    type Output = SavedChatsOutput;
    type CommandOutput = ();

    view! {
        gtk::Box {
            set_orientation: gtk::Orientation::Vertical,
            set_vexpand: true,

            gtk::Box {
                add_css_class: "topics-head",
                set_spacing: 6,

                append = &icon_button("ggram-back-symbolic", &gettext("Back to Chats")) -> gtk::Button {
                    connect_clicked => SavedChatsMsg::Back,
                },

                adw::Avatar {
                    set_size: 32,
                    set_icon_name: Some(Special::SavedMessages.icon()),
                    set_text: Some(&avatar_text(&Special::SavedMessages.name())),
                },

                gtk::Label {
                    add_css_class: "heading",
                    set_hexpand: true,
                    set_xalign: 0.0,
                    set_margin_start: 4,
                    set_ellipsize: gtk::pango::EllipsizeMode::End,
                    set_label: &Special::SavedMessages.name(),
                },

                #[name = "menu_button"]
                append = &icon_button("ggram-more-symbolic", &gettext("Saved Messages Menu")) -> gtk::Button {
                    connect_clicked => SavedChatsMsg::Menu,
                },
            },

            gtk::Stack {
                set_vexpand: true,

                add_named[Some("loading")] = &skeleton_rows() -> gtk::Box {},

                add_named[Some("list")] = &gtk::ScrolledWindow {
                    set_hscrollbar_policy: gtk::PolicyType::Never,
                    set_child: Some(&model.rows.view),
                    connect_edge_reached[sender] => move |_, edge| {
                        if edge == gtk::PositionType::Bottom {
                            sender.input(SavedChatsMsg::LoadMore);
                        }
                    },
                },

                add_named[Some("empty")] = &adw::StatusPage {
                    set_icon_name: Some(Special::SavedMessages.icon()),
                    set_title: &gettext("No Saved Messages"),
                },

                #[watch]
                set_visible_child_name: model.page_name(),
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
            .connect_selected_notify(move |_| input.emit(SavedChatsMsg::SelectionChanged));
        rows.view.add_css_class("navigation-sidebar");
        rows.view.add_css_class("chat-list");
        let input = sender.input_sender().clone();
        rows.view.add_controller(open_row_click(move || {
            input.emit(SavedChatsMsg::ClickedOpen);
        }));
        let (shown, input) = (store.clone(), sender.clone());
        reorder::install(
            &rows.view,
            move || shown.borrow().saved.pinned(),
            move |order| {
                let request = functions::set_pinned_saved_messages_topics(order, client_id());
                run(&input, call(request));
            },
        );
        let input = sender.input_sender().clone();
        let actions = id_actions(ACTIONS, move |msg| input.emit(msg));
        root.insert_action_group("saved", Some(&actions));

        let model = Self {
            store,
            chat_id: None,
            epoch: 0,
            has_answer: false,
            has_more: false,
            is_loading: false,
            is_refresh_due: false,
            open_id: None,
            highlight: Highlight::default(),
            rows,
        };
        let widgets = view_output!();
        ComponentParts { model, widgets }
    }

    fn update_with_view(
        &mut self,
        widgets: &mut Self::Widgets,
        msg: SavedChatsMsg,
        sender: ComponentSender<Self>,
        root: &Self::Root,
    ) {
        match msg {
            SavedChatsMsg::Open(chat_id) => {
                if self.chat_id != Some(chat_id) {
                    self.chat_id = Some(chat_id);
                    self.epoch += 1;
                    self.open_id = None;
                    self.has_answer = false;
                    self.show(&sender);
                    self.load(&sender);
                }
            }
            SavedChatsMsg::Close => {
                self.chat_id = None;
                self.epoch += 1;
                self.open_id = None;
                self.is_loading = false;
                self.rows.clear();
            }
            SavedChatsMsg::Changed => {
                if self.chat_id.is_some() && !std::mem::replace(&mut self.is_refresh_due, true) {
                    let input = sender.input_sender().clone();
                    glib::idle_add_local_once(move || input.emit(SavedChatsMsg::Refresh));
                }
            }
            SavedChatsMsg::Refresh => {
                self.is_refresh_due = false;
                if self.chat_id.is_some() {
                    self.show(&sender);
                }
            }
            SavedChatsMsg::Loaded { epoch, result } => {
                if self.epoch == epoch {
                    self.is_loading = false;
                    self.has_answer = true;
                    self.has_more = result.is_ok();
                    match result {
                        // "Not found" tells that there are no more.
                        Ok(()) | Err(TdError::NotFound) => {}
                        Err(error) => {
                            let _ = sender.output(SavedChatsOutput::Toast(error.to_string()));
                        }
                    }
                    self.show(&sender);
                }
            }
            SavedChatsMsg::LoadMore => {
                if self.has_more && !self.is_loading {
                    self.load(&sender);
                }
            }
            SavedChatsMsg::SelectionChanged => {
                let selected = self.selected_id();
                if let Some(id) = selected.filter(|_| selected != self.open_id) {
                    self.open_id = selected;
                    let _ = sender.output(SavedChatsOutput::Open(id));
                }
            }
            SavedChatsMsg::ClickedOpen => {
                if let Some(id) = self.selected_id() {
                    let _ = sender.output(SavedChatsOutput::Open(id));
                }
            }
            SavedChatsMsg::Unselect => {
                self.open_id = None;
                self.select_open();
            }
            SavedChatsMsg::Key(key) => self.highlight.press(&self.rows, key),
            SavedChatsMsg::Menu => show_menu(root, &widgets.menu_button, &sender),
            SavedChatsMsg::ViewAsMessages => {
                if let Some(chat_id) = self.chat_id {
                    let output = sender.output_sender().clone();
                    run(&sender, async move {
                        let request =
                            functions::toggle_chat_view_as_topics(chat_id, false, client_id());
                        call(request).await?;
                        output.emit(SavedChatsOutput::OpenAll(chat_id));
                        Ok(())
                    });
                }
            }
            SavedChatsMsg::Pin(id) => {
                let is_pinned = self
                    .store
                    .borrow()
                    .saved
                    .chat(id)
                    .is_some_and(|chat| chat.is_pinned);
                let request =
                    functions::toggle_saved_messages_topic_is_pinned(id, !is_pinned, client_id());
                run(&sender, call(request));
            }
            SavedChatsMsg::AskDelete(id) => {
                let input = sender.input_sender().clone();
                confirm(
                    root,
                    &gettext("Delete Saved Messages?"),
                    &gettext("Are you sure you want to delete saved messages?"),
                    &gettext("_Delete"),
                    move || input.emit(SavedChatsMsg::Delete(id)),
                );
            }
            SavedChatsMsg::Delete(id) => {
                let request = functions::delete_saved_messages_topic_history(id, client_id());
                run(&sender, call(request));
                if let Some(chat_id) = self.chat_id.filter(|_| self.open_id == Some(id)) {
                    let _ = sender.output(SavedChatsOutput::OpenAll(chat_id));
                }
            }
            SavedChatsMsg::Back => {
                let _ = sender.output(SavedChatsOutput::Back);
            }
            SavedChatsMsg::Toast(text) => {
                let _ = sender.output(SavedChatsOutput::Toast(text));
            }
        }
        self.update_view(widgets, sender);
    }
}

impl SavedChats {
    fn page_name(&self) -> &'static str {
        if !self.rows.is_empty() {
            "list"
        } else if self.has_answer {
            "empty"
        } else {
            "loading"
        }
    }

    /// The chats themselves come as updates before the answer.
    fn load(&mut self, sender: &ComponentSender<Self>) {
        self.is_loading = true;
        let (epoch, input) = (self.epoch, sender.input_sender().clone());
        relm4::spawn_local(async move {
            let request = functions::load_saved_messages_topics(PAGE_SIZE, client_id());
            let result = call(request).await;
            input.emit(SavedChatsMsg::Loaded { epoch, result });
        });
    }

    fn show(&mut self, sender: &ComponentSender<Self>) {
        let rows: Vec<ChatRow> = {
            let store = self.store.borrow();
            let own = self.chat_id.and_then(|id| store.chats.get(&id));
            own.map_or_else(Vec::new, |own| {
                store
                    .saved
                    .chats()
                    .map(|chat| row(&store, own, chat))
                    .collect()
            })
        };
        let is_known = |row: &ChatRow| {
            self.rows
                .find(|shown| shown.id == row.id)
                .and_then(|position| self.rows.get(position))
                .is_some_and(|shown| shown.borrow().is_drawn_as(row))
        };
        if rows.len() as u32 == self.rows.len() && rows.iter().all(is_known) {
            return;
        }
        self.rows.clear();
        self.rows.extend_from_iter(rows);
        self.select_open();
        self.complete_albums(sender);
    }

    /// For the chats that end with an album.
    fn complete_albums(&self, sender: &ComponentSender<Self>) {
        let lasts: Vec<_> = {
            let store = self.store.borrow();
            let last = |chat: &SavedMessagesTopic| Some((chat.last_message.clone()?, chat.order));
            store.saved.chats().filter_map(last).collect()
        };
        for (last, order) in lasts {
            let input = sender.input_sender().clone();
            albums::ask(&self.store, &last, order, move || {
                input.emit(SavedChatsMsg::Changed);
            });
        }
    }

    fn selected_id(&self) -> Option<i64> {
        let position = self.rows.selection_model.selected();
        Some(self.rows.get_visible(position)?.borrow().id)
    }

    fn select_open(&self) {
        let model = &self.rows.selection_model;
        let position = self.open_id.and_then(|id| {
            (0..model.n_items()).find(|&i| {
                self.rows
                    .get_visible(i)
                    .is_some_and(|row| row.borrow().id == id)
            })
        });
        model.set_selected(position.unwrap_or(gtk::INVALID_LIST_POSITION));
    }
}

fn row(store: &Store, own: &Chat, chat: &SavedMessagesTopic) -> ChatRow {
    let source = saved::source_chat(store, &chat.r#type);
    // The chat as it would be with only these messages in it.
    let place = Chat {
        last_message: chat.last_message.clone(),
        draft_message: None,
        unread_count: 0,
        unread_mention_count: 0,
        unread_reaction_count: 0,
        is_marked_as_unread: false,
        ..source.unwrap_or(own).clone()
    };
    let mut row = ChatRow::of(store, &place, chat.order, chat.is_pinned, None);
    row.id = chat.id;
    (row.tile.title, row.tile.special) = saved::identity(store, &chat.r#type);
    if source.is_none() {
        row.tile.photo = None;
        row.tile.identity = None;
    }
    row.tile.is_online = false;
    row.is_muted = false;
    row.preview_author = None;
    row.receipt = Receipt::None;
    row.menu = Some(entries(chat).into());
    row
}

fn entries(chat: &SavedMessagesTopic) -> Vec<MenuEntry> {
    let entry = |label, action| MenuEntry {
        label,
        action,
        target: Some(chat.id.into()),
    };
    let pin = if chat.is_pinned {
        gettext("Unpin")
    } else {
        gettext("Pin")
    };
    vec![
        entry(pin, "saved.pin"),
        entry(gettext("Delete"), "saved.delete"),
    ]
}

fn show_menu(root: &gtk::Box, button: &gtk::Button, sender: &ComponentSender<SavedChats>) {
    let menu = gio::Menu::new();
    fill_menu(
        &menu,
        &[MenuEntry {
            label: gettext("View as Messages"),
            action: "topics.messages",
            target: None,
        }],
    );
    let input = sender.input_sender().clone();
    let actions = plain_actions(LIST_ACTIONS, move |msg| input.emit(msg));
    let corner = gtk::graphene::Point::new(0.0, button.height() as f32);
    let Some(place) = button.compute_point(root, &corner) else {
        return;
    };
    let (x, y) = (f64::from(place.x()), f64::from(place.y()));
    popup_menu(Some(root.upcast_ref()), &menu, x, y, &|menu: &MenuParts| {
        menu.popover.insert_action_group("topics", Some(&actions));
    });
}

fn run(
    sender: &ComponentSender<SavedChats>,
    request: impl Future<Output = Result<(), TdError>> + 'static,
) {
    let input = sender.input_sender().clone();
    relm4::spawn_local(async move {
        if let Err(error) = request.await {
            input.emit(SavedChatsMsg::Toast(error.to_string()));
        }
    });
}
