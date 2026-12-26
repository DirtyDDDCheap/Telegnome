use gettextrs::gettext;
use std::sync::Arc;

use relm4::adw::prelude::*;
use relm4::gtk::gio;
use relm4::{
    Component, ComponentController, ComponentParts, ComponentSender, Controller, adw, gtk,
};
use tdlib_rs::enums::Update;
use tdlib_rs::functions;
use tdlib_rs::types::Error;

use crate::components::chat_header::{Header, HeaderMsg, HeaderOutput};
use crate::components::composer::{Composer, ComposerMsg, ComposerOutput};
use crate::components::message_bubble::text_selection;
use crate::components::widgets::close_only_layout;
use crate::features::forward::Forward;
use crate::features::picker::dock::Dock;
use crate::features::profile::{Profile, ProfileMsg, ProfileOutput};
use crate::libs::tdlib;
use crate::modules::preferences;
use crate::modules::store::SharedStore;
use history::jump::Target;
use history::thread::Thread;
use history::{HistoryMsg, HistoryOutput, MessageHistory};
use message_search::{ChatSearch, ChatSearchInit, ChatSearchMsg, ChatSearchOutput};
use pinned::{PinnedBar, PinnedMsg, PinnedOutput};
use selection::{SelectionBar, SelectionMsg, SelectionOutput, Summary};
use trail::{Place, Visit};

pub mod history;
pub mod message_search;
pub mod pinned;
pub mod selection;
mod trail;
pub mod wallpaper;

/// Chat switch and page fade duration, within the 150–200 ms the design asks for.
const FADE_MS: u32 = 180;
/// The extra button of many mice that goes back in browsers.
const MOUSE_BACK: u32 = 8;
/// On the chat overlay while the pinned card shows: the history and its day chip move below it.
const PINNED_SHOWN_CLASS: &str = "pinned-shown";
/// On the chat overlay while the search bar shows: the insets grow by its card.
const SEARCH_SHOWN_CLASS: &str = "search-shown";

pub struct ChatPage {
    store: SharedStore,
    chat_id: Option<i64>,
    /// The comments shown instead of all of the chat, which is their discussion group then.
    thread: Option<Arc<Thread>>,
    /// Whose profile covers the chat.
    person_id: Option<i64>,
    person: Controller<Profile>,
    trail: Vec<Place>,
    visit: Option<Visit>,
    /// The chat that is open in the chat list, which stays behind while comments are shown.
    listed_id: Option<i64>,
    is_collapsed: bool,
    /// The header shows its back button.
    has_back: bool,
    /// The split view of the picker's panel, the root of this page.
    panel: adw::OverlaySplitView,
    dock: Dock,
    /// The user keeps the picker open beside the chat.
    wants_picker: bool,
    can_write: bool,
    header: Controller<Header>,
    search: Controller<ChatSearch>,
    history: Controller<MessageHistory>,
    /// The in-chat search bar is open.
    is_searching: bool,
    /// A query ran: the results page replaces the history.
    has_search_results: bool,
    composer: Controller<Composer>,
    pinned: Controller<PinnedBar>,
    selection: Controller<SelectionBar>,
    /// Escape leaves selection mode; disabled elsewhere, so Escape reaches the window.
    leave_selection: gio::SimpleAction,
    /// A reply or forward that waits for the chat it goes to.
    pending_compose: Option<(i64, ComposerMsg)>,
    /// A message to show in a chat that is about to open.
    pending_jump: Option<(i64, Target)>,
}

