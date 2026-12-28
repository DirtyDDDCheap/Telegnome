pub mod request;
mod row;
mod sender_picker;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::{gdk, glib};
use relm4::typed_view::list::TypedListView;
use relm4::{Component, ComponentParts, ComponentSender, adw, gtk};
use tdlib_rs::enums::{MessageSender, MessageTopic, ReactionType, SavedMessagesTags};
use tdlib_rs::functions;
use tdlib_rs::types::{Message, SavedMessagesTag};

use crate::components::filter_button::FilterButton;
use crate::components::range_calendar::RangeCalendar;
use crate::features::reactions::tags::Strip;
use crate::libs::day_range::DayRange;
use crate::libs::format;
use crate::libs::tdlib;
use crate::modules::message_body;
use crate::modules::store::{SharedStore, is_group};
use request::Search;
use row::SearchResultRow;
use sender_picker::SenderPicker;

pub struct ChatSearch {
    store: SharedStore,
    chat_id: Option<i64>,
    is_active: bool,
    search: Search,
    /// Goes up with every search: older answers are dropped.
    run: u32,
    /// Where the next page starts; `None` while it loads and after the last one.
    next_from: Option<i64>,
    results: TypedListView<SearchResultRow, gtk::SingleSelection>,
    no_results: adw::StatusPage,
    from: FilterButton,
    senders: SenderPicker,
    dates: FilterButton,
    calendar: RangeCalendar,
    go_to_day: gtk::Button,
    /// Those of Saved Messages, for Premium users.
    tags: Vec<SavedMessagesTag>,
    strip: Strip,
}

pub struct ChatSearchInit {
    pub store: SharedStore,
    /// Where the results page goes: the chat page's stack shows it in place of the history.
    pub results_page: gtk::Box,
}

#[derive(Debug)]
pub enum ChatSearchMsg {
    /// A chat, or one topic of it.
    Open(i64, Option<MessageTopic>),
    Activate(bool),
    /// The bar is open already: back to typing.
    Focus,
    BarChanged(bool),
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
}

#[derive(Debug)]
pub enum ChatSearchOutput {
    JumpTo(i64),
    Closed,
    /// The results page has rows to show.
    HasResults(bool),
    Toast(String),
}

#[derive(Debug)]
pub enum ChatSearchCmd {
    Found {
        run: u32,
        is_first: bool,
        messages: Vec<Message>,
        next_from: i64,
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
    type Init = ChatSearchInit;
    type Input = ChatSearchMsg;
    type Output = ChatSearchOutput;
    type CommandOutput = ChatSearchCmd;

    view! {
        #[name = "bar"]
        gtk::SearchBar {
            #[watch]
            set_search_mode: model.is_active,
            connect_search_mode_enabled_notify[sender] => move |bar| {
                sender.input(ChatSearchMsg::BarChanged(bar.is_search_mode()));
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
                        connect_key_pressed[sender] => move |keys, key, _, _| {
                            let entry = keys.widget().and_downcast::<gtk::SearchEntry>();
                            if key == gdk::Key::BackSpace
                                && entry.is_some_and(|entry| entry.text().is_empty())
                            {
                                sender.input(ChatSearchMsg::RemoveFilter);
                            }
                            glib::Propagation::Proceed
                        },
                    },
                },

                append: &model.from.root,
                append: &model.dates.root,
                },

                append: &model.strip.root,
            },
        }
    }

    fn init(
        init: ChatSearchInit,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let results = TypedListView::<SearchResultRow, gtk::SingleSelection>::new();
        results.selection_model.set_autoselect(false);
        results.selection_model.set_can_unselect(true);
        // Not the selection: a row that only gets the focus is selected too.
        let input = sender.input_sender().clone();
        results
            .view
            .connect_activate(move |_, position| input.emit(ChatSearchMsg::ResultPicked(position)));

        let no_results = adw::StatusPage::builder()
            .icon_name("ggram-search-symbolic")
            .title(gettext("No Results Found"))
            .description(gettext("Try a different search"))
            .build();
        results.view.add_css_class("navigation-sidebar");
        results.view.add_css_class("search-results");
        results.view.set_single_click_activate(true);
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&results.view)
            .build();
        let input = sender.input_sender().clone();
        scrolled.connect_edge_reached(move |_, edge| {
            if edge == gtk::PositionType::Bottom {
                input.emit(ChatSearchMsg::LoadMore);
            }
        });
        let page = gtk::Overlay::builder()
            .child(&scrolled)
            .hexpand(true)
            .vexpand(true)
            .build();
        page.add_overlay(&no_results);
        init.results_page.append(&page);

        let input = sender.input_sender().clone();
        let senders = SenderPicker::new(init.store.clone(), move |member| {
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
            store: init.store,
            chat_id: None,
            is_active: false,
            search: Search::default(),
            run: 0,
            next_from: None,
            results,
            no_results,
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
            ChatSearchMsg::BarChanged(is_active) => {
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
            ChatSearchMsg::ResultPicked(position) => self.pick_result(position, &*widgets, &sender),
        }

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
                messages,
                next_from,
            } => {
                if self.run == run && self.is_active {
                    self.show(&messages, is_first, &sender);
                    self.next_from = (next_from != 0).then_some(next_from);
                }
            }
            ChatSearchCmd::Day(Ok(Some(message_id))) => {
                self.leave(widgets, &sender);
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
        self.update_view(widgets, sender);
    }
}

impl ChatSearch {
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
        self.results.clear();
        self.no_results.set_visible(true);
        let _ = sender.output(ChatSearchOutput::HasResults(false));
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
                Ok((messages, next_from)) => ChatSearchCmd::Found {
                    run,
                    is_first: from == 0,
                    messages,
                    next_from,
                },
                Err(error) => ChatSearchCmd::Failed {
                    run,
                    error: error.to_string(),
                },
            }
        });
    }

    fn show(&mut self, messages: &[Message], is_first: bool, sender: &ComponentSender<Self>) {
        let store = self.store.borrow();
        let rows: Vec<SearchResultRow> = messages
            .iter()
            .map(|message| SearchResultRow {
                message_id: message.id,
                author: store.message_author(message),
                date: format!(
                    "{}, {}",
                    format::format_day(message.date),
                    format::format_time(message.date)
                ),
                text: message_body::formatted_snippet(&message_body::formatted_of(message)),
            })
            .collect();
        drop(store);

        if is_first {
            self.results.clear();
        }
        self.results.extend_from_iter(rows);
        self.no_results.set_visible(self.results.is_empty());
        let _ = sender.output(ChatSearchOutput::HasResults(true));
    }

    fn pick_result(
        &mut self,
        position: u32,
        widgets: &ChatSearchWidgets,
        sender: &ComponentSender<Self>,
    ) {
        let Some(message_id) = self
            .results
            .get_visible(position)
            .map(|item| item.borrow().message_id)
        else {
            return;
        };

        self.leave(widgets, sender);
        let _ = sender.output(ChatSearchOutput::JumpTo(message_id));
    }

    fn leave(&mut self, widgets: &ChatSearchWidgets, sender: &ComponentSender<Self>) {
        self.is_active = false;
        widgets.entry.set_text("");
        self.clear(sender);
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
