pub mod collect;
mod people;
pub mod row;

use gettextrs::gettext;
use std::time::Duration;

use relm4::adw::prelude::*;
use relm4::gtk::{gio, glib};
use relm4::{ComponentParts, ComponentSender, SimpleComponent, adw, gtk};
use tdlib_rs::enums::{
    self, ChatList, FoundMessages, SearchMessagesChatTypeFilter, SearchMessagesFilter,
    TopChatCategory,
};
use tdlib_rs::functions;
use tdlib_rs::types::Message;

use super::quick_switcher::written_most;
use super::{RowKey, SelectDirection};
use crate::components::chat_tile::skeleton_rows;
use crate::components::filter_button::FilterButton;
use crate::components::range_calendar::RangeCalendar;
use crate::components::widgets::{IdAction, MenuEntry, add_context_menu, fill_menu, id_actions};
use crate::libs::day_range::DayRange;
use crate::libs::tdlib;
use crate::libs::tdlib::call;
use crate::modules::store::SharedStore;
use collect::{Answers, Entries, Found, Kind, Section};
use people::People;

const DEBOUNCE: Duration = Duration::from_millis(300);
const SEARCH_LIMIT: i32 = 50;
/// How many found chats the empty search offers.
const RECENT_LIMIT: i32 = 20;

pub struct GlobalSearch {
    store: SharedStore,
    list: ChatList,
    query: String,
    /// Bumped by every query, tab change and `Clear`: answers for an older id are dropped.
    search_id: u64,
    pending: usize,
    tab: SearchTab,
    /// The kind of chats whose messages are searched.
    chat_type: Option<SearchMessagesChatTypeFilter>,
    /// When the messages were sent.
    days: Option<DayRange>,
    dates: FilterButton,
    calendar: RangeCalendar,
    answers: Answers,
    people: People,
    /// Chats found before, shown below the people while nothing is typed.
    recent: Vec<i64>,
    /// Messages of a message tab, one per result row.
    hits: Vec<Message>,
    /// Offset of the next page of messages; empty once the last page is loaded.
    next_offset: String,
    results: gtk::ListBox,
    entries: Entries,
}

/// The tabs above the results: the chat search, or a global message search with a filter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchTab {
    Chats,
    Messages,
    Media,
    Links,
    Files,
    Music,
    Voice,
    Gifs,
}

impl SearchTab {
    pub const ALL: [SearchTab; 8] = [
        SearchTab::Chats,
        SearchTab::Messages,
        SearchTab::Media,
        SearchTab::Links,
        SearchTab::Files,
        SearchTab::Music,
        SearchTab::Voice,
        SearchTab::Gifs,
    ];

    fn label(self) -> String {
        match self {
            SearchTab::Chats => gettext("Chats"),
            SearchTab::Messages => gettext("Messages"),
            SearchTab::Media => gettext("Media"),
            SearchTab::Links => gettext("Links"),
            SearchTab::Files => gettext("Files"),
            SearchTab::Music => gettext("Music"),
            SearchTab::Voice => gettext("Voice"),
            SearchTab::Gifs => gettext("GIFs"),
        }
    }

    /// The `searchMessages` filter of a message tab; `None` for the chat search.
    fn filter(self) -> Option<SearchMessagesFilter> {
        match self {
            SearchTab::Chats => None,
            SearchTab::Messages => Some(SearchMessagesFilter::Empty),
            SearchTab::Media => Some(SearchMessagesFilter::PhotoAndVideo),
            SearchTab::Links => Some(SearchMessagesFilter::Url),
            SearchTab::Files => Some(SearchMessagesFilter::Document),
            SearchTab::Music => Some(SearchMessagesFilter::Audio),
            SearchTab::Voice => Some(SearchMessagesFilter::VoiceNote),
            SearchTab::Gifs => Some(SearchMessagesFilter::Animation),
        }
    }
}

