//! The topics of a group in the place of the chat list. A click opens one as a chat.

mod editor;
mod menu;
mod state;

use std::collections::HashSet;
use std::time::Duration;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::{gio, glib};
use relm4::typed_view::list::TypedListView;
use relm4::{Component, ComponentParts, ComponentSender, adw, gtk};
use tdlib_rs::enums::{ForumTopic as OneTopic, ForumTopics, MessageLink, MessageSource, Update};
use tdlib_rs::functions;
use tdlib_rs::types::{Chat, ForumTopic};

use super::RowKey;
use super::chat_list::row::{ChatRow, TopicPart};
use super::chat_list::{Highlight, open_row_click};
use crate::components::chat_tile::{bind_avatar, skeleton_rows};
use crate::components::topic_icon::TopicMark;
use crate::components::widgets::{
    MenuEntry, MenuParts, confirm, fill_menu, icon_button, id_actions, plain_actions, popup_menu,
};
use crate::features::mute;
use crate::libs::tdlib::{TdError, call, client_id};
use crate::modules::albums;
use crate::modules::store::{self, SharedStore};
use menu::Powers;
use state::{Change, Topics};

const PAGE_SIZE: i32 = 100;
/// Several changes of a topic come together; one request answers them all.
const REFRESH_DELAY: Duration = Duration::from_millis(400);

pub struct TopicList {
    store: SharedStore,
    chat_id: Option<i64>,
    topics: Topics,
    /// Bumped with every group and reload: late answers are dropped.
    epoch: u64,
    offset: Option<Offset>,
    is_loading: bool,
    stale: HashSet<i32>,
    /// The pinned topics have to be asked for again.
    is_list_stale: bool,
    is_refresh_due: bool,
    /// The topic that is open as a chat.
    open_id: Option<i32>,
    highlight: Highlight,
    rows: TypedListView<ChatRow, gtk::SingleSelection>,
    name: String,
    avatar: adw::Avatar,
    avatar_file: std::rc::Rc<std::cell::Cell<i32>>,
    can_create: bool,
}

/// Where the next page starts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Offset {
    date: i32,
    message_id: i64,
    topic_id: i32,
}

#[derive(Debug)]
pub struct Page {
    topics: Vec<ForumTopic>,
    next: Option<Offset>,
}

#[derive(Debug)]
pub enum TopicListMsg {
    Open(i64),
    Close,
    /// The group itself changed: its name, photo or the user's rights.
    ChatChanged,
    Td(Box<Update>),
    Loaded {
        epoch: u64,
        is_first: bool,
        page: Result<Page, TdError>,
    },
    LoadMore,
    Refresh(u64),
    /// The album that a topic ends with is there.
    AlbumFound(i32),
    Refreshed {
        epoch: u64,
        topic_id: i32,
        topic: Result<Box<ForumTopic>, TdError>,
    },
    SelectionChanged,
    ClickedOpen,
    /// The chat page shows something else.
    Unselect,
    Key(RowKey),
    Create,
    Made(i32),
    Menu,
    ViewAsMessages,
    ShowGeneral,
    Info,
    Pin(i64),
    /// The topic and the seconds.
    MuteFor(i64, i32),
    Read(i64),
    Edit(i64),
    CloseTopic(i64),
    HideGeneral,
    CopyLink(i64),
    AskDelete(i64),
    Delete(i64),
    Back,
    Toast(String),
}

#[derive(Debug)]
pub enum TopicListOutput {
    Open(Box<ForumTopic>),
    /// Back to the chats.
    Back,
    /// The whole group as one chat.
    OpenAll(i64),
    Info(i64),
    Toast(String),
}

#[relm4::component(pub)]
impl Component for TopicList {
    type Init = SharedStore;
    type Input = TopicListMsg;
    type Output = TopicListOutput;
    type CommandOutput = ();

