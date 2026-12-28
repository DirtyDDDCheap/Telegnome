mod found;
pub mod request;
mod row;
mod sender_picker;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::{gdk, glib};
use relm4::{Component, ComponentParts, ComponentSender, gtk};
use tdlib_rs::enums::{ChatType, MessageSender, MessageTopic, ReactionType, SavedMessagesTags};
use tdlib_rs::functions;
use tdlib_rs::types::SavedMessagesTag;

use crate::components::filter_button::FilterButton;
use crate::components::range_calendar::RangeCalendar;
use crate::features::reactions::tags::Strip;
use crate::libs::day_range::DayRange;
use crate::libs::format;
use crate::libs::tdlib;
use crate::modules::store::{SharedStore, is_group};
use found::Found;
use request::{Page, Search};
use row::{Author, SearchResultRow};
use sender_picker::SenderPicker;

/// The next page is asked for this many results before the end.
const LOAD_AHEAD: u32 = 8;

pub struct ChatSearch {
    store: SharedStore,
    chat_id: Option<i64>,
    is_active: bool,
    search: Search,
    /// Goes up with every search: older answers are dropped.
    run: u32,
    /// Where the next page starts; `None` while it loads and after the last one.
    next_from: Option<i64>,
    /// How many messages match, where Telegram counts them.
    total: Option<i32>,
    found: Found,
    /// The first page is there, maybe an empty one.
    has_answer: bool,
    /// The results show; picking one leaves only the bar.
    is_open: bool,
    /// The result that the chat shows.
    place: Option<u32>,
    /// What the page was told about the panel, and in which run.
    told: (bool, u32),
    from: FilterButton,
    senders: SenderPicker,
    dates: FilterButton,
    calendar: RangeCalendar,
    go_to_day: gtk::Button,
    /// Those of Saved Messages, for Premium users.
    tags: Vec<SavedMessagesTag>,
    strip: Strip,
}

#[derive(Debug)]
pub enum ChatSearchMsg {
    /// A chat, or one topic of it.
    Open(i64, Option<MessageTopic>),
    Activate(bool),
    /// The bar is open already: back to typing.
    Focus,
    /// Opened or closed, maybe by its own Escape.
    BarChanged,
    Search(String),
    From(Option<MessageSender>),
    Days(Option<DayRange>),
    Tag(Option<ReactionType>),
    /// The tags or their names may have changed.
    TagsChanged,
    Toast(String),
    /// Backspace in the empty field takes the last filter away.
    RemoveFilter,
    /// Show the picked day in the chat instead of searching in it.
    GoToDay,
    /// The results reached their end: the next page, if any.
    LoadMore,
    ResultPicked(u32),
    /// The next match up in the chat, or down.
    Step {
        is_older: bool,
    },
    /// In the open list down is the next row, which is older; in the chat older is up.
    Arrow {
        is_down: bool,
    },
    /// Enter: the marked result, or the next match.
    Enter {
        is_older: bool,
    },
    OpenList,
    CloseList,
    ToggleList,
    /// Whether the window has room for the panel beside the chat.
    Dock(bool),
}

#[derive(Debug)]
pub enum ChatSearchOutput {
    JumpTo(i64),
    Closed,
    /// What the messages should mark; empty ends it.
    Query(String),
    /// Whether the panel beside the chat should show the results.
    Panel(bool),
    Toast(String),
}

#[derive(Debug)]
pub enum ChatSearchCmd {
    Found {
        run: u32,
        is_first: bool,
        page: Page,
    },
    Day(Result<Option<i64>, String>),
    Tags {
        chat_id: i64,
        tags: Vec<SavedMessagesTag>,
    },
    Failed {
        run: u32,
        error: String,
    },
}

#[relm4::component(pub)]
impl Component for ChatSearch {
    type Init = SharedStore;
    type Input = ChatSearchMsg;
    type Output = ChatSearchOutput;
    type CommandOutput = ChatSearchCmd;