#[derive(Debug)]
pub enum GlobalSearchMsg {
    Query(String),
    /// The chat list switched between the main list and the archive.
    ShowList(ChatList),
    Clear,
    Activate,
    Key(RowKey),
    SetTab(SearchTab),
    /// The position in the list of chat types.
    SetChatType(u32),
    SetDays(Option<DayRange>),
    /// The search was opened: load what it offers while nothing is typed.
    Suggest,
    People(Vec<i64>),
    Recent(Vec<i64>),
    ClearRecent,
    OpenPerson(i64),
    ForgetPerson(i64),
    ForgetRecent(i64),
    /// The results reached their end: the next page of messages, if any.
    LoadMore,
    Run(u64),
    Found {
        id: u64,
        kind: Kind,
        ids: Vec<i64>,
    },
    Messages {
        id: u64,
        messages: Vec<Message>,
        next_offset: String,
    },
    MessagesFailed {
        id: u64,
        error: String,
    },
    OpenResult(usize),
}

#[derive(Debug)]
pub enum GlobalSearchOutput {
    Open(i64),
    /// Open the chat and jump to the message.
    OpenMessage {
        chat_id: i64,
        message_id: i64,
    },
    Toast(String),
}

#[relm4::component(pub)]
impl SimpleComponent for GlobalSearch {
    type Init = SharedStore;
    type Input = GlobalSearchMsg;
    type Output = GlobalSearchOutput;

    view! {
        gtk::Box {
            set_orientation: gtk::Orientation::Vertical,
            set_hexpand: true,
            set_vexpand: true,

            gtk::ScrolledWindow {
                set_vscrollbar_policy: gtk::PolicyType::Never,
                set_hscrollbar_policy: gtk::PolicyType::External,
                #[watch]
                set_visible: !model.query.is_empty(),

                #[local_ref]
                tabs -> gtk::Box {
                    add_css_class: "search-filters",
                },
            },

            #[local_ref]
            people_root -> gtk::ScrolledWindow {
                #[watch]
                set_visible: model.query.is_empty(),
            },

            gtk::Box {
                add_css_class: "search-heading",
                set_spacing: 6,
                #[watch]
                set_visible: model.has_rows() || model.searches_messages(),

                gtk::Label {
                    add_css_class: "caption-heading",
                    set_xalign: 0.0,
                    set_hexpand: true,
                    #[watch]
                    set_label: &model.heading(),
                },

                gtk::DropDown::from_strings(&chat_types) {
                    add_css_class: "search-chat-type",
                    set_valign: gtk::Align::Center,
                    set_tooltip_text: Some(&gettext("Where to Search")),
                    #[watch]
                    set_visible: model.searches_messages(),
                    connect_selected_notify[sender] => move |list| {
                        sender.input(GlobalSearchMsg::SetChatType(list.selected()));
                    },
                },

                #[local_ref]
                dates_root -> gtk::Box {
                    #[watch]
                    set_visible: model.searches_messages(),
                },

                gtk::Button {
                    add_css_class: "flat",
                    add_css_class: "search-clear",
                    set_valign: gtk::Align::Center,
                    set_label: &gettext("Clear"),
                    #[watch]
                    set_visible: model.query.is_empty(),
                    connect_clicked => GlobalSearchMsg::ClearRecent,
                },
            },

            gtk::Overlay {
                set_vexpand: true,

                gtk::ScrolledWindow {
                    set_hscrollbar_policy: gtk::PolicyType::Never,
                    connect_edge_reached[sender] => move |_, edge| {
                        if edge == gtk::PositionType::Bottom {
                            sender.input(GlobalSearchMsg::LoadMore);
                        }
                    },

                    #[local_ref]
                    results -> gtk::ListBox {
                        add_css_class: "navigation-sidebar",
                        set_selection_mode: gtk::SelectionMode::Single,
                        connect_row_activated[sender] => move |_, row| {
                            if let Ok(index) = usize::try_from(row.index()) {
                                sender.input(GlobalSearchMsg::OpenResult(index));
                            }
                        },
                    },
                },

                add_overlay = &adw::StatusPage {
                    set_icon_name: Some("ggram-search-symbolic"),
                    set_title: &gettext("No Results Found"),
                    set_description: Some(&gettext("Try a different search")),
                    add_css_class: "compact",
                    #[watch]
                    set_visible: model.is_empty(),
                },

                add_overlay = &skeleton_rows() -> gtk::Box {
                    #[watch]
                    set_visible: model.is_loading(),
                },
            },
        }
    }