#[derive(Debug)]
pub enum ChatPageMsg {
    Open(i64),
    /// Leaves this chat for another one.
    OpenOther(i64),
    Close,
    /// Log out: also drops the cached history.
    Reset,
    SetCollapsed(bool),
    /// Bubbles were switched on or off.
    MessageStyleChanged,
    Back,
    Person(ProfileOutput),
    /// The header's profile button.
    OpenProfile,
    TogglePicker,
    CanWrite(bool),
    /// The window got too narrow for the picker's panel, or wide enough.
    PanelCollapsed(bool),
    Td(Box<Update>),
    /// Quitting: store the draft and finish a pending deletion, then answer with `DraftSaved`.
    FlushDraft,
    /// Title, status, typing or read state of a chat changed in the store.
    ChatChanged(i64),
    History(Box<HistoryOutput>),
    JumpTo(i64),
    /// A click on the chat that is open in the list.
    ScrollToBottom,
    EditLast,
    ForwardIn {
        chat_id: i64,
        forward: Box<Forward>,
    },
    Toast(String),
    SearchToggled(bool),
    SearchClosed,
    SearchHasResults(bool),
    SearchJump(i64),
    UndoDelete(i64),
    FinishDelete(i64),
    DraftSaved,
    Selection(SelectionOutput),
}

#[derive(Debug)]
pub enum ChatPageCmd {
    Thread(Place, Result<Arc<Thread>, Error>),
}

#[derive(Debug)]
pub enum ChatPageOutput {
    Toast(String),
    OpenChat(i64),
    /// A message is hidden until its Undo toast ends.
    DeletePending(i64),
    /// The back button of the narrow layout.
    Back,
    /// The draft is stored (or there was none): TDLib can close.
    DraftSaved,
}

#[relm4::component(pub)]
impl Component for ChatPage {
    type Init = SharedStore;
    type Input = ChatPageMsg;
    type Output = ChatPageOutput;
    type CommandOutput = ChatPageCmd;

    view! {
        // The picker's panel is a sibling of the chat pane: the message list keeps its parent.
        adw::OverlaySplitView {
            set_sidebar_position: gtk::PackType::End,
            set_show_sidebar: false,
            // Unpinned, uncollapsing would open the panel on its own.
            set_pin_sidebar: true,
            // Only the smiley shows and hides it.
            set_enable_show_gesture: false,
            set_enable_hide_gesture: false,
            set_sidebar: Some(&model.dock.root),
            connect_collapsed_notify[sender] => move |panel| {
                sender.input(ChatPageMsg::PanelCollapsed(panel.is_collapsed()));
            },

            #[wrap(Some)]
            set_content = &gtk::Stack {
                set_transition_type: gtk::StackTransitionType::Crossfade,
                set_transition_duration: FADE_MS,

                add_named[Some("chat")] = &adw::ToolbarView {
                add_css_class: "chat-pane",
                // The wallpaper spans the whole pane: the composer floats on it too.
                add_css_class: "chat-wallpaper",
                // The header cards float over the history, which scrolls under them.
                set_extend_content_to_top_edge: true,

                add_top_bar: model.header.widget(),
                add_top_bar: model.selection.widget(),
                add_top_bar: model.search.widget(),

                // The pinned bar floats over the history, inset from the edges.
                #[wrap(Some)]
                // The composer isn't a bottom bar: dragging in one moves the window, so text
                // couldn't always be selected.
                set_content = &gtk::Box {
                set_orientation: gtk::Orientation::Vertical,

                #[name = "content"]
                gtk::Overlay {
                set_vexpand: true,
                #[wrap(Some)]
                set_child = &gtk::Stack {
                    set_transition_type: gtk::StackTransitionType::Crossfade,
                    set_transition_duration: FADE_MS,

                    add_named[Some("empty")] = &adw::StatusPage {
                        set_icon_name: Some("ggram-compose-symbolic"),
                        set_title: &gettext("No Chat Selected"),
                        set_description: Some(&gettext("Select a chat to start messaging")),
                    },

                    add_named: (model.history.widget(), Some("chat")),
                    add_named: (&search_page, Some("search")),

                    // After the pages, so the names exist when first applied.
                    #[watch]
                    set_visible_child_name: model.page(),
                },

                add_overlay = &gtk::Box {
                    set_valign: gtk::Align::Start,
                    set_margin_start: 16,
                    set_margin_end: 16,
                    add_css_class: "pinned-slot",
                    #[watch]
                    set_visible: model.page() == "chat",
                    append: model.pinned.widget(),
                },
                },

                append: model.composer.widget(),
                },
                },

                add_named: (model.person.widget(), Some("person")),

                #[watch]
                set_visible_child_name: if model.person_id.is_some() { "person" } else { "chat" },
            },
        }
    }

