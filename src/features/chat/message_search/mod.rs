mod row;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::typed_view::list::TypedListView;
use relm4::{Component, ComponentParts, ComponentSender, adw, gtk};
use tdlib_rs::enums::FoundChatMessages;
use tdlib_rs::functions;
use tdlib_rs::types::Message;

use crate::libs::format;
use crate::libs::tdlib;
use crate::modules::message_body;
use crate::modules::store::SharedStore;
use row::SearchResultRow;

const SEARCH_LIMIT: i32 = 50;

pub struct ChatSearch {
    store: SharedStore,
    chat_id: Option<i64>,
    is_active: bool,
    query: String,
    /// Goes up with every search: older answers are dropped.
    run: u32,
    /// Where the next page starts; `None` while it loads and after the last one.
    next_from: Option<i64>,
    results: TypedListView<SearchResultRow, gtk::SingleSelection>,
    no_results: adw::StatusPage,
}

pub struct ChatSearchInit {
    pub store: SharedStore,
    /// Where the results page goes: the chat page's stack shows it in place of the history.
    pub results_page: gtk::Box,
}

#[derive(Debug)]
pub enum ChatSearchMsg {
    Open(i64),
    Activate(bool),
    /// The bar is open already: back to typing.
    Focus,
    BarChanged(bool),
    Search(String),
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
    Failed(String),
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
            #[name = "entry"]
            set_child = &gtk::SearchEntry {
                set_placeholder_text: Some(&gettext("Search messages")),
                set_hexpand: true,
                connect_search_changed[sender] => move |entry| {
                    sender.input(ChatSearchMsg::Search(entry.text().into()));
                },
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

        let model = ChatSearch {
            store: init.store,
            chat_id: None,
            is_active: false,
            query: String::new(),
            run: 0,
            next_from: None,
            results,
            no_results,
        };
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
            ChatSearchMsg::Open(chat_id) => self.chat_id = Some(chat_id),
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
            ChatSearchMsg::Search(query) => self.search(query, &sender),
            ChatSearchMsg::ResultSelected => self.pick_result(&*widgets, &sender),
        }

        self.update_view(widgets, sender);
    }

    fn update_cmd(
        &mut self,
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
            ChatSearchCmd::Failed(error) => {
                let _ = sender.output(ChatSearchOutput::Toast(error));
            }
        }
    }
}

impl ChatSearch {
    fn clear(&mut self, sender: &ComponentSender<Self>) {
        self.run += 1;
        self.next_from = None;
        self.results.clear();
        self.no_results.set_visible(true);
        let _ = sender.output(ChatSearchOutput::HasResults(false));
    }

    fn search(&mut self, query: String, sender: &ComponentSender<Self>) {
        if query.trim().is_empty() {
            self.clear(sender);
            return;
        }

        self.run += 1;
        self.next_from = None;
        self.query = query;
        self.request(0, sender);
    }

    /// One page of results from the message `from`, or from the newest one.
    fn request(&self, from: i64, sender: &ComponentSender<Self>) {
        let Some(chat_id) = self.chat_id else {
            return;
        };
        let (run, query) = (self.run, self.query.clone());
        sender.oneshot_command(async move {
            let result = functions::search_chat_messages(
                chat_id,
                None,
                query,
                None,
                from,
                0,
                SEARCH_LIMIT,
                None,
                tdlib::client_id(),
            )
            .await;
            match result {
                Ok(FoundChatMessages::FoundChatMessages(found)) => ChatSearchCmd::Found {
                    run,
                    is_first: from == 0,
                    messages: found.messages,
                    next_from: found.next_from_message_id,
                },
                Err(error) => ChatSearchCmd::Failed(error.message),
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
                text: message_body::snippet(&message_body::text_of(message)),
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

        self.is_active = false;
        widgets.entry.set_text("");
        self.clear(sender);
        let _ = sender.output(ChatSearchOutput::JumpTo(message_id));
    }
}