    view! {
        gtk::Box {
            set_orientation: gtk::Orientation::Vertical,
            set_vexpand: true,

            gtk::Box {
                add_css_class: "topics-head",
                set_spacing: 6,

                append = &icon_button("ggram-back-symbolic", &gettext("Back to Chats")) -> gtk::Button {
                    connect_clicked => TopicListMsg::Back,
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

                append = &icon_button("ggram-compose-symbolic", &gettext("New Topic")) -> gtk::Button {
                    #[watch]
                    set_visible: model.can_create,
                    connect_clicked => TopicListMsg::Create,
                },

                #[name = "menu_button"]
                append = &icon_button("ggram-more-symbolic", &gettext("Group Menu")) -> gtk::Button {
                    connect_clicked => TopicListMsg::Menu,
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
                            sender.input(TopicListMsg::LoadMore);
                        }
                    },
                },

                #[watch]
                set_visible_child_name: if model.topics.is_empty() { "loading" } else { "list" },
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
            .connect_selected_notify(move |_| input.emit(TopicListMsg::SelectionChanged));
        rows.view.add_css_class("navigation-sidebar");
        rows.view.add_css_class("chat-list");
        rows.view.add_css_class("topic-list");
        let input = sender.input_sender().clone();
        rows.view.add_controller(open_row_click(move || {
            input.emit(TopicListMsg::ClickedOpen);
        }));
        let model = Self {
            store,
            chat_id: None,
            topics: Topics::default(),
            epoch: 0,
            offset: None,
            is_loading: false,
            stale: HashSet::new(),
            is_list_stale: false,
            is_refresh_due: false,
            open_id: None,
            highlight: Highlight::default(),
            rows,
            name: String::new(),
            avatar: adw::Avatar::builder().size(32).show_initials(true).build(),
            avatar_file: std::rc::Rc::default(),
            can_create: false,
        };
        let input = sender.input_sender().clone();
        let actions = id_actions(menu::ACTIONS, move |msg| input.emit(msg));
        let input = sender.input_sender().clone();
        actions.add_action(&mute::action(move |id, seconds| {
            input.emit(TopicListMsg::MuteFor(id, seconds));
        }));
        root.insert_action_group("topic", Some(&actions));
        let widgets = view_output!();

        ComponentParts { model, widgets }
    }

    fn update_with_view(
        &mut self,
        widgets: &mut Self::Widgets,
        msg: TopicListMsg,
        sender: ComponentSender<Self>,
        root: &Self::Root,
    ) {
        match msg {
            TopicListMsg::Open(chat_id) => self.open(chat_id, &sender),
            TopicListMsg::Close => {
                self.chat_id = None;
                self.epoch += 1;
                self.open_id = None;
                self.topics = Topics::default();
                self.rows.clear();
            }
            TopicListMsg::ChatChanged => self.show_group(),
            TopicListMsg::Td(update) => self.on_update(&update, &sender),
            TopicListMsg::Loaded {
                epoch,
                is_first,
                page,
            } => {
                if self.epoch == epoch {
                    self.on_page(is_first, page, &sender);
                }
            }
            TopicListMsg::LoadMore => {
                if let Some(offset) = self.offset.filter(|_| !self.is_loading) {
                    self.load(offset, &sender);
                }
            }
            TopicListMsg::AlbumFound(topic_id) => self.show_row(topic_id),
            TopicListMsg::Refresh(epoch) => {
                self.is_refresh_due = false;
                if self.epoch == epoch {
                    self.refresh(&sender);
                }
            }
            TopicListMsg::Refreshed {
                epoch,
                topic_id,
                topic,
            } => {
                if self.epoch == epoch {
                    match topic {
                        Ok(topic) => self.topics.set(*topic),
                        Err(_) => self.topics.remove(topic_id),
                    }
                    self.show_row(topic_id);
                    self.complete_albums(&sender);
                }
            }
            TopicListMsg::SelectionChanged => {
                let selected = self.selected_id();
                if selected.is_some() && selected != self.open_id {
                    self.open_id = selected;
                    self.open_topic(&sender);
                }
            }
            TopicListMsg::ClickedOpen => self.open_topic(&sender),
            TopicListMsg::Unselect => {
                self.open_id = None;
                self.select_open();
            }
            TopicListMsg::Key(key) => self.highlight.press(&self.rows, key),
            TopicListMsg::Create => {
                if let Some(chat_id) = self.chat_id {
                    let input = sender.input_sender().clone();
                    editor::present(root, chat_id, None, move |topic_id| {
                        input.emit(TopicListMsg::Made(topic_id));
                    });
                }
            }
            TopicListMsg::Made(topic_id) => {
                self.open_id = Some(topic_id);
                match self.topics.get(topic_id) {
                    Some(_) => {
                        self.select_open();
                        self.open_topic(&sender);
                    }
                    None => self.fetch(topic_id, true, &sender),
                }
            }
            TopicListMsg::Menu => self.show_menu(root, &widgets.menu_button, &sender),
            TopicListMsg::ViewAsMessages => {
                if let Some(chat_id) = self.chat_id {
                    let output = sender.output_sender().clone();
                    run(&sender, async move {
                        let request =
                            functions::toggle_chat_view_as_topics(chat_id, false, client_id());
                        call(request).await?;
                        output.emit(TopicListOutput::OpenAll(chat_id));
                        Ok(())
                    });
                }
            }
            TopicListMsg::ShowGeneral => self.hide_general(false, &sender),
            TopicListMsg::HideGeneral => self.hide_general(true, &sender),
            TopicListMsg::Info => {
                if let Some(chat_id) = self.chat_id {
                    let _ = sender.output(TopicListOutput::Info(chat_id));
                }
            }
            TopicListMsg::Pin(id) => self.change(id, &sender, |topic| {
                let (id, is_pinned) = (topic.info.forum_topic_id, !topic.is_pinned);
                let chat_id = topic.info.chat_id;
                call(functions::toggle_forum_topic_is_pinned(
                    chat_id,
                    id,
                    is_pinned,
                    client_id(),
                ))
            }),
            TopicListMsg::CloseTopic(id) => self.change(id, &sender, |topic| {
                let (chat_id, id) = (topic.info.chat_id, topic.info.forum_topic_id);
                let is_closed = !topic.info.is_closed;
                call(functions::toggle_forum_topic_is_closed(
                    chat_id,
                    id,
                    is_closed,
                    client_id(),
                ))
            }),
            TopicListMsg::Read(id) => self.change(id, &sender, |topic| {
                let last_id = topic.last_message.map_or(0, |message| message.id);
                call(functions::view_messages(
                    topic.info.chat_id,
                    vec![last_id],
                    Some(MessageSource::ForumTopicHistory),
                    true,
                    client_id(),
                ))
            }),
            TopicListMsg::MuteFor(id, seconds) => {
                self.change(id, &sender, move |topic| {
                    let mut settings = topic.notification_settings;
                    settings.use_default_mute_for = false;
                    settings.mute_for = seconds;
                    call(functions::set_forum_topic_notification_settings(
                        topic.info.chat_id,
                        topic.info.forum_topic_id,
                        settings,
                        client_id(),
                    ))
                });
            }
            TopicListMsg::Edit(id) => {
                if let Some(topic) = self.topic(id) {
                    editor::present(root, topic.info.chat_id, Some(topic.info.clone()), |_| {});
                }
            }
            TopicListMsg::CopyLink(id) => {
                if let Some(topic) = self.topic(id) {
                    let request = functions::get_forum_topic_link(
                        topic.info.chat_id,
                        topic.info.forum_topic_id,
                        client_id(),
                    );
                    let (clipboard, input) = (root.clipboard(), sender.clone());
                    relm4::spawn_local(async move {
                        input.input(TopicListMsg::Toast(match call(request).await {
                            Ok(MessageLink::MessageLink(link)) => {
                                clipboard.set_text(&link.link);
                                gettext("Link copied")
                            }
                            Err(error) => error.to_string(),
                        }));
                    });
                }
            }
            TopicListMsg::AskDelete(id) => {
                let input = sender.input_sender().clone();
                confirm(
                    root,
                    &gettext("Delete Topic?"),
                    &gettext("All of its messages will be deleted for everyone."),
                    &gettext("_Delete"),
                    move || input.emit(TopicListMsg::Delete(id)),
                );
            }
            TopicListMsg::Delete(id) => {
                self.change(id, &sender, |topic| {
                    call(functions::delete_forum_topic(
                        topic.info.chat_id,
                        topic.info.forum_topic_id,
                        client_id(),
                    ))
                });
                self.mark_stale(id as i32, &sender);
            }
            TopicListMsg::Back => {
                let _ = sender.output(TopicListOutput::Back);
            }
            TopicListMsg::Toast(text) => {
                let _ = sender.output(TopicListOutput::Toast(text));
            }
        }
        self.update_view(widgets, sender);
    }
}

impl TopicList {
    fn open(&mut self, chat_id: i64, sender: &ComponentSender<Self>) {
        if self.chat_id == Some(chat_id) {
            return;
        }
        self.chat_id = Some(chat_id);
        self.epoch += 1;
        self.open_id = None;
        self.topics = Topics::default();
        self.rows.clear();
        self.show_group();
        self.load(Offset::default(), sender);
    }