    fn init(
        store: SharedStore,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let tabs = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let mut first: Option<gtk::ToggleButton> = None;
        for tab in SearchTab::ALL {
            let pill = gtk::ToggleButton::builder().label(tab.label()).build();
            pill.set_group(first.as_ref());
            let sender = sender.clone();
            pill.connect_toggled(move |pill| {
                if pill.is_active() {
                    sender.input(GlobalSearchMsg::SetTab(tab));
                }
            });
            tabs.append(&pill);
            first.get_or_insert(pill);
        }
        if let Some(first) = first {
            first.set_active(true);
        }

        let results = gtk::ListBox::new();
        let entries = Entries::default();
        row::set_headers(&results, &entries, section_title);

        let input = sender.input_sender().clone();
        let calendar = RangeCalendar::new(move |days| {
            input.emit(GlobalSearchMsg::SetDays(Some(days)));
        });
        let input = sender.input_sender().clone();
        let dates = FilterButton::new(
            "ggram-calendar-symbolic",
            &gettext("Search by Date"),
            &gtk::Popover::builder().child(&calendar.root).build(),
            move || input.emit(GlobalSearchMsg::SetDays(None)),
        );

        let input = sender.input_sender().clone();
        let people = People::new(move |id| input.emit(GlobalSearchMsg::OpenPerson(id)));
        let input = sender.input_sender().clone();
        root.insert_action_group(
            "found",
            Some(&id_actions(&MENU_ACTIONS, move |msg| input.emit(msg))),
        );

        let model = GlobalSearch {
            store,
            list: ChatList::Main,
            query: String::new(),
            search_id: 0,
            pending: 0,
            tab: SearchTab::Chats,
            chat_type: None,
            days: None,
            dates,
            calendar,
            answers: Answers::default(),
            people,
            recent: Vec::new(),
            hits: Vec::new(),
            next_offset: String::new(),
            results: results.clone(),
            entries,
        };
        let chat_types = CHAT_TYPES.map(|(label, _)| label());
        let chat_types = chat_types.each_ref().map(String::as_str);
        let dates_root = &model.dates.root;
        let people_root = &model.people.root;
        let widgets = view_output!();

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: GlobalSearchMsg, sender: ComponentSender<Self>) {
        match msg {
            GlobalSearchMsg::SetDays(days) => {
                if days.is_none() {
                    self.calendar.show(None);
                }
                let label = days.as_ref().map(DayRange::label);
                self.dates.show(label.as_deref());
                self.days = days;
                self.search_again(&sender);
            }
            GlobalSearchMsg::Query(text) => self.search(text.trim().to_owned(), &sender),
            GlobalSearchMsg::ShowList(list) => self.list = list,
            GlobalSearchMsg::Clear => {
                self.reset();
                self.query.clear();
                self.recent.clear();
                self.days = None;
                self.calendar.show(None);
                self.dates.show(None);
            }
            GlobalSearchMsg::Activate => self.open_picked(&sender),
            GlobalSearchMsg::Key(key) => self.press(key, &sender),
            GlobalSearchMsg::SetTab(tab) => self.set_tab(tab, &sender),
            GlobalSearchMsg::SetChatType(position) => {
                let picked = CHAT_TYPES.get(position as usize);
                self.chat_type = picked.and_then(|(_, chat_type)| chat_type.clone());
                self.search_again(&sender);
            }
            GlobalSearchMsg::Suggest => {
                self.people.show(&self.store.borrow(), &[]);
                let sender = sender.clone();
                relm4::spawn_local(async move {
                    sender.input(GlobalSearchMsg::People(written_most().await));
                    let found = functions::search_recently_found_chats(
                        String::new(),
                        None,
                        RECENT_LIMIT,
                        tdlib::client_id(),
                    );
                    if let Ok(enums::Chats::Chats(chats)) = found.await {
                        sender.input(GlobalSearchMsg::Recent(chats.chat_ids));
                    }
                });
            }
            GlobalSearchMsg::People(ids) => self.people.show(&self.store.borrow(), &ids),
            GlobalSearchMsg::Recent(ids) => self.show_recent(ids),
            GlobalSearchMsg::OpenPerson(id) => {
                let sender = sender.clone();
                relm4::spawn_local(async move {
                    let _ = sender.output(match open_found(id, true).await {
                        Ok(chat_id) => GlobalSearchOutput::Open(chat_id),
                        Err(error) => GlobalSearchOutput::Toast(error),
                    });
                });
            }
            GlobalSearchMsg::ForgetPerson(id) => {
                let category = TopChatCategory::Users;
                forget(
                    functions::remove_top_chat(category, id, tdlib::client_id()),
                    &sender,
                );
            }
            GlobalSearchMsg::ForgetRecent(id) => forget(
                functions::remove_recently_found_chat(id, tdlib::client_id()),
                &sender,
            ),
            GlobalSearchMsg::ClearRecent => {
                tdlib::fire(functions::clear_recently_found_chats(tdlib::client_id()));
                self.show_recent(Vec::new());
            }
            GlobalSearchMsg::LoadMore => self.load_more(&sender),
            GlobalSearchMsg::Run(id) => self.run(id, &sender),
            GlobalSearchMsg::Found { id, kind, ids } => {
                if id != self.search_id {
                    return;
                }

                self.pending = self.pending.saturating_sub(1);
                self.answers.put(kind, ids);
                self.fill();
            }
            GlobalSearchMsg::Messages {
                id,
                messages,
                next_offset,
            } => {
                if id != self.search_id {
                    return;
                }

                self.pending = 0;
                self.append_messages(messages, next_offset);
            }
            GlobalSearchMsg::MessagesFailed { id, error } => {
                if id != self.search_id {
                    return;
                }

                self.pending = 0;
                let _ = sender.output(GlobalSearchOutput::Toast(error));
            }
            GlobalSearchMsg::OpenResult(index) => self.open_result(index, &sender),
        }
    }
}