    view! {
        #[name = "bar"]
        gtk::SearchBar {
            connect_search_mode_enabled_notify[sender] => move |_| {
                sender.input(ChatSearchMsg::BarChanged);
            },

            #[wrap(Some)]
            set_child = &gtk::Box {
                set_orientation: gtk::Orientation::Vertical,

                gtk::Box {
                add_css_class: "search-line",
                set_spacing: 4,

                #[name = "entry"]
                gtk::SearchEntry {
                    add_css_class: "in-card",
                    set_placeholder_text: Some(&gettext("Search messages")),
                    set_hexpand: true,
                    connect_search_changed[sender] => move |entry| {
                        sender.input(ChatSearchMsg::Search(entry.text().into()));
                    },
                    add_controller = gtk::EventControllerKey {
                        set_propagation_phase: gtk::PropagationPhase::Capture,
                        connect_key_pressed[sender] => move |keys, key, _, state| {
                            if let Some(msg) = key_of(key, state) {
                                sender.input(msg);
                                return glib::Propagation::Stop;
                            }
                            let entry = keys.widget().and_downcast::<gtk::SearchEntry>();
                            if key == gdk::Key::BackSpace
                                && entry.is_some_and(|entry| entry.text().is_empty())
                            {
                                sender.input(ChatSearchMsg::RemoveFilter);
                            }
                            glib::Propagation::Proceed
                        },
                    },
                    add_controller = gtk::GestureClick {
                        set_propagation_phase: gtk::PropagationPhase::Capture,
                        connect_pressed[sender] => move |_, _, _, _| {
                            sender.input(ChatSearchMsg::OpenList);
                        },
                    },
                },

                gtk::Button {
                    add_css_class: "flat",
                    add_css_class: "numeric",
                    add_css_class: "search-count",
                    set_focus_on_click: false,
                    set_tooltip_text: Some(&gettext("Show Results")),
                    #[watch]
                    set_visible: model.place.is_some(),
                    #[watch]
                    set_label: &model.count(),
                    connect_clicked => ChatSearchMsg::ToggleList,
                },

                gtk::Button {
                    add_css_class: "flat",
                    set_icon_name: "ggram-up-symbolic",
                    set_focus_on_click: false,
                    set_tooltip_text: Some(&gettext("Older Match")),
                    #[watch]
                    set_visible: model.place.is_some(),
                    #[watch]
                    set_sensitive: model.next_place(true).is_some(),
                    connect_clicked => ChatSearchMsg::Step { is_older: true },
                },

                gtk::Button {
                    add_css_class: "flat",
                    set_icon_name: "ggram-down-symbolic",
                    set_focus_on_click: false,
                    set_tooltip_text: Some(&gettext("Newer Match")),
                    #[watch]
                    set_visible: model.place.is_some(),
                    #[watch]
                    set_sensitive: model.next_place(false).is_some(),
                    connect_clicked => ChatSearchMsg::Step { is_older: false },
                },

                append: &model.from.root,
                append: &model.dates.root,
                },

                append: &model.strip.root,
            },
        }
    }