    fn init(
        store: SharedStore,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let composer =
            Composer::builder()
                .launch(store.clone())
                .forward(sender.input_sender(), |output| match output {
                    ComposerOutput::Toast(text) => ChatPageMsg::Toast(text),
                    ComposerOutput::OpenChat(chat_id) => ChatPageMsg::OpenOther(chat_id),
                    ComposerOutput::EditLast => ChatPageMsg::EditLast,
                    ComposerOutput::TogglePicker => ChatPageMsg::TogglePicker,
                    ComposerOutput::CanWrite(can_write) => ChatPageMsg::CanWrite(can_write),
                    ComposerOutput::ForwardIn { chat_id, forward } => {
                        ChatPageMsg::ForwardIn { chat_id, forward }
                    }
                    ComposerOutput::DraftSaved => ChatPageMsg::DraftSaved,
                });

        let pinned =
            PinnedBar::builder()
                .launch(store.clone())
                .forward(sender.input_sender(), |output| match output {
                    PinnedOutput::JumpTo(message_id) => ChatPageMsg::JumpTo(message_id),
                    PinnedOutput::Toast(text) => ChatPageMsg::Toast(text),
                });

        let person = Profile::builder()
            .launch(store.clone())
            .forward(sender.input_sender(), ChatPageMsg::Person);

        let header =
            Header::builder()
                .launch(store.clone())
                .forward(sender.input_sender(), |output| match output {
                    HeaderOutput::Back => ChatPageMsg::Back,
                    HeaderOutput::Profile => ChatPageMsg::OpenProfile,
                    HeaderOutput::SearchToggled(is_searching) => {
                        ChatPageMsg::SearchToggled(is_searching)
                    }
                });
        let search_page = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let search = ChatSearch::builder()
            .launch(ChatSearchInit {
                store: store.clone(),
                results_page: search_page.clone(),
            })
            .forward(sender.input_sender(), |output| match output {
                ChatSearchOutput::JumpTo(message_id) => ChatPageMsg::SearchJump(message_id),
                ChatSearchOutput::Closed => ChatPageMsg::SearchClosed,
                ChatSearchOutput::HasResults(has_results) => {
                    ChatPageMsg::SearchHasResults(has_results)
                }
                ChatSearchOutput::Toast(text) => ChatPageMsg::Toast(text),
            });
        let history = MessageHistory::builder()
            .launch(store.clone())
            .forward(sender.input_sender(), |output| {
                ChatPageMsg::History(Box::new(output))
            });

        let selection = SelectionBar::builder()
            .launch(())
            .forward(sender.input_sender(), ChatPageMsg::Selection);
        let leave_selection = gio::SimpleAction::new("cancel", None);
        leave_selection.set_enabled(false);
        let input = sender.input_sender().clone();
        leave_selection.connect_activate(move |_, _| {
            input.emit(ChatPageMsg::Selection(SelectionOutput::Cancel));
        });

        let model = ChatPage {
            store,
            chat_id: None,
            thread: None,
            person_id: None,
            person,
            trail: Vec::new(),
            visit: None,
            listed_id: None,
            is_collapsed: false,
            has_back: false,
            panel: root.clone(),
            dock: Dock::new(),
            wants_picker: preferences::load().picker_panel,
            can_write: true,
            header,
            search,
            history,
            is_searching: false,
            has_search_results: false,
            composer,
            pinned,
            selection,
            leave_selection: leave_selection.clone(),
            pending_compose: None,
            pending_jump: None,
        };
        let widgets = view_output!();
        model.search.widget().set_visible(false);
        let content = widgets.content.clone();
        mirror_visibility(model.pinned.widget(), &content, PINNED_SHOWN_CLASS);
        mirror_visibility(model.search.widget(), &content, SEARCH_SHOWN_CLASS);

        let actions = gio::SimpleActionGroup::new();
        actions.add_action(&leave_selection);
        root.insert_action_group("selection", Some(&actions));
        let escape = gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string("Escape"),
            Some(gtk::NamedAction::new("selection.cancel")),
        );
        let controller = gtk::ShortcutController::new();
        controller.add_shortcut(escape);
        root.add_controller(controller);
        text_selection::install_copy_key(&root);