const MENU_ACTIONS: [IdAction<GlobalSearchMsg>; 2] = [
    IdAction {
        name: "forget-person",
        msg: GlobalSearchMsg::ForgetPerson,
    },
    IdAction {
        name: "forget-recent",
        msg: GlobalSearchMsg::ForgetRecent,
    },
];

type ChatType = (fn() -> String, Option<SearchMessagesChatTypeFilter>);

const CHAT_TYPES: [ChatType; 4] = [
    (|| gettext("All Chats"), None),
    (
        || gettext("Private Chats"),
        Some(SearchMessagesChatTypeFilter::Private),
    ),
    (
        || gettext("Group Chats"),
        Some(SearchMessagesChatTypeFilter::Group),
    ),
    (
        || gettext("Channels"),
        Some(SearchMessagesChatTypeFilter::Channel),
    ),
];

fn section_title(section: Section) -> Option<String> {
    match section {
        Section::Chats => Some(gettext("Chats")),
        Section::Global => Some(gettext("Global Search")),
        Section::Recent | Section::Popular => None,
    }
}

impl GlobalSearch {
    fn searches_messages(&self) -> bool {
        self.tab != SearchTab::Chats && !self.query.is_empty()
    }

    fn has_rows(&self) -> bool {
        !self.entries.borrow().is_empty() || !self.hits.is_empty()
    }

    fn is_empty(&self) -> bool {
        !self.query.is_empty() && self.pending == 0 && !self.has_rows()
    }

    fn heading(&self) -> String {
        if self.query.is_empty() {
            return gettext("Recent");
        }
        if self.is_loading() {
            return String::new();
        }
        let (title, count) = if self.tab == SearchTab::Chats {
            (gettext("Chats · {count}"), self.entries.borrow().len())
        } else {
            (gettext("Messages · {count}"), self.hits.len())
        };
        title.replace("{count}", &count.to_string())
    }

    fn is_loading(&self) -> bool {
        self.pending > 0 && !self.has_rows()
    }

    fn reset(&mut self) {
        self.search_id += 1;
        self.pending = 0;
        self.answers = Answers::default();
        self.hits.clear();
        self.next_offset.clear();
        self.entries.borrow_mut().clear();
        self.results.remove_all();
    }

    fn search(&mut self, query: String, sender: &ComponentSender<Self>) {
        self.reset();
        self.query = query;
        if self.query.is_empty() {
            self.fill();
            return;
        }

        self.fill();
        let id = self.search_id;
        let sender = sender.clone();
        glib::timeout_add_local_once(DEBOUNCE, move || sender.input(GlobalSearchMsg::Run(id)));
    }