    fn show_group(&mut self) {
        let store = self.store.borrow();
        let Some(chat) = self.chat_id.and_then(|id| store.chats.get(&id)) else {
            return;
        };
        self.name = store.display_title(chat);
        bind_avatar(
            &self.avatar,
            &self.avatar_file,
            &self.name,
            store::chat_photo(chat),
            None,
        );
        self.can_create = store.can_create_topics(chat);
    }

    fn load(&mut self, offset: Offset, sender: &ComponentSender<Self>) {
        let Some(chat_id) = self.chat_id else {
            return;
        };
        self.is_loading = true;
        let (epoch, input) = (self.epoch, sender.input_sender().clone());
        relm4::spawn_local(async move {
            input.emit(TopicListMsg::Loaded {
                epoch,
                is_first: offset == Offset::default(),
                page: load_page(chat_id, offset).await,
            });
        });
    }

    fn on_page(
        &mut self,
        is_first: bool,
        page: Result<Page, TdError>,
        sender: &ComponentSender<Self>,
    ) {
        self.is_loading = false;
        let page = match page {
            Ok(page) => page,
            Err(error) => {
                let _ = sender.output(TopicListOutput::Toast(error.to_string()));
                return;
            }
        };
        if is_first {
            self.topics = Topics::default();
        }
        self.offset = page.next;
        for topic in page.topics {
            self.topics.set(topic);
        }
        self.show_rows();
        self.complete_albums(sender);
    }