        let back = gtk::GestureClick::builder()
            .button(MOUSE_BACK)
            .propagation_phase(gtk::PropagationPhase::Capture)
            .build();
        let input = sender.input_sender().clone();
        back.connect_pressed(move |_, _, _, _| input.emit(ChatPageMsg::Back));
        root.add_controller(back);

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: ChatPageMsg, sender: ComponentSender<Self>, _root: &Self::Root) {
        match msg {
            ChatPageMsg::Open(chat_id) => {
                self.listed_id = Some(chat_id);
                self.open(chat_id);
            }
            ChatPageMsg::OpenOther(chat_id) => self.visit(Place::Chat(chat_id), &sender),
            ChatPageMsg::Close => self.leave_all(),
            ChatPageMsg::Reset => {
                self.leave_all();
                self.history.emit(HistoryMsg::Reset);
            }
            ChatPageMsg::SetCollapsed(is_collapsed) => {
                self.is_collapsed = is_collapsed;
                self.person.emit(ProfileMsg::SetCollapsed(is_collapsed));
                // Three window buttons leave no room for the chat title in a narrow window.
                let layout = is_collapsed.then(close_only_layout).flatten();
                for bar in [self.header.widget(), self.selection.widget()] {
                    bar.set_decoration_layout(layout.as_deref());
                }
            }
            ChatPageMsg::ScrollToBottom => match self.listed_id {
                Some(chat_id) if self.place() != Some(Place::Chat(chat_id)) => self.open(chat_id),
                _ => self.history.emit(HistoryMsg::ScrollToBottom),
            },
            ChatPageMsg::MessageStyleChanged => {
                self.history.emit(HistoryMsg::MessageStyleChanged);
            }
            ChatPageMsg::Back => self.back(&sender),
            ChatPageMsg::Person(output) => self.on_person(output, &sender),
            ChatPageMsg::Td(update) => self.history.emit(HistoryMsg::Td(update)),
            ChatPageMsg::ChatChanged(chat_id)
                if self.person_id == Some(chat_id) && self.chat_id != Some(chat_id) =>
            {
                self.person.emit(ProfileMsg::ChatChanged);
            }
            ChatPageMsg::ChatChanged(chat_id) if self.chat_id == Some(chat_id) => {
                self.header.emit(HeaderMsg::ChatChanged);
                self.person.emit(ProfileMsg::ChatChanged);
                self.history.emit(HistoryMsg::ChatChanged);
                self.composer.emit(ComposerMsg::ChatChanged);
                self.pinned.emit(PinnedMsg::ChatChanged);
            }
            ChatPageMsg::ChatChanged(_) => {}
            ChatPageMsg::History(output) => self.on_history(*output, &sender),
            ChatPageMsg::OpenProfile => {
                if let Some(chat_id) = self.chat_id {
                    self.visit(Place::Profile(chat_id), &sender);
                }
            }
            ChatPageMsg::TogglePicker => {
                self.wants_picker = !self.panel.shows_sidebar();
                let wants_picker = self.wants_picker;
                preferences::update(|preferences| preferences.picker_panel = wants_picker);
            }
            ChatPageMsg::CanWrite(can_write) => self.can_write = can_write,
            ChatPageMsg::PanelCollapsed(is_collapsed) => {
                self.composer.emit(ComposerMsg::SetDocking(!is_collapsed));
            }
            ChatPageMsg::JumpTo(message_id) => {
                self.history.emit(HistoryMsg::JumpTo(message_id.into()));
            }
            ChatPageMsg::ForwardIn { chat_id, forward } => {
                self.compose_in(chat_id, ComposerMsg::Forward(forward), &sender);
            }
            ChatPageMsg::EditLast => self.history.emit(HistoryMsg::EditLast),
            ChatPageMsg::FlushDraft => {
                self.history.emit(HistoryMsg::FlushDelete);
                self.composer.emit(ComposerMsg::FlushDraft);
            }
            ChatPageMsg::Toast(text) => {
                let _ = sender.output(ChatPageOutput::Toast(text));
            }
            ChatPageMsg::DraftSaved => {
                let _ = sender.output(ChatPageOutput::DraftSaved);
            }
            ChatPageMsg::UndoDelete(message_id) => {
                self.history.emit(HistoryMsg::UndoDelete(message_id));
            }
            ChatPageMsg::FinishDelete(message_id) => {
                self.history.emit(HistoryMsg::FinishDelete(message_id));
            }
            ChatPageMsg::SearchToggled(is_searching) => {
                self.is_searching = is_searching;
                self.search.widget().set_visible(is_searching);
                self.search.emit(ChatSearchMsg::Activate(is_searching));
            }
            ChatPageMsg::SearchClosed => self.end_search(),
            ChatPageMsg::SearchHasResults(has_results) => self.has_search_results = has_results,
            ChatPageMsg::SearchJump(message_id) => {
                self.end_search();
                self.history.emit(HistoryMsg::JumpTo(message_id.into()));
            }
            ChatPageMsg::Selection(output) => self.history.emit(match output {
                SelectionOutput::Cancel => HistoryMsg::CancelSelection,
                SelectionOutput::Forward => HistoryMsg::ForwardSelected,
                SelectionOutput::Copy => HistoryMsg::CopySelected,
                SelectionOutput::Delete => HistoryMsg::DeleteSelected,
            }),
        }
        self.update_back();
        self.update_picker(&sender);
    }

    fn update_cmd(&mut self, cmd: ChatPageCmd, sender: ComponentSender<Self>, _root: &Self::Root) {
        let ChatPageCmd::Thread(place, thread) = cmd;
        // Something else was opened meanwhile.
        let Some(visit) = self.visit.take_if(|visit| visit.place == place) else {
            return;
        };
        match thread {
            Ok(thread) => self.open_thread(thread, visit),
            Err(error) => {
                let _ = sender.output(ChatPageOutput::Toast(error.message));
            }
        }
        self.update_back();
        self.update_picker(&sender);
    }
}