    /// A new tab runs the query again at once; the previous tab's answers are dropped.
    fn set_tab(&mut self, tab: SearchTab, sender: &ComponentSender<Self>) {
        if self.tab == tab {
            return;
        }

        self.tab = tab;
        self.search_again(sender);
    }

    fn search_again(&mut self, sender: &ComponentSender<Self>) {
        self.reset();
        if self.query.is_empty() {
            return;
        }

        self.fill();
        sender.input(GlobalSearchMsg::Run(self.search_id));
    }

    fn run(&mut self, id: u64, sender: &ComponentSender<Self>) {
        if id != self.search_id || self.query.is_empty() {
            return;
        }

        match self.tab.filter() {
            Some(filter) => self.request_messages(id, filter, sender),
            None => self.run_chats(id, sender),
        }
    }

    fn run_chats(&mut self, id: u64, sender: &ComponentSender<Self>) {
        self.pending = Kind::ALL.len();
        for kind in Kind::ALL {
            let query = self.query.clone();
            let sender = sender.clone();
            relm4::spawn_local(async move {
                let ids = collect::request(kind, query).await;
                sender.input(GlobalSearchMsg::Found { id, kind, ids });
            });
        }
    }

    /// One page of messages across all chats, from `next_offset`.
    fn request_messages(
        &mut self,
        id: u64,
        filter: SearchMessagesFilter,
        sender: &ComponentSender<Self>,
    ) {
        self.pending = 1;
        let query = self.query.clone();
        let offset = self.next_offset.clone();
        let chat_type = self.chat_type.clone();
        let (min_date, max_date) = self
            .days
            .as_ref()
            .map_or((0, 0), |days| (days.start(), days.end()));
        let sender = sender.clone();
        relm4::spawn_local(async move {
            let found = call(functions::search_messages(
                None,
                query,
                offset,
                SEARCH_LIMIT,
                Some(filter),
                chat_type,
                min_date,
                max_date,
                tdlib::client_id(),
            ))
            .await;
            match found {
                Ok(FoundMessages::FoundMessages(found)) => {
                    sender.input(GlobalSearchMsg::Messages {
                        id,
                        messages: found.messages,
                        next_offset: found.next_offset,
                    })
                }
                Err(error) => sender.input(GlobalSearchMsg::MessagesFailed {
                    id,
                    error: error.to_string(),
                }),
            }
        });
    }

    fn load_more(&mut self, sender: &ComponentSender<Self>) {
        let Some(filter) = self.tab.filter() else {
            return;
        };
        if self.pending > 0 || self.next_offset.is_empty() || self.query.is_empty() {
            return;
        }

        let id = self.search_id;
        self.request_messages(id, filter, sender);
    }

    fn append_messages(&mut self, messages: Vec<Message>, next_offset: String) {
        let store = self.store.borrow();
        for message in messages {
            let Some(row) = row::message_row(&store, &message, &self.query) else {
                continue;
            };
            self.results.append(&row);
            self.hits.push(message);
        }
        self.next_offset = next_offset;
    }

    fn fill(&mut self) {
        let store = self.store.borrow();
        let found = if self.query.is_empty() {
            let recent = self.recent.iter().map(|&id| Found {
                id,
                is_user: false,
                section: Section::Recent,
            });
            recent.collect()
        } else if self.tab == SearchTab::Chats {
            let lists = std::slice::from_ref(&self.list);
            self.answers.local = collect::local_matches(&store, lists, &self.query);
            self.answers.collect(&store)
        } else {
            return;
        };

        self.results.remove_all();
        let mut entries = Vec::with_capacity(found.len());
        for item in found {
            if let Some(row) = row::row(&store, item) {
                if item.section == Section::Recent {
                    add_recent_menu(&row, item.id);
                }
                self.results.append(&row);
                entries.push(item);
            }
        }
        *self.entries.borrow_mut() = entries;
    }

    /// The first one, unless the arrows picked another.
    fn open_picked(&self, sender: &ComponentSender<Self>) {
        let picked = self.results.selected_row();
        let index = picked.and_then(|row| usize::try_from(row.index()).ok());
        self.open_result(index.unwrap_or_default(), sender);
    }