    /// For the topics that end with an album.
    fn complete_albums(&self, sender: &ComponentSender<Self>) {
        for (order, topic) in self.topics.shown() {
            let Some(last) = &topic.last_message else {
                continue;
            };
            let (input, id) = (sender.input_sender().clone(), topic.info.forum_topic_id);
            albums::ask(&self.store, last, order, move || {
                input.emit(TopicListMsg::AlbumFound(id));
            });
        }
    }

    fn on_update(&mut self, update: &Update, sender: &ComponentSender<Self>) {
        let Some(chat_id) = self.chat_id else {
            return;
        };
        match self.topics.apply(chat_id, update) {
            Change::None => {}
            Change::Row(id) => self.show_row(id),
            Change::Stale(id) => self.mark_stale(id, sender),
            Change::List => {
                self.is_list_stale = true;
                self.refresh_later(sender);
            }
        }
    }

    fn mark_stale(&mut self, topic_id: i32, sender: &ComponentSender<Self>) {
        self.stale.insert(topic_id);
        self.refresh_later(sender);
    }

    fn refresh_later(&mut self, sender: &ComponentSender<Self>) {
        if std::mem::replace(&mut self.is_refresh_due, true) {
            return;
        }
        let (epoch, input) = (self.epoch, sender.input_sender().clone());
        glib::timeout_add_local_once(REFRESH_DELAY, move || {
            input.emit(TopicListMsg::Refresh(epoch));
        });
    }