    fn init(
        store: SharedStore,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let (picks, ends) = (sender.input_sender().clone(), sender.input_sender().clone());
        let found = Found::new(
            move |position| picks.emit(ChatSearchMsg::ResultPicked(position)),
            move || ends.emit(ChatSearchMsg::LoadMore),
        );

        let input = sender.input_sender().clone();
        let senders = SenderPicker::new(store.clone(), move |member| {
            input.emit(ChatSearchMsg::From(Some(member)));
        });
        let input = sender.input_sender().clone();
        let from = FilterButton::new(
            "ggram-person-symbolic",
            &gettext("Search by Member"),
            &senders.popover,
            move || input.emit(ChatSearchMsg::From(None)),
        );
        let input = sender.input_sender().clone();
        let calendar = RangeCalendar::new(move |days| {
            input.emit(ChatSearchMsg::Days(Some(days)));
        });
        let go_to_day = gtk::Button::builder()
            .label(gettext("Show Day in Chat"))
            .css_classes(["preset", "suggested-action"])
            .build();
        let input = sender.input_sender().clone();
        go_to_day.connect_clicked(move |_| input.emit(ChatSearchMsg::GoToDay));
        calendar.root.append(&go_to_day);
        let input = sender.input_sender().clone();
        let dates = FilterButton::new(
            "ggram-calendar-symbolic",
            &gettext("Search by Date"),
            &gtk::Popover::builder().child(&calendar.root).build(),
            move || input.emit(ChatSearchMsg::Days(None)),
        );

        let (picks, errors) = (sender.input_sender().clone(), sender.input_sender().clone());
        let strip = Strip::new(
            move |tag| picks.emit(ChatSearchMsg::Tag(tag)),
            move |error| errors.emit(ChatSearchMsg::Toast(error)),
        );

        let model = ChatSearch {
            store,
            chat_id: None,
            is_active: false,
            search: Search::default(),
            run: 0,
            next_from: None,
            total: None,
            found,
            has_answer: false,
            is_open: false,
            place: None,
            told: (false, 0),
            from,
            senders,
            dates,
            calendar,
            go_to_day,
            tags: Vec::new(),
            strip,
        };
        model.show_filters();
        let widgets = view_output!();
        root.connect_entry(&widgets.entry);

        ComponentParts { model, widgets }
    }

