pub mod request;
mod row;
mod sender_picker;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::{gdk, glib};
use relm4::typed_view::list::TypedListView;
use relm4::{Component, ComponentParts, ComponentSender, adw, gtk};
use tdlib_rs::enums::MessageSender;
use tdlib_rs::types::Message;

use crate::components::filter_button::FilterButton;
use crate::components::range_calendar::RangeCalendar;
use crate::libs::day_range::DayRange;
use crate::libs::format;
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
}

pub struct ChatSearchInit {
    pub store: SharedStore,
    /// Where the results page goes: the chat page's stack shows it in place of the history.
    pub results_page: gtk::Box,
}

#[derive(Debug)]
pub enum ChatSearchMsg {
    /// A chat, or one topic of it.
    Open(i64, Option<i32>),
    Activate(bool),
    /// The bar is open already: back to typing.
    Focus,
    BarChanged(bool),
    Search(String),
    From(Option<MessageSender>),
    Days(Option<DayRange>),
    /// Backspace in the empty field takes the last filter away.
    RemoveFilter,
    /// Show the picked day in the chat instead of searching in it.
    GoToDay,
    /// The results reached their end: the next page, if any.
    LoadMore,
    ResultSelected,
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
        gtk::SearchBar {
            #[watch]
            set_search_mode: model.is_active,
            connect_search_mode_enabled_notify[sender] => move |bar| {
                sender.input(ChatSearchMsg::BarChanged(bar.is_search_mode()));
            },

            #[wrap(Some)]
            set_child = &gtk::Box {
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
        let selection_sender = sender.clone();
        results.selection_model.connect_selected_notify(move |_| {
            selection_sender.input(ChatSearchMsg::ResultSelected);
        });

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
            ChatSearchMsg::Open(chat_id, topic_id) => {
                self.chat_id = Some(chat_id);
                self.search.topic_id = topic_id;
                self.senders.set_chat(chat_id);
                let store = self.store.borrow();
                let chat = store.chats.get(&chat_id);
                self.from.root.set_visible(chat.is_some_and(is_group));
            }
            ChatSearchMsg::Activate(is_active) => {
                self.is_active = is_active;
                if !is_active {
                    widgets.entry.set_text("");
                    self.clear(&sender);
                }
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
            ChatSearchMsg::ResultSelected => self.pick_result(&*widgets, &sender),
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
    fn clear(&mut self, sender: &ComponentSender<Self>) {
        self.search = Search {
            topic_id: self.search.topic_id,
            ..Default::default()
        };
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

    fn pick_result(&mut self, widgets: &ChatSearchWidgets, sender: &ComponentSender<Self>) {
        let position = self.results.selection_model.selected();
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