    /// The focus stays in the search field.
    fn press(&mut self, key: RowKey, sender: &ComponentSender<Self>) {
        match key {
            RowKey::Highlight(direction) => {
                self.pick(direction, false, sender);
            }
            RowKey::OpenNeighbour(direction) => {
                if let Some(index) = self.pick(direction, true, sender) {
                    self.open_result(index, sender);
                }
            }
            RowKey::OpenHighlighted => self.open_picked(sender),
            RowKey::OpenAt(position) => self.open_result(position as usize, sender),
            RowKey::Unhighlight => {}
        }
    }

    fn pick(
        &mut self,
        direction: SelectDirection,
        wraps: bool,
        sender: &ComponentSender<Self>,
    ) -> Option<usize> {
        let count = if self.searches_messages() {
            self.hits.len()
        } else {
            self.entries.borrow().len()
        };
        let last = count.checked_sub(1)?;
        let picked = self.results.selected_row();
        let picked = picked.and_then(|row| usize::try_from(row.index()).ok());
        let next = match (direction, picked) {
            (SelectDirection::Next, None) => 0,
            (SelectDirection::Next, Some(index)) if index < last => index + 1,
            (SelectDirection::Next, Some(_)) if wraps => 0,
            (SelectDirection::Previous, Some(index)) if index > 0 => index - 1,
            (SelectDirection::Previous, Some(_)) if wraps => last,
            _ => return None,
        };
        let row = self.results.row_at_index(next as i32)?;
        self.results.select_row(Some(&row));
        if let Some(viewport) = self.results.parent().and_downcast::<gtk::Viewport>() {
            viewport.scroll_to(&row, None);
            // Its header would stay hidden above the first row.
            if next == 0
                && let Some(adjustment) = viewport.vadjustment()
            {
                adjustment.set_value(0.0);
            }
        }
        if next == last {
            self.load_more(sender);
        }
        Some(next)
    }

    fn open_result(&self, index: usize, sender: &ComponentSender<Self>) {
        if self.searches_messages() {
            if let Some(message) = self.hits.get(index) {
                let _ = sender.output(GlobalSearchOutput::OpenMessage {
                    chat_id: message.chat_id,
                    message_id: message.id,
                });
            }
            return;
        }

        let Some(&Found { id, is_user, .. }) = self.entries.borrow().get(index) else {
            return;
        };

        let sender = sender.clone();
        relm4::spawn_local(async move {
            let _ = sender.output(match open_found(id, is_user).await {
                Ok(chat_id) => {
                    tdlib::fire(functions::add_recently_found_chat(
                        chat_id,
                        tdlib::client_id(),
                    ));
                    GlobalSearchOutput::Open(chat_id)
                }
                Err(error) => GlobalSearchOutput::Toast(error),
            });
        });
    }

    fn show_recent(&mut self, ids: Vec<i64>) {
        self.recent = ids;
        if self.query.is_empty() {
            self.fill();
        }
    }
}

fn add_recent_menu(row: &gtk::ListBoxRow, chat_id: i64) {
    let menu = gio::Menu::new();
    fill_menu(
        &menu,
        &[MenuEntry {
            label: gettext("Remove From Recent"),
            action: "found.forget-recent",
            target: Some(chat_id),
        }],
    );
    add_context_menu(row, &menu);
}

fn forget(
    request: impl Future<Output = Result<(), tdlib_rs::types::Error>> + 'static,
    sender: &ComponentSender<GlobalSearch>,
) {
    let sender = sender.clone();
    relm4::spawn_local(async move {
        match call(request).await {
            Ok(()) => sender.input(GlobalSearchMsg::Suggest),
            Err(error) => {
                let _ = sender.output(GlobalSearchOutput::Toast(error.to_string()));
            }
        }
    });
}

/// The id of the found chat; a contact without one gets it now.
pub async fn open_found(id: i64, is_user: bool) -> Result<i64, String> {
    if !is_user {
        return Ok(id);
    }
    let chat = functions::create_private_chat(id, false, tdlib::client_id());
    let enums::Chat::Chat(chat) = call(chat).await.map_err(|error| error.to_string())?;
    Ok(chat.id)
}