    fn update_with_view(
        &mut self,
        widgets: &mut Self::Widgets,
        msg: ChatSearchMsg,
        sender: ComponentSender<Self>,
        _root: &Self::Root,
    ) {
        match msg {
            ChatSearchMsg::Open(chat_id, topic) => {
                self.chat_id = Some(chat_id);
                self.search.topic = topic;
                self.senders.set_chat(chat_id);
                let store = self.store.borrow();
                let chat = store.chats.get(&chat_id);
                self.from.root.set_visible(chat.is_some_and(is_group));
            }
            ChatSearchMsg::Activate(is_active) => {
                self.is_active = is_active;
                if is_active {
                    Self::open_bar(widgets);
                    self.load_tags(&sender);
                    // A tag may have been picked before the bar was open.
                    if !self.search.is_empty() {
                        self.run(&sender);
                    }
                } else {
                    widgets.bar.set_search_mode(false);
                    widgets.entry.set_text("");
                    self.clear(&sender);
                    self.strip.root.set_visible(false);
                }
            }
            ChatSearchMsg::Tag(tag) => {
                self.search.tag = tag;
                self.show_tags();
                widgets.entry.grab_focus();
                if self.is_active {
                    self.run(&sender);
                }
            }
            ChatSearchMsg::TagsChanged => {
                if self.is_active {
                    self.load_tags(&sender);
                }
            }
            ChatSearchMsg::Toast(text) => {
                let _ = sender.output(ChatSearchOutput::Toast(text));
            }
            ChatSearchMsg::Focus => {
                widgets.entry.grab_focus();
            }
            ChatSearchMsg::LoadMore => {
                if let Some(from) = self.next_from.take() {
                    self.request(from, &sender);
                }
            }
            ChatSearchMsg::BarChanged => {
                // Asked now: the bar may have changed again since then.
                let is_active = widgets.bar.is_search_mode();
                if is_active == self.is_active {
                    return;
                }

                self.is_active = is_active;
                if !is_active {
                    widgets.entry.set_text("");
                    self.clear(&sender);
                    let _ = sender.output(ChatSearchOutput::Closed);
                }
            }
            ChatSearchMsg::Search(query) => {
                let asked = self.from.root.is_visible().then(|| without_from(&query));
                if let Some(rest) = asked.flatten() {
                    // The change comes back here as the next search.
                    widgets.entry.set_text(rest);
                    self.from.open();
                    return;
                }
                self.search.query = query;
                self.is_open = true;
                self.run(&sender);
            }
            ChatSearchMsg::From(member) => {
                self.search.sender = member;
                self.from.close();
                widgets.entry.grab_focus();
                self.show_filters();
                self.run(&sender);
            }
            ChatSearchMsg::Days(days) => {
                if days.is_none() {
                    self.calendar.show(None);
                    widgets.entry.grab_focus();
                }
                self.search.days = days;
                self.show_filters();
                self.run(&sender);
            }
            ChatSearchMsg::RemoveFilter => {
                if self.search.days.is_some() {
                    sender.input(ChatSearchMsg::Days(None));
                } else if self.search.sender.is_some() {
                    sender.input(ChatSearchMsg::From(None));
                } else if self.search.tag.is_some() {
                    sender.input(ChatSearchMsg::Tag(None));
                }
            }
            ChatSearchMsg::GoToDay => {
                self.dates.close();
                if let (Some(chat_id), Some(days)) = (self.chat_id, self.search.days.clone()) {
                    sender.oneshot_command(async move {
                        let found = request::first_message_of(chat_id, &days).await;
                        ChatSearchCmd::Day(found.map_err(|error| error.to_string()))
                    });
                }
            }
            ChatSearchMsg::ResultPicked(position) => {
                self.is_open = false;
                self.go_to(position, &sender);
            }
            ChatSearchMsg::Step { is_older } => {
                if let Some(place) = self.next_place(is_older) {
                    self.is_open &= widgets.entry.has_focus();
                    self.go_to(place, &sender);
                }
            }
            ChatSearchMsg::Arrow { is_down } => {
                let is_in_list = self.is_open || self.found.is_docked();
                let is_older = is_down == is_in_list;
                sender.input(ChatSearchMsg::Step { is_older });
            }
            ChatSearchMsg::Enter { is_older } => {
                if self.is_open && !self.found.is_docked() {
                    self.is_open = false;
                } else {
                    sender.input(ChatSearchMsg::Step { is_older });
                }
            }
            ChatSearchMsg::OpenList => self.is_open = true,
            ChatSearchMsg::CloseList => self.is_open = false,
            ChatSearchMsg::ToggleList if self.found.is_docked() => {
                // The stickers may have taken the place of the results.
                let _ = sender.output(ChatSearchOutput::Panel(true));
            }
            ChatSearchMsg::ToggleList => self.is_open = !self.is_open,
            ChatSearchMsg::Dock(is_docked) => {
                self.found.dock(is_docked);
                self.found.mark(self.place);
            }
        }
        self.show_list(&sender);

        self.update_view(widgets, sender);
    }

    fn update_cmd_with_view(
        &mut self,
        widgets: &mut Self::Widgets,
        cmd: ChatSearchCmd,
        sender: ComponentSender<Self>,
        _root: &Self::Root,
    ) {
        match cmd {
            ChatSearchCmd::Found {
                run,
                is_first,
                page,
            } => {
                if self.run == run && self.is_active {
                    self.next_from = (page.next != 0).then_some(page.next);
                    self.show(&page, is_first, &sender);
                }
            }
            ChatSearchCmd::Day(Ok(Some(message_id))) => {
                let _ = sender.output(ChatSearchOutput::Closed);
                let _ = sender.output(ChatSearchOutput::JumpTo(message_id));
            }
            ChatSearchCmd::Tags { chat_id, tags } => {
                if self.chat_id == Some(chat_id) && self.is_active {
                    self.tags = tags;
                    self.show_tags();
                }
            }
            ChatSearchCmd::Day(Ok(None)) => {
                let text = gettext("There are no messages from that day");
                let _ = sender.output(ChatSearchOutput::Toast(text));
            }
            ChatSearchCmd::Failed { run, error } => {
                if self.run == run {
                    let _ = sender.output(ChatSearchOutput::Toast(error));
                }
            }
            ChatSearchCmd::Day(Err(error)) => {
                let _ = sender.output(ChatSearchOutput::Toast(error));
            }
        }
        self.show_list(&sender);
        self.update_view(widgets, sender);
    }
}