    fn refresh(&mut self, sender: &ComponentSender<Self>) {
        let stale = std::mem::take(&mut self.stale);
        if std::mem::take(&mut self.is_list_stale) {
            self.load(Offset::default(), sender);
            return;
        }
        for topic_id in stale {
            self.fetch(topic_id, false, sender);
        }
    }

    fn fetch(&self, topic_id: i32, opens: bool, sender: &ComponentSender<Self>) {
        let Some(chat_id) = self.chat_id else {
            return;
        };
        let (epoch, input) = (self.epoch, sender.input_sender().clone());
        relm4::spawn_local(async move {
            let request = functions::get_forum_topic(chat_id, topic_id, client_id());
            let topic = call(request)
                .await
                .map(|OneTopic::ForumTopic(topic)| Box::new(topic));
            let is_found = topic.is_ok();
            input.emit(TopicListMsg::Refreshed {
                epoch,
                topic_id,
                topic,
            });
            if opens && is_found {
                input.emit(TopicListMsg::Made(topic_id));
            }
        });
    }

    fn show_rows(&mut self) {
        let rows: Vec<ChatRow> = self
            .topics
            .shown()
            .filter_map(|(order, topic)| self.row(order, topic))
            .collect();
        self.rows.clear();
        self.rows.extend_from_iter(rows);
        self.select_open();
    }

    /// Takes the row to its new place too; removes it when the topic is gone or hidden.
    fn show_row(&mut self, topic_id: i32) {
        let row = self
            .topics
            .shown()
            .find(|(_, topic)| topic.info.forum_topic_id == topic_id)
            .and_then(|(order, topic)| self.row(order, topic));
        if let Some(position) = self.rows.find(|row| row.id == i64::from(topic_id)) {
            self.rows.remove(position);
        }
        if let Some(row) = row {
            self.rows.append(row);
        }
        self.select_open();
    }

    fn row(&self, order: i64, topic: &ForumTopic) -> Option<ChatRow> {
        let store = self.store.borrow();
        let chat = store.chats.get(&topic.info.chat_id)?;
        let place = as_chat(chat, topic);
        let powers = Powers::over(&store, chat, topic);
        let mut row = ChatRow::of(&store, &place, order, topic.is_pinned, None);
        row.id = i64::from(topic.info.forum_topic_id);
        row.tile.title.clone_from(&topic.info.name);
        row.tile.identity = None;
        row.tile.photo = None;
        row.tile.is_online = false;
        row.topic = Some(TopicPart {
            mark: TopicMark::of(&topic.info),
            is_closed: topic.info.is_closed,
        });
        row.menu = Some(menu::entries(topic, row.is_muted, powers).into());
        Some(row)
    }

    fn topic(&self, id: i64) -> Option<&ForumTopic> {
        self.topics.get(i32::try_from(id).ok()?)
    }

    fn selected_id(&self) -> Option<i32> {
        let position = self.rows.selection_model.selected();
        let row = self.rows.get_visible(position)?;
        i32::try_from(row.borrow().id).ok()
    }

    fn select_open(&self) {
        let model = &self.rows.selection_model;
        let position = self.open_id.and_then(|id| {
            (0..model.n_items()).find(|&i| {
                self.rows
                    .get_visible(i)
                    .is_some_and(|row| row.borrow().id == i64::from(id))
            })
        });
        model.set_selected(position.unwrap_or(gtk::INVALID_LIST_POSITION));
    }

    fn open_topic(&self, sender: &ComponentSender<Self>) {
        if let Some(topic) = self.open_id.and_then(|id| self.topics.get(id)) {
            let _ = sender.output(TopicListOutput::Open(Box::new(topic.clone())));
        }
    }