impl ChatPage {
    fn page(&self) -> &'static str {
        if self.chat_id.is_none() {
            return "empty";
        }
        if self.is_searching && self.has_search_results {
            return "search";
        }
        "chat"
    }

    fn update_back(&mut self) {
        let has_back = self.is_collapsed || !self.trail.is_empty();
        if has_back != self.has_back {
            self.has_back = has_back;
            self.header.emit(HeaderMsg::SetBack(has_back));
        }
    }

    fn update_picker(&self, sender: &ComponentSender<Self>) {
        let is_shown = self.wants_picker && !self.panel.is_collapsed();
        if is_shown {
            let composer = self.composer.sender().clone();
            let input = sender.input_sender().clone();
            self.dock.build(
                &self.panel,
                move |pick| composer.emit(ComposerMsg::Pick(pick)),
                move || input.emit(ChatPageMsg::TogglePicker),
            );
            self.dock.set_chat(self.chat_id.unwrap_or_default());
            let is_chat = self.chat_id.is_some() && self.person_id.is_none();
            self.dock.set_usable(is_chat && self.can_write);
        }
        if self.panel.shows_sidebar() != is_shown {
            self.panel.set_show_sidebar(is_shown);
        }
    }

    fn place(&self) -> Option<Place> {
        self.person_id
            .map(Place::Profile)
            .or_else(|| self.place_below_profile())
    }

    fn place_below_profile(&self) -> Option<Place> {
        match &self.thread {
            Some(thread) => Some(Place::Comments {
                chat_id: thread.channel_id,
                message_id: thread.post_id,
            }),
            None => self.chat_id.map(Place::Chat),
        }
    }

    fn visit(&mut self, place: Place, sender: &ComponentSender<Self>) {
        if let Some(visit) = Visit::onward(&self.trail, self.place(), place) {
            self.go(visit, sender);
        }
    }

    fn back(&mut self, sender: &ComponentSender<Self>) {
        if let Some(visit) = Visit::back(&self.trail) {
            self.go(visit, sender);
        } else if self.is_collapsed {
            let _ = sender.output(ChatPageOutput::Back);
        }
    }

    fn go(&mut self, visit: Visit, sender: &ComponentSender<Self>) {
        let place = visit.place;
        if let Place::Profile(chat_id) = place {
            self.visit = None;
            self.trail = visit.trail;
            self.show_person(Some(chat_id));
            return;
        }
        if self.place_below_profile() == Some(place) {
            self.visit = None;
            self.trail = visit.trail;
            self.show_person(None);
            self.composer.emit(ComposerMsg::Focus);
            return;
        }

        self.visit = Some(visit);
        match place {
            // The list has it open already and would not answer.
            Place::Chat(chat_id) if self.listed_id == Some(chat_id) => self.open(chat_id),
            Place::Chat(chat_id) => {
                let _ = sender.output(ChatPageOutput::OpenChat(chat_id));
            }
            Place::Comments {
                chat_id,
                message_id,
            } => sender.oneshot_command(async move {
                let thread = Thread::load(chat_id, message_id).await;
                ChatPageCmd::Thread(place, thread.map(Arc::new))
            }),
            Place::Profile(_) => {}
        }
    }

    fn show_person(&mut self, chat_id: Option<i64>) {
        if self.person_id == chat_id {
            return;
        }
        self.person_id = chat_id;
        self.person.emit(match chat_id {
            Some(chat_id) => ProfileMsg::Open {
                chat_id,
                can_search: self.chat_id == Some(chat_id) && self.thread.is_none(),
            },
            None => ProfileMsg::Close,
        });
    }

    /// From the chat list, or as a step of the trail when a visit waits for the chat.
    fn open(&mut self, chat_id: i64) {
        let visit = self.visit.take();
        let visit = visit.filter(|visit| visit.place == Place::Chat(chat_id));
        let is_back = visit.as_ref().is_some_and(|visit| visit.is_back);
        self.trail = visit.map(|visit| visit.trail).unwrap_or_default();
        self.show_person(None);
        if self.place() == Some(Place::Chat(chat_id)) {
            return;
        }

        self.close();

        if !self.store.borrow().chats.contains_key(&chat_id) {
            return;
        }

        self.chat_id = Some(chat_id);
        self.header.emit(HeaderMsg::Open(chat_id));
        self.search.emit(ChatSearchMsg::Open(chat_id));
        self.composer.emit(ComposerMsg::Open(chat_id));
        if let Some((_, msg)) = self.pending_compose.take_if(|(id, _)| *id == chat_id) {
            self.composer.emit(msg);
        }
        tdlib::fire(functions::open_chat(chat_id, tdlib::client_id()));
        self.pinned.emit(PinnedMsg::Open(chat_id));
        self.history.emit(HistoryMsg::Open(chat_id));
        if is_back {
            self.history.emit(HistoryMsg::Return);
        }
        if let Some((_, target)) = self.pending_jump.take_if(|(id, _)| *id == chat_id) {
            self.history.emit(HistoryMsg::JumpTo(target));
        }
    }

    fn open_thread(&mut self, thread: Arc<Thread>, visit: Visit) {
        self.show_person(None);
        self.close();
        let chat_id = thread.chat_id;
        self.trail = visit.trail;
        self.chat_id = Some(chat_id);
        self.thread = Some(thread.clone());
        self.header.emit(HeaderMsg::OpenThread(thread.clone()));
        self.composer.emit(ComposerMsg::OpenThread(thread.clone()));
        tdlib::fire(functions::open_chat(chat_id, tdlib::client_id()));
        self.history.emit(HistoryMsg::OpenThread(thread));
    }

    fn leave_all(&mut self) {
        self.close();
        self.show_person(None);
        self.trail.clear();
        self.visit = None;
        self.listed_id = None;
    }

    fn close(&mut self) {
        let Some(chat_id) = self.chat_id.take() else {
            return;
        };

        self.thread = None;
        self.composer.emit(ComposerMsg::Close);
        tdlib::fire(functions::close_chat(chat_id, tdlib::client_id()));
        self.pinned.emit(PinnedMsg::Close);
        self.end_search();
        self.history.emit(HistoryMsg::Close);
        self.header.emit(HeaderMsg::Close);
    }

    fn on_history(&mut self, output: HistoryOutput, sender: &ComponentSender<Self>) {
        match output {
            HistoryOutput::Toast(text) => {
                let _ = sender.output(ChatPageOutput::Toast(text));
            }
            HistoryOutput::Visit(chat_id) => self.visit(Place::Chat(chat_id), sender),
            HistoryOutput::OpenProfile(chat_id) => self.visit(Place::Profile(chat_id), sender),
            HistoryOutput::OpenComments {
                chat_id,
                message_id,
            } => self.visit(
                Place::Comments {
                    chat_id,
                    message_id,
                },
                sender,
            ),
            HistoryOutput::OpenMessage { chat_id, target } => {
                self.pending_jump = Some((chat_id, target));
                self.visit(Place::Chat(chat_id), sender);
            }
            HistoryOutput::DeletePending(message_id) => {
                let _ = sender.output(ChatPageOutput::DeletePending(message_id));
            }
            HistoryOutput::Pick(pick) => self.composer.emit(ComposerMsg::Pick(pick)),
            HistoryOutput::Reply(target) => self.composer.emit(ComposerMsg::Reply(target)),
            HistoryOutput::ReplyIn { chat_id, target } => {
                self.compose_in(chat_id, ComposerMsg::Reply(target), sender);
            }
            HistoryOutput::ForwardIn { chat_id, forward } => {
                self.compose_in(chat_id, ComposerMsg::Forward(forward), sender);
            }
            HistoryOutput::Edit(target) => self.composer.emit(ComposerMsg::Edit(target)),
            HistoryOutput::Pin(message_id) => self.pinned.emit(PinnedMsg::Pin(message_id)),
            HistoryOutput::Unpin(message_id) => self.pinned.emit(PinnedMsg::Unpin(message_id)),
            HistoryOutput::PinChanged => self.pinned.emit(PinnedMsg::PinChanged),
            HistoryOutput::PinnedDeleted(ids) => self.pinned.emit(PinnedMsg::Deleted(ids)),
            HistoryOutput::Selection(summary) => self.show_selection(summary),
        }
    }

    fn compose_in(&mut self, chat_id: i64, msg: ComposerMsg, sender: &ComponentSender<Self>) {
        if self.place() == Some(Place::Chat(chat_id)) {
            self.composer.emit(msg);
        } else {
            self.pending_compose = Some((chat_id, msg));
            self.visit(Place::Chat(chat_id), sender);
        }
    }

    fn on_person(&mut self, output: ProfileOutput, sender: &ComponentSender<Self>) {
        match output {
            ProfileOutput::Message => {
                if let Some(chat_id) = self.person_id {
                    self.visit(Place::Chat(chat_id), sender);
                }
            }
            ProfileOutput::Hide => self.back(sender),
            ProfileOutput::Search => {
                self.back(sender);
                self.header.emit(HeaderMsg::SetSearching(true));
            }
            ProfileOutput::Link(uri) => self.history.emit(HistoryMsg::Link(uri)),
            ProfileOutput::Toast(text) => {
                let _ = sender.output(ChatPageOutput::Toast(text));
            }
        }
    }

    fn show_selection(&self, summary: Option<Summary>) {
        self.selection.emit(SelectionMsg::Set(summary));
        self.header.emit(HeaderMsg::SetSelecting(summary.is_some()));
        self.leave_selection.set_enabled(summary.is_some());
    }

    fn end_search(&mut self) {
        self.is_searching = false;
        self.has_search_results = false;
        // Hidden, not just collapsed: the top-bar box adds its 6 px spacing before any
        // visible child, so a closed search bar made the header 53 px instead of 47.
        self.search.widget().set_visible(false);
        self.search.emit(ChatSearchMsg::Activate(false));
        self.header.emit(HeaderMsg::SetSearching(false));
    }
}

fn mirror_visibility(widget: &impl IsA<gtk::Widget>, target: &gtk::Overlay, class: &'static str) {
    let target = target.clone();
    widget.connect_visible_notify(move |widget| {
        if widget.is_visible() {
            target.add_css_class(class);
        } else {
            target.remove_css_class(class);
        }
    });
}