impl ChatSearch {
    /// The card with the results: the chat page puts it over the chat.
    pub fn results(&self) -> gtk::Widget {
        self.found.card.clone().upcast()
    }

    /// The same for the panel beside the chat. Empty while the window has no room for it.
    pub fn panel(&self) -> gtk::Widget {
        self.found.panel.clone().upcast()
    }

    fn show_list(&mut self, sender: &ComponentSender<Self>) {
        self.found
            .show(self.is_active && self.has_answer, self.is_open);
        let told = (self.is_active && !self.search.is_empty(), self.run);
        if self.told != told {
            self.told = told;
            let _ = sender.output(ChatSearchOutput::Panel(told.0));
        }
    }

    /// "2 of 31"; "2 of 50+" while nobody knows how many there are.
    fn count(&self) -> String {
        let known = self.found.rows.len();
        let total = match self.total {
            Some(total) => format::grouped(total.max(known as i32)),
            None if self.next_from.is_some() => format!("{known}+"),
            None => known.to_string(),
        };
        gettext("{position} of {total}")
            .replace(
                "{position}",
                &(self.place.unwrap_or_default() + 1).to_string(),
            )
            .replace("{total}", &total)
    }

    fn next_place(&self, is_older: bool) -> Option<u32> {
        let place = self.place?;
        if is_older {
            Some(place + 1).filter(|next| *next < self.found.rows.len())
        } else {
            place.checked_sub(1)
        }
    }

    /// Shows a result in the chat.
    fn go_to(&mut self, position: u32, sender: &ComponentSender<Self>) {
        let Some(row) = self.found.rows.get_visible(position) else {
            return;
        };
        self.place = Some(position);
        self.found.mark(self.place);
        let _ = sender.output(ChatSearchOutput::JumpTo(row.borrow().message_id));
        if position + LOAD_AHEAD >= self.found.rows.len() {
            sender.input(ChatSearchMsg::LoadMore);
        }
    }

    pub fn tag_strip(&self) -> gtk::Widget {
        self.strip.root.clone().upcast()
    }

    /// Whatever had the focus may be gone once the results show, and the list would take it over
    /// and with it pick a result.
    fn open_bar(widgets: &ChatSearchWidgets) {
        widgets.bar.set_search_mode(true);
        widgets.entry.grab_focus();
    }

    fn load_tags(&self, sender: &ComponentSender<Self>) {
        let store = self.store.borrow();
        let chat = self.chat_id.and_then(|id| store.chats.get(&id));
        let Some(chat) = chat.filter(|chat| store.is_saved_messages(chat) && store.is_premium())
        else {
            return;
        };
        let chat_id = chat.id;
        let saved_id = match &self.search.topic {
            Some(MessageTopic::SavedMessages(saved)) => saved.saved_messages_topic_id,
            _ => 0,
        };
        sender.oneshot_command(async move {
            let request = functions::get_saved_messages_tags(saved_id, tdlib::client_id());
            let tags = match request.await {
                Ok(SavedMessagesTags::SavedMessagesTags(found)) => found.tags,
                Err(_) => Vec::new(),
            };
            ChatSearchCmd::Tags { chat_id, tags }
        });
    }

    /// Those of one saved chat come without their names.
    fn show_tags(&self) {
        let store = self.store.borrow();
        let tags: Vec<SavedMessagesTag> = self
            .tags
            .iter()
            .map(|tag| SavedMessagesTag {
                label: match store.saved.tag_name(&tag.tag) {
                    Some(name) => name.to_owned(),
                    None => tag.label.clone(),
                },
                ..tag.clone()
            })
            .collect();
        self.strip.show(&tags, self.search.tag.as_ref());
    }

    fn clear(&mut self, sender: &ComponentSender<Self>) {
        self.search = Search {
            topic: self.search.topic.take(),
            ..Default::default()
        };
        self.tags.clear();
        self.show_tags();
        self.calendar.show(None);
        self.show_filters();
        self.clear_results(sender);
    }