    /// Sends a request about a topic; an update tells when it took effect.
    fn change<F: Future<Output = Result<(), TdError>> + 'static>(
        &self,
        id: i64,
        sender: &ComponentSender<Self>,
        request: impl FnOnce(ForumTopic) -> F,
    ) {
        if let Some(topic) = self.topic(id) {
            run(sender, request(topic.clone()));
        }
    }

    fn hide_general(&self, is_hidden: bool, sender: &ComponentSender<Self>) {
        if let Some(chat_id) = self.chat_id {
            let request =
                functions::toggle_general_forum_topic_is_hidden(chat_id, is_hidden, client_id());
            run(sender, call(request));
        }
    }

    fn show_menu(&self, root: &gtk::Box, button: &gtk::Button, sender: &ComponentSender<Self>) {
        let can_manage = {
            let store = self.store.borrow();
            let chat = self.chat_id.and_then(|id| store.chats.get(&id));
            chat.is_some_and(|chat| store.can_manage_topics(chat))
        };
        let entry = |label, action| MenuEntry {
            label,
            action,
            target: None,
        };
        let mut entries = vec![
            entry(gettext("Group Info"), "topics.info"),
            entry(gettext("View as Messages"), "topics.messages"),
        ];
        if can_manage && self.topics.is_general_hidden() {
            entries.push(entry(gettext("Show “General”"), "topics.general"));
        }
        let menu = gio::Menu::new();
        fill_menu(&menu, &entries);
        let input = sender.input_sender().clone();
        let actions = plain_actions(menu::GROUP_ACTIONS, move |msg| input.emit(msg));
        let corner = gtk::graphene::Point::new(0.0, button.height() as f32);
        let Some(place) = button.compute_point(root, &corner) else {
            return;
        };
        let (x, y) = (f64::from(place.x()), f64::from(place.y()));
        popup_menu(Some(root.upcast_ref()), &menu, x, y, &|menu: &MenuParts| {
            menu.popover.insert_action_group("topics", Some(&actions));
        });
    }
}

async fn load_page(chat_id: i64, offset: Offset) -> Result<Page, TdError> {
    let request = functions::get_forum_topics(
        chat_id,
        String::new(),
        0,
        false,
        false,
        offset.date,
        offset.message_id,
        offset.topic_id,
        PAGE_SIZE,
        client_id(),
    );
    let ForumTopics::ForumTopics(found) = call(request).await?;
    let next = Offset {
        date: found.next_offset_date,
        message_id: found.next_offset_message_id,
        topic_id: found.next_offset_forum_topic_id,
    };
    Ok(Page {
        next: (!found.topics.is_empty() && next != Offset::default()).then_some(next),
        topics: found.topics,
    })
}

/// The group as it would be with only this topic in it, so that a row, its receipts and its
/// draft work the same for both.
fn as_chat(chat: &Chat, topic: &ForumTopic) -> Chat {
    let mut settings = topic.notification_settings.clone();
    if settings.use_default_mute_for {
        settings = chat.notification_settings.clone();
    }
    Chat {
        last_message: topic.last_message.clone(),
        draft_message: topic.draft_message.clone(),
        unread_count: topic.unread_count,
        unread_mention_count: topic.unread_mention_count,
        unread_reaction_count: topic.unread_reaction_count,
        is_marked_as_unread: false,
        last_read_inbox_message_id: topic.last_read_inbox_message_id,
        last_read_outbox_message_id: topic.last_read_outbox_message_id,
        notification_settings: settings,
        ..chat.clone()
    }
}

fn run(
    sender: &ComponentSender<TopicList>,
    request: impl Future<Output = Result<(), TdError>> + 'static,
) {
    let input = sender.input_sender().clone();
    relm4::spawn_local(async move {
        if let Err(error) = request.await {
            input.emit(TopicListMsg::Toast(error.to_string()));
        }
    });
}