    fn clear_results(&mut self, sender: &ComponentSender<Self>) {
        self.run += 1;
        self.next_from = None;
        self.found.rows.clear();
        (self.has_answer, self.place, self.total) = (false, None, None);
        let _ = sender.output(ChatSearchOutput::Query(String::new()));
    }

    fn show_filters(&self) {
        let store = self.store.borrow();
        let name = self.search.sender.as_ref().map(|s| store.sender_name(s));
        self.from.show(name.as_deref());
        let days = self.search.days.as_ref().map(DayRange::label);
        self.dates.show(days.as_deref());
        self.go_to_day.set_visible(days.is_some());
    }

    fn run(&mut self, sender: &ComponentSender<Self>) {
        if self.search.is_empty() {
            self.clear_results(sender);
            return;
        }

        self.run += 1;
        self.next_from = None;
        self.request(0, sender);
    }

    /// One page of results from the message `from`, or from the newest one.
    fn request(&self, from: i64, sender: &ComponentSender<Self>) {
        let Some(chat_id) = self.chat_id else {
            return;
        };
        let (run, search) = (self.run, self.search.clone());
        sender.oneshot_command(async move {
            match search.page(chat_id, from).await {
                Ok(page) => ChatSearchCmd::Found {
                    run,
                    is_first: from == 0,
                    page,
                },
                Err(error) => ChatSearchCmd::Failed {
                    run,
                    error: error.to_string(),
                },
            }
        });
    }

    fn show(&mut self, page: &Page, is_first: bool, sender: &ComponentSender<Self>) {
        let store = self.store.borrow();
        let chat = self.chat_id.and_then(|id| store.chats.get(&id));
        // All posts of a channel have its name.
        let has_authors = chat.is_some_and(|chat| match &chat.r#type {
            ChatType::Supergroup(group) => !group.is_channel,
            ChatType::BasicGroup(_) => true,
            ChatType::Private(_) | ChatType::Secret(_) => false,
        });
        let rows: Vec<SearchResultRow> = page
            .messages
            .iter()
            .map(|message| {
                let author = Author {
                    name: store.message_author(message),
                    photo: store.sender_photo(&message.sender_id).cloned(),
                };
                let query = &self.search.query;
                SearchResultRow::new(message, author, has_authors, query, self.found.docking())
            })
            .collect();
        drop(store);

        if is_first {
            self.found.rows.clear();
            self.total = page.total;
            self.has_answer = true;
            self.place = None;
        }
        self.found.rows.extend_from_iter(rows);
        if is_first {
            let query = self.search.query.clone();
            let _ = sender.output(ChatSearchOutput::Query(query));
            // As on macOS the chat goes to the newest match at once.
            self.go_to(0, sender);
        }
    }
}

/// What a key does in the field.
fn key_of(key: gdk::Key, state: gdk::ModifierType) -> Option<ChatSearchMsg> {
    let is_shift = state.contains(gdk::ModifierType::SHIFT_MASK);
    match key {
        gdk::Key::Up | gdk::Key::KP_Up => Some(ChatSearchMsg::Arrow { is_down: false }),
        gdk::Key::Down | gdk::Key::KP_Down => Some(ChatSearchMsg::Arrow { is_down: true }),
        gdk::Key::Return | gdk::Key::KP_Enter => Some(ChatSearchMsg::Enter {
            is_older: !is_shift,
        }),
        _ => None,
    }
}

/// The text before a typed "from:", which asks for the members as on macOS.
fn without_from(query: &str) -> Option<&str> {
    let typed = query.trim_end();
    [gettext("from:").as_str(), "from:"]
        .into_iter()
        .find_map(|word| typed.strip_suffix(word))
        .filter(|rest| rest.is_empty() || rest.ends_with(' '))
        .map(str::trim_end)
}
