use gettextrs::gettext;
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use relm4::adw::prelude::*;
use relm4::gtk::gio;
use relm4::{
    Component, ComponentController, ComponentParts, ComponentSender, Controller, adw, gtk,
};
use tdlib_rs::enums::{FoundChatMessages, SavedMessagesTags, SavedMessagesTopicType, Update};
use tdlib_rs::functions;
use tdlib_rs::types::{
    Error, ForumTopic, ForumTopicInfo, SavedMessagesTag, UpdateSupergroupFullInfo,
};

use crate::components::chat_header::{Header, HeaderMsg, HeaderOutput};
use crate::components::classes::Classes;
use crate::components::composer::state::ComposeTarget;
use crate::components::composer::{Composer, ComposerMsg, ComposerOutput};
use crate::components::glide::Step;
use crate::components::media_drag::{self, DropCard};
use crate::components::swipe;
use crate::components::widgets::close_only_layout;
use crate::features::forward::Forward;
use crate::features::invites::{self, bar::RequestBar};
use crate::features::media::automatic;
use crate::features::members::{self, Group};
use crate::features::picker::SharedWays;
use crate::features::picker::dock::Dock;
use crate::features::player;
use crate::features::profile::{Profile, ProfileMsg, ProfileOutput};
use crate::features::strangers::StrangerBar;
use crate::features::translate::bar::{self, TranslateBar};
use crate::features::wallpaper::{self, Backdrop, PaneColors};
use crate::libs::tdlib;
use crate::modules::permissions::is_channel;
use crate::modules::store::{self, SharedStore};
use crate::modules::{auto_download, preferences};
use history::jump::Target;
use history::thread::{Kind, Thread};
use history::{HistoryMsg, HistoryOutput, MessageHistory};
use message_search::{ChatSearch, ChatSearchMsg, ChatSearchOutput};
use pinned::{PinnedBar, PinnedMsg, PinnedOutput};
use selection::{SelectionBar, SelectionMsg, SelectionOutput, Summary};
use trail::{Place, Visit};

pub mod history;
pub mod message_search;
pub mod pinned;
pub mod preview;
pub mod selection;
mod trail;

/// Chat switch and page fade duration, within the 150–200 ms the design asks for.
const FADE_MS: u32 = 180;
/// The extra button of many mice that goes back in browsers.
const MOUSE_BACK: u32 = 8;
/// On the chat overlay while the pinned card shows: the history and its day chip move below it.
const PINNED_SHOWN_CLASS: &str = "pinned-shown";
/// On the chat overlay while the search bar shows: the insets grow by its card.
const SEARCH_SHOWN_CLASS: &str = "search-shown";
/// The same for the player.
const PLAYER_SHOWN_CLASS: &str = "player-shown";
const REQUESTS_SHOWN_CLASS: &str = "requests-shown";
const TRANSLATE_SHOWN_CLASS: &str = "translate-shown";
const STRANGERS_SHOWN_CLASS: &str = "strangers-shown";
const TAGS_SHOWN_CLASS: &str = "tags-shown";

pub struct ChatPage {
    store: SharedStore,
    /// How the open chat takes what the picker beside it sends.
    pick_ways: SharedWays,
    chat_id: Option<i64>,
    /// The comments shown instead of all of the chat, which is their discussion group then.
    thread: Option<Arc<Thread>>,
    /// Only the messages are shown that wait for their time.
    is_schedule: bool,
    backdrop: Backdrop,
    has_look: bool,
    colors: PaneColors,
    /// The chat that the wallpaper and the colors are of.
    look_id: Option<i64>,
    /// Whose profile covers the chat.
    person_id: Option<i64>,
    person: Controller<Profile>,
    trail: Vec<Place>,
    visit: Option<Visit>,
    /// The chat that is open in the chat list, which stays behind while comments are shown.
    listed_id: Option<i64>,
    /// A chat to open once Telegram told about it: a notification can come before the list.
    awaited_id: Option<i64>,
    is_collapsed: bool,
    /// The header shows its back button.
    has_back: bool,
    /// For the keys of the window.
    shown: Rc<Cell<Shown>>,
    /// The same or a person's page, for the swipe.
    can_go_back: Rc<Cell<bool>>,
    /// The split view of the picker's panel, the root of this page.
    panel: adw::OverlaySplitView,
    dock: Dock,
    /// The user keeps the picker open beside the chat.
    wants_picker: bool,
    /// A search in the chat has results, which take the place of the picker.
    has_results: bool,
    can_write: bool,
    header: Controller<Header>,
    search: Controller<ChatSearch>,
    history: Controller<MessageHistory>,
    /// The in-chat search bar is open.
    is_searching: bool,
    composer: Controller<Composer>,
    pinned: Controller<PinnedBar>,
    selection: Controller<SelectionBar>,
    is_selecting: bool,
    /// What the keys do in selection mode; disabled elsewhere, so they do their usual work.
    selection_actions: [gio::SimpleAction; 3],
    /// A reply or forward that waits for the chat it goes to.
    pending_compose: Option<(i64, ComposerMsg)>,
    drop_card: DropCard,
    requests: RequestBar,
    strangers: StrangerBar,
    translate: TranslateBar,
    /// A message to show in a chat that is about to open.
    pending_jump: Option<(i64, Target)>,
}

#[derive(Debug)]
pub enum ChatPageMsg {
    /// The app was unlocked.
    Watched,
    Open(i64),
    /// From the list of topics.
    OpenTopic(Box<ForumTopic>),
    /// The messages saved from one chat.
    OpenSaved(i64),
    /// Leaves this chat for another one.
    OpenOther(i64),
    Close,
    /// Log out: also drops the cached history.
    Reset,
    SetCollapsed(bool),
    /// A link to something inside Telegram.
    Link(String),
    /// Bubbles were switched on or off.
    MessageStyleChanged,
    /// The wallpaper, the theme of the app or its chats.
    LookChanged,
    Back,
    Person(ProfileOutput),
    ShowInfo(i64),
    ViewAsTopics,
    CreateGroup,
    /// The header's profile button.
    OpenProfile,
    OpenSchedule,
    /// The people who ask to join the group.
    OpenRequests,
    ClearSchedule,
    Translate(bar::Action),
    TogglePicker,
    CanWrite(bool),
    /// The button that a bot puts over its answers.
    StartBot {
        chat_id: i64,
        parameter: String,
    },
    /// The window got too narrow for the picker's panel, or wide enough.
    PanelCollapsed(bool),
    Td(Box<Update>),
    /// Quitting: store the draft and finish a pending deletion, then answer with `DraftSaved`.
    FlushDraft,
    /// Another account comes next: the same, and nothing of this one stays open.
    Leave,
    /// Title, status, typing or read state of a chat changed in the store.
    ChatChanged(i64),
    History(Box<HistoryOutput>),
    JumpTo(i64),
    /// A click on the chat that is open in the list.
    ScrollToBottom,
    EditLast,
    MediaEditChanged {
        chat_id: i64,
        message_id: i64,
    },
    Scroll(Step),
    ReplyIn {
        chat_id: i64,
        target: Box<ComposeTarget>,
    },
    ShowMessage {
        chat_id: Option<i64>,
        message_id: i64,
    },
    ForwardIn {
        chat_id: i64,
        forward: Box<Forward>,
    },
    /// Files dropped on this chat, or on one in the list.
    SendFiles {
        chat_id: i64,
        paths: Vec<PathBuf>,
    },
    DropFiles(Vec<PathBuf>),
    Toast(String),
    /// Esc: closes what is open in the chat, one thing at a time, and then the chat.
    Escape,
    /// The back button, or closing the chat where there is none.
    StepBack,
    PreviewEffect(i64),
    Step(Step),
    Type(char),
    Paste,
    FocusComposer,
    AttachFiles,
    /// Ctrl+F.
    Search,
    /// Ctrl+R.
    Record,
    /// Ctrl+Up and Ctrl+Down: replies to the message before or after this one.
    StepReply {
        from: Option<i64>,
        is_older: bool,
    },
    SearchToggled(bool),
    SearchClosed,
    SearchQuery(String),
    /// Whether the search has results for the panel.
    SearchPanel(bool),
    SearchJump(i64),
    UndoDelete(i64),
    FinishDelete(i64),
    DraftSaved,
    Selection(SelectionOutput),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Shown {
    #[default]
    Nothing,
    Chat,
    Profile,
}

#[derive(Debug)]
pub enum ChatPageCmd {
    Thread(Place, Result<Arc<Thread>, Error>),
    /// Those of all Saved Messages.
    Tags(Vec<SavedMessagesTag>),
    /// How many messages were saved from the chat.
    SavedCount {
        id: i64,
        count: i32,
    },
}

#[derive(Debug)]
pub enum ChatPageOutput {
    Toast(String),
    OpenChat(i64),
    /// The topics of a group instead of its messages.
    OpenTopics(i64),
    /// A new group with this user.
    CreateGroup(i64),
    OpenCommunity(i64),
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
            #[name = "stage"]
            set_content = &gtk::Overlay {
                #[wrap(Some)]
                set_child = &gtk::Stack {
                set_transition_type: gtk::StackTransitionType::Crossfade,
                set_transition_duration: FADE_MS,

                // The wallpaper spans the whole pane: the composer floats on it too.
                #[name = "look"]
                add_named[Some("chat")] = &gtk::Overlay {
                #[watch]
                put_css_classes: &model.ground_classes(),
                set_child: Some(model.backdrop.widget()),

                #[name = "pane"]
                add_overlay = &adw::ToolbarView {
                #[watch]
                put_css_classes: pane_classes(model.chat_id.is_some()),
                // The header cards float over the history, which scrolls under them.
                set_extend_content_to_top_edge: true,

                add_top_bar: model.header.widget(),
                add_top_bar: model.search.widget(),
                add_top_bar: &player_bar,
                add_top_bar: &model.strangers.root,
                add_top_bar: &model.requests.root,
                add_top_bar: &model.translate.root,

                // The pinned bar floats over the history, inset from the edges.
                #[wrap(Some)]
                // The composer isn't a bottom bar: dragging in one moves the window, so text
                // couldn't always be selected.
                #[name = "chat_area"]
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
                        add_css_class: "status-icon-circle",
                        set_icon_name: Some("ggram-chats-symbolic"),
                        set_title: &gettext("No Chat Selected"),
                        set_description: Some(&gettext("Select a chat to start messaging")),
                    },

                    add_named: (model.history.widget(), Some("chat")),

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

                add_overlay: &model.drop_card.root,
                },

                append = &gtk::Stack {
                    set_transition_type: gtk::StackTransitionType::Crossfade,
                    set_transition_duration: FADE_MS,
                    set_vhomogeneous: false,
                    // Not the composer itself: a stack shows another page for a hidden one.
                    #[watch]
                    set_visible: model.chat_id.is_some(),

                    add_named: (model.composer.widget(), Some("write")),
                    add_named: (model.selection.widget(), Some("select")),

                    #[watch]
                    set_visible_child_name: if model.is_selecting { "select" } else { "write" },
                },
                },
                },
                },

                add_named: (model.person.widget(), Some("person")),

                #[watch]
                set_visible_child_name: if model.person_id.is_some() { "person" } else { "chat" },
                },
            },
        }
    }

    fn init(
        store: SharedStore,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let pick_ways = SharedWays::default();
        let composer = Composer::builder()
            .launch((store.clone(), pick_ways.clone()))
            .forward(sender.input_sender(), |output| match output {
                ComposerOutput::Toast(text) => ChatPageMsg::Toast(text),
                ComposerOutput::OpenChat(chat_id) => ChatPageMsg::OpenOther(chat_id),
                ComposerOutput::EditLast => ChatPageMsg::EditLast,
                ComposerOutput::MediaEditChanged {
                    chat_id,
                    message_id,
                } => ChatPageMsg::MediaEditChanged {
                    chat_id,
                    message_id,
                },
                ComposerOutput::StepReply { from, is_older } => {
                    ChatPageMsg::StepReply { from, is_older }
                }
                ComposerOutput::OpenSchedule => ChatPageMsg::OpenSchedule,
                ComposerOutput::StartBot { chat_id, parameter } => {
                    ChatPageMsg::StartBot { chat_id, parameter }
                }
                ComposerOutput::OpenInfo => ChatPageMsg::OpenProfile,
                ComposerOutput::StepBack => ChatPageMsg::StepBack,
                ComposerOutput::PreviewEffect(id) => ChatPageMsg::PreviewEffect(id),
                ComposerOutput::Step(step) => ChatPageMsg::Scroll(step),
                ComposerOutput::TogglePicker => ChatPageMsg::TogglePicker,
                ComposerOutput::CanWrite(can_write) => ChatPageMsg::CanWrite(can_write),
                ComposerOutput::ForwardIn { chat_id, forward } => {
                    ChatPageMsg::ForwardIn { chat_id, forward }
                }
                ComposerOutput::ReplyIn { chat_id, target } => {
                    ChatPageMsg::ReplyIn { chat_id, target }
                }
                ComposerOutput::ShowMessage {
                    chat_id,
                    message_id,
                } => ChatPageMsg::ShowMessage {
                    chat_id,
                    message_id,
                },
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
                    HeaderOutput::StopSelecting => ChatPageMsg::Selection(SelectionOutput::Cancel),
                    HeaderOutput::Schedule => ChatPageMsg::OpenSchedule,
                    HeaderOutput::ViewAsTopics => ChatPageMsg::ViewAsTopics,
                    HeaderOutput::CreateGroup => ChatPageMsg::CreateGroup,
                    HeaderOutput::ClearSchedule => ChatPageMsg::ClearSchedule,
                    HeaderOutput::Profile => ChatPageMsg::OpenProfile,
                    HeaderOutput::SearchToggled(is_searching) => {
                        ChatPageMsg::SearchToggled(is_searching)
                    }
                    HeaderOutput::Toast(text) => ChatPageMsg::Toast(text),
                });
        let search =
            ChatSearch::builder()
                .launch(store.clone())
                .forward(sender.input_sender(), |output| match output {
                    ChatSearchOutput::JumpTo(message_id) => ChatPageMsg::SearchJump(message_id),
                    ChatSearchOutput::Closed => ChatPageMsg::SearchClosed,
                    ChatSearchOutput::Query(query) => ChatPageMsg::SearchQuery(query),
                    ChatSearchOutput::Panel(is_shown) => ChatPageMsg::SearchPanel(is_shown),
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
        let selection_action = |name, output: fn() -> SelectionOutput| {
            let action = gio::SimpleAction::new(name, None);
            action.set_enabled(false);
            let input = sender.input_sender().clone();
            action.connect_activate(move |_, _| input.emit(ChatPageMsg::Selection(output())));
            action
        };
        let selection_actions = [
            selection_action("cancel", || SelectionOutput::Cancel),
            selection_action("copy", || SelectionOutput::Copy),
            selection_action("delete", || SelectionOutput::Delete),
        ];

        let opened = sender.input_sender().clone();
        let translated = opened.clone();
        let (noticed, noticed_store) = (opened.clone(), store.clone());
        let model = ChatPage {
            store,
            pick_ways,
            chat_id: None,
            thread: None,
            is_schedule: false,
            backdrop: Backdrop::new(),
            has_look: false,
            colors: PaneColors::new(),
            look_id: None,
            person_id: None,
            person,
            trail: Vec::new(),
            visit: None,
            listed_id: None,
            awaited_id: None,
            is_collapsed: false,
            has_back: false,
            shown: Rc::default(),
            can_go_back: Rc::default(),
            panel: root.clone(),
            dock: Dock::new(),
            wants_picker: preferences::load().picker_panel,
            has_results: false,
            can_write: true,
            header,
            search,
            history,
            is_searching: false,
            composer,
            pinned,
            selection,
            is_selecting: false,
            selection_actions: selection_actions.clone(),
            pending_compose: None,
            drop_card: DropCard::new(),
            strangers: StrangerBar::new(noticed_store, move |text| {
                noticed.emit(ChatPageMsg::Toast(text));
            }),
            requests: RequestBar::new(move || opened.emit(ChatPageMsg::OpenRequests)),
            translate: TranslateBar::new(move |action| {
                translated.emit(ChatPageMsg::Translate(action))
            }),
            pending_jump: None,
        };
        let player_bar = player::bar::bar();
        let widgets = view_output!();
        widgets.look.set_measure_overlay(&widgets.pane, true);
        let input = sender.input_sender().clone();
        adw::StyleManager::default()
            .connect_dark_notify(move |_| input.emit(ChatPageMsg::LookChanged));
        let dropped = sender.input_sender().clone();
        model.drop_card.install(&widgets.chat_area, move |paths| {
            dropped.emit(ChatPageMsg::DropFiles(paths));
        });
        model.search.widget().set_visible(false);
        let content = widgets.content.clone();
        for overlay in model.composer.model().overlays() {
            content.add_overlay(&overlay);
        }
        place_results(&content, &model.search);
        model.dock.set_results(&model.search.model().panel());
        model.search.emit(ChatSearchMsg::Dock(!root.is_collapsed()));
        mirror_visibility(model.pinned.widget(), &content, PINNED_SHOWN_CLASS);
        mirror_visibility(model.search.widget(), &content, SEARCH_SHOWN_CLASS);
        mirror_visibility(&player_bar, &content, PLAYER_SHOWN_CLASS);
        mirror_visibility(
            &model.search.model().tag_strip(),
            &content,
            TAGS_SHOWN_CLASS,
        );
        mirror_visibility(&model.strangers.root, &content, STRANGERS_SHOWN_CLASS);
        mirror_visibility(&model.requests.root, &content, REQUESTS_SHOWN_CLASS);
        mirror_visibility(&model.translate.root, &content, TRANSLATE_SHOWN_CLASS);
        player::floating::keep_below_cards(
            &content,
            &[
                PINNED_SHOWN_CLASS,
                SEARCH_SHOWN_CLASS,
                TAGS_SHOWN_CLASS,
                STRANGERS_SHOWN_CLASS,
                REQUESTS_SHOWN_CLASS,
                TRANSLATE_SHOWN_CLASS,
            ],
        );

        let actions = gio::SimpleActionGroup::new();
        // Capture phase: the message field has the focus.
        let keys = gtk::ShortcutController::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        for (action, key) in selection_actions
            .iter()
            .zip(["Escape", "<Control>c", "Delete"])
        {
            actions.add_action(action);
            keys.add_shortcut(gtk::Shortcut::new(
                gtk::ShortcutTrigger::parse_string(key),
                Some(gtk::NamedAction::new(&format!(
                    "selection.{}",
                    action.name()
                ))),
            ));
        }
        root.insert_action_group("selection", Some(&actions));
        root.add_controller(keys);

        let back = gtk::GestureClick::builder()
            .button(MOUSE_BACK)
            .propagation_phase(gtk::PropagationPhase::Capture)
            .build();
        let input = sender.input_sender().clone();
        back.connect_pressed(move |_, _, _, _| input.emit(ChatPageMsg::Back));
        root.add_controller(back);
        let (input, can_go) = (sender.input_sender().clone(), model.can_go_back.clone());
        swipe::install_back(
            &widgets.stage,
            &widgets.stage,
            move || can_go.get(),
            move || input.emit(ChatPageMsg::Back),
        );

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: ChatPageMsg, sender: ComponentSender<Self>, _root: &Self::Root) {
        match msg {
            ChatPageMsg::Open(chat_id) => {
                self.listed_id = Some(chat_id);
                self.open(chat_id);
            }
            ChatPageMsg::OpenTopic(topic) => {
                self.open_listed(Thread::of_topic(*topic), &sender);
            }
            ChatPageMsg::OpenSaved(id) => {
                if let Some(thread) = self.saved_thread(id) {
                    self.open_listed(thread, &sender);
                }
            }
            ChatPageMsg::ShowInfo(chat_id) => self.visit(Place::Profile(chat_id), &sender),
            ChatPageMsg::ViewAsTopics => {
                if let Some(chat_id) = self.chat_id {
                    let _ = sender.output(ChatPageOutput::OpenTopics(chat_id));
                }
            }
            ChatPageMsg::CreateGroup => {
                if let Some(user_id) = self.chat_id {
                    let _ = sender.output(ChatPageOutput::CreateGroup(user_id));
                }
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
                self.header
                    .widget()
                    .set_decoration_layout(layout.as_deref());
            }
            ChatPageMsg::Watched => self.history.emit(HistoryMsg::Watched),
            ChatPageMsg::ScrollToBottom => match self.listed_id {
                Some(chat_id) if self.place() != Some(Place::Chat(chat_id)) => self.open(chat_id),
                _ => self.history.emit(HistoryMsg::ScrollToBottom),
            },
            ChatPageMsg::LookChanged => self.update_look(),
            ChatPageMsg::MessageStyleChanged => {
                self.update_look();
                self.history.emit(HistoryMsg::MessageStyleChanged);
            }
            ChatPageMsg::Back => self.back(&sender),
            ChatPageMsg::Link(uri) => self.history.emit(HistoryMsg::Link(uri)),
            ChatPageMsg::Person(output) => self.on_person(output, &sender),
            ChatPageMsg::Td(update) => {
                if let Update::ForumTopicInfo(u) = &*update {
                    self.on_topic_changed(&u.info);
                }
                match &*update {
                    Update::MessageSendSucceeded(u) if Some(u.message.chat_id) == self.chat_id => {
                        self.composer.emit(ComposerMsg::MessageSent);
                    }
                    Update::SupergroupFullInfo(u) => self.on_group_info(u),
                    _ => {}
                }
                self.history.emit(HistoryMsg::Td(update));
            }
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
                self.count_saved(&sender);
                self.search.emit(ChatSearchMsg::TagsChanged);
                self.update_look();
            }
            ChatPageMsg::ChatChanged(chat_id) => {
                if self.chat_id.is_none() && self.awaited_id == Some(chat_id) {
                    self.open(chat_id);
                }
            }
            ChatPageMsg::History(output) => self.on_history(*output, &sender),
            ChatPageMsg::OpenProfile => {
                if let Some(chat_id) = self.info_id() {
                    self.visit(Place::Profile(chat_id), &sender);
                }
            }
            ChatPageMsg::OpenSchedule => {
                if let Some(chat_id) = self.chat_id {
                    self.visit(Place::Schedule(chat_id), &sender);
                }
            }
            ChatPageMsg::Translate(action) => self.history.emit(HistoryMsg::Translation(action)),
            ChatPageMsg::OpenRequests => self.open_requests(&sender),
            ChatPageMsg::ClearSchedule => self.history.emit(HistoryMsg::ClearSchedule),
            ChatPageMsg::TogglePicker => {
                let shows_results = std::mem::take(&mut self.has_results);
                self.wants_picker = shows_results || !self.panel.shows_sidebar();
                let wants_picker = self.wants_picker;
                preferences::update(|preferences| preferences.picker_panel = wants_picker);
            }
            ChatPageMsg::CanWrite(can_write) => self.can_write = can_write,
            ChatPageMsg::SendFiles { chat_id, paths } => {
                self.compose_in(chat_id, ComposerMsg::Preview(paths), &sender);
            }
            ChatPageMsg::DropFiles(paths) => self.composer.emit(ComposerMsg::Preview(paths)),
            ChatPageMsg::PanelCollapsed(is_collapsed) => {
                self.composer.emit(ComposerMsg::SetDocking(!is_collapsed));
                self.search.emit(ChatSearchMsg::Dock(!is_collapsed));
            }
            ChatPageMsg::JumpTo(message_id) => {
                self.history.emit(HistoryMsg::JumpTo(message_id.into()));
            }
            ChatPageMsg::StartBot { chat_id, parameter } => {
                let start = ComposerMsg::OfferStart {
                    parameter,
                    is_automatic: false,
                };
                self.compose_in(chat_id, start, &sender);
            }
            ChatPageMsg::ReplyIn { chat_id, target } => {
                self.compose_in(chat_id, ComposerMsg::TakeReply(target), &sender);
            }
            ChatPageMsg::ShowMessage {
                chat_id: Some(chat_id),
                message_id,
            } => {
                self.pending_jump = Some((chat_id, message_id.into()));
                self.visit(Place::Chat(chat_id), &sender);
            }
            ChatPageMsg::ShowMessage {
                chat_id: None,
                message_id,
            } => self.history.emit(HistoryMsg::JumpTo(message_id.into())),
            ChatPageMsg::ForwardIn { chat_id, forward } => {
                self.compose_in(chat_id, ComposerMsg::Forward(forward), &sender);
            }
            ChatPageMsg::Escape if self.is_searching && self.person_id.is_none() => {
                self.header.emit(HeaderMsg::SetSearching(false));
            }
            ChatPageMsg::Escape if self.panel.shows_sidebar() => {
                sender.input(ChatPageMsg::TogglePicker);
            }
            ChatPageMsg::Escape | ChatPageMsg::StepBack => self.step_back(&sender),
            ChatPageMsg::PreviewEffect(id) => self.history.emit(HistoryMsg::PreviewEffect(id)),
            ChatPageMsg::Step(step) => self.composer.emit(ComposerMsg::Step(step)),
            ChatPageMsg::Scroll(step) => self.history.emit(HistoryMsg::Step(step)),
            // The message box isn't there to show it.
            ChatPageMsg::Type(_) | ChatPageMsg::Paste if self.is_selecting => {}
            ChatPageMsg::Type(typed) => self.composer.emit(ComposerMsg::Type(typed)),
            ChatPageMsg::Paste => self.composer.emit(ComposerMsg::Paste),
            ChatPageMsg::FocusComposer => self.composer.emit(ComposerMsg::Focus),
            ChatPageMsg::AttachFiles => {
                if self.chat_id.is_some() && self.person_id.is_none() && self.can_write {
                    self.composer.emit(ComposerMsg::PickFiles);
                }
            }
            ChatPageMsg::EditLast => self.history.emit(HistoryMsg::EditLast),
            ChatPageMsg::MediaEditChanged {
                chat_id,
                message_id,
            } => self.history.emit(HistoryMsg::MediaEditChanged {
                chat_id,
                message_id,
            }),
            ChatPageMsg::StepReply { from, is_older } => {
                self.history.emit(HistoryMsg::StepReply { from, is_older });
            }
            ChatPageMsg::Search => self.search(&sender),
            ChatPageMsg::Record => {
                if self.chat_id.is_some() && self.person_id.is_none() {
                    self.composer.emit(ComposerMsg::Record);
                }
            }
            ChatPageMsg::Leave => {
                self.history.emit(HistoryMsg::FlushDelete);
                self.leave_all();
                self.composer.emit(ComposerMsg::FlushDraft);
            }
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
            ChatPageMsg::SearchClosed => {
                self.end_search();
                self.composer.emit(ComposerMsg::Focus);
            }
            ChatPageMsg::SearchPanel(is_shown) => self.has_results = is_shown,
            ChatPageMsg::SearchQuery(query) => self.history.emit(HistoryMsg::Searched(query)),
            ChatPageMsg::SearchJump(message_id) => {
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
        if self.look_id != self.chat_id {
            self.update_look();
            self.load_tags(&sender);
        }
        self.update_drop();
        self.update_picker(&sender);
        self.update_requests();
    }

    fn update_cmd(&mut self, cmd: ChatPageCmd, sender: ComponentSender<Self>, _root: &Self::Root) {
        let (place, thread) = match cmd {
            ChatPageCmd::Thread(place, thread) => (place, thread),
            ChatPageCmd::Tags(tags) => {
                self.store.borrow_mut().saved.set_tags(tags);
                self.history.emit(HistoryMsg::ChatChanged);
                return;
            }
            ChatPageCmd::SavedCount { id, count } => return self.on_saved_count(id, count),
        };
        // Something else was opened meanwhile.
        let Some(visit) = self.visit.take_if(|visit| visit.place == place) else {
            return;
        };
        match thread {
            Ok(thread) => self.open_thread(thread, visit, &sender),
            Err(error) => {
                let _ = sender.output(ChatPageOutput::Toast(error.message));
            }
        }
        self.update_back();
        if self.look_id != self.chat_id {
            self.update_look();
            self.load_tags(&sender);
        }
        self.update_drop();
        self.update_picker(&sender);
    }
}

impl ChatPage {
    pub fn shown(&self) -> Rc<Cell<Shown>> {
        self.shown.clone()
    }

    fn page(&self) -> &'static str {
        if self.chat_id.is_none() {
            return "empty";
        }
        "chat"
    }

    fn update_back(&mut self) {
        self.shown.set(match self.page() {
            _ if self.person_id.is_some() => Shown::Profile,
            "empty" => Shown::Nothing,
            _ => Shown::Chat,
        });
        let has_back = self.is_collapsed || !self.trail.is_empty();
        self.can_go_back.set(has_back || self.person_id.is_some());
        if has_back != self.has_back {
            self.has_back = has_back;
            self.header.emit(HeaderMsg::SetBack(has_back));
        }
    }

    fn update_drop(&self) {
        media_drag::set_open_chat(self.chat_id);
        self.drop_card
            .set_can_drop(self.chat_id.is_some() && self.can_write);
    }

    fn update_picker(&self, sender: &ComponentSender<Self>) {
        let has_room = !self.panel.is_collapsed();
        let is_shown = (self.wants_picker || self.has_results) && has_room;
        // While the panel slides away it keeps what it shows.
        if is_shown {
            self.dock.show_results(self.has_results);
        }
        if self.wants_picker && has_room {
            let composer = self.composer.sender().clone();
            let input = sender.input_sender().clone();
            self.dock.build(
                &self.panel,
                self.pick_ways.clone(),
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
            Some(thread) => Some(thread.place()),
            None if self.is_schedule => self.chat_id.map(Place::Schedule),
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
        } else {
            self.show_person(None);
        }
    }

    fn step_back(&mut self, sender: &ComponentSender<Self>) {
        if self.trail.is_empty() && self.person_id.is_none() {
            let _ = sender.output(ChatPageOutput::Back);
        } else {
            self.back(sender);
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

        if let Place::Schedule(chat_id) = place {
            self.visit = None;
            self.open_schedule(chat_id, visit);
            return;
        }

        if let Place::Chat(chat_id) = place
            && !visit.is_back
            && !self.has_pending(chat_id)
            && self.store.borrow().shows_topics(chat_id)
        {
            self.visit = None;
            let _ = sender.output(ChatPageOutput::OpenTopics(chat_id));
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
            Place::Topic { chat_id, topic_id } => sender.oneshot_command(async move {
                let thread = Thread::load_topic(chat_id, topic_id).await;
                ChatPageCmd::Thread(place, thread.map(Arc::new))
            }),
            Place::Saved(id) => {
                if let Some(thread) = self.saved_thread(id)
                    && let Some(visit) = self.visit.take()
                {
                    self.open_thread(Arc::new(thread), visit, sender);
                }
            }
            Place::Schedule(_) | Place::Profile(_) => {}
        }
    }

    /// Something waits for all of the group's messages to show.
    fn has_pending(&self, chat_id: i64) -> bool {
        let (jump, compose) = (&self.pending_jump, &self.pending_compose);
        jump.as_ref().is_some_and(|(id, _)| *id == chat_id)
            || compose.as_ref().is_some_and(|(id, _)| *id == chat_id)
    }

    /// The open topic got another name or icon, or was closed.
    fn on_topic_changed(&mut self, info: &ForumTopicInfo) {
        let Some(thread) = &mut self.thread else {
            return;
        };
        let is_open = thread.forum_topic().is_some_and(|open| {
            (open.chat_id, open.forum_topic_id) == (info.chat_id, info.forum_topic_id)
        });
        if is_open {
            Arc::make_mut(thread).kind = Kind::Topic(info.clone());
            self.header.emit(HeaderMsg::ThreadChanged(thread.clone()));
            self.composer
                .emit(ComposerMsg::ThreadChanged(thread.clone()));
        }
    }

    /// A topic, or a saved chat, picked in the list beside the chat.
    fn open_listed(&mut self, thread: Thread, sender: &ComponentSender<Self>) {
        let place = thread.place();
        self.listed_id = Some(thread.chat_id);
        if self.place() == Some(place) {
            self.history.emit(HistoryMsg::ScrollToBottom);
            return;
        }
        self.visit = None;
        let visit = Visit {
            place,
            trail: Vec::new(),
            is_back: false,
        };
        self.open_thread(Arc::new(thread), visit, sender);
    }

    fn saved_thread(&self, id: i64) -> Option<Thread> {
        let store = self.store.borrow();
        Some(Thread::of_saved(store.my_id(), store.saved.chat(id)?))
    }

    /// For the names on the tags of the messages.
    fn load_tags(&self, sender: &ComponentSender<Self>) {
        let store = self.store.borrow();
        let chat = self.chat_id.and_then(|id| store.chats.get(&id));
        if chat.is_some_and(|chat| store.is_saved_messages(chat)) {
            sender.oneshot_command(async move {
                let request = functions::get_saved_messages_tags(0, tdlib::client_id());
                ChatPageCmd::Tags(match request.await {
                    Ok(SavedMessagesTags::SavedMessagesTags(found)) => found.tags,
                    Err(_) => Vec::new(),
                })
            });
        }
    }

    fn count_saved(&self, sender: &ComponentSender<Self>) {
        let Some(thread) = &self.thread else {
            return;
        };
        if thread.saved_from().is_none() {
            return;
        }
        let id = thread.id;
        sender.oneshot_command(async move {
            let request = functions::search_saved_messages(
                id,
                None,
                String::new(),
                0,
                0,
                1,
                tdlib::client_id(),
            );
            let count = match request.await {
                Ok(FoundChatMessages::FoundChatMessages(found)) => found.total_count,
                Err(_) => 0,
            };
            ChatPageCmd::SavedCount { id, count }
        });
    }

    fn on_saved_count(&mut self, id: i64, count: i32) {
        if let Some(thread) = &mut self.thread
            && thread.saved_from().is_some()
            && thread.id == id
            && thread.count != count
        {
            Arc::make_mut(thread).count = count;
            self.header.emit(HeaderMsg::ThreadChanged(thread.clone()));
        }
    }

    /// Whose profile the header opens.
    fn info_id(&self) -> Option<i64> {
        let source = self.thread.as_ref().and_then(|thread| thread.saved_from());
        match source {
            Some(SavedMessagesTopicType::SavedFromChat(from)) => Some(from.chat_id),
            Some(SavedMessagesTopicType::AuthorHidden) => None,
            Some(SavedMessagesTopicType::MyNotes) | None => self.chat_id,
        }
    }

    fn ground_classes(&self) -> Vec<&str> {
        let mut classes = vec!["chat-ground"];
        // Telegram's backgrounds take the place of the app's own.
        classes.extend((!self.has_look).then_some("chat-wallpaper"));
        classes.extend(self.colors.class());
        classes
    }

    fn update_look(&mut self) {
        self.look_id = self.chat_id;
        let store = self.store.borrow();
        let chat = self.chat_id.and_then(|id| store.chats.get(&id));
        let look = chat.and_then(|chat| wallpaper::look_of(&store, chat));
        let colors = chat.and_then(|chat| wallpaper::colors_of(&store, chat));
        drop(store);
        self.has_look = look.is_some();
        self.backdrop.show(look);
        self.colors.show(colors);
    }

    fn on_group_info(&self, update: &UpdateSupergroupFullInfo) {
        let chat_id = self.store.borrow().chat_of_supergroup(update.supergroup_id);
        if let Some(chat_id) = chat_id.filter(|id| Some(*id) == self.chat_id) {
            self.composer.emit(ComposerMsg::SlowMode {
                chat_id,
                info: Box::new(update.supergroup_full_info.clone()),
            });
        }
    }

    fn update_requests(&self) {
        let chat_id = self.chat_id.filter(|_| !self.is_part());
        self.requests.show(&self.store.borrow(), chat_id);
        self.strangers.show(chat_id);
    }

    fn open_requests(&self, sender: &ComponentSender<Self>) {
        let group = {
            let store = self.store.borrow();
            let chat = self.chat_id.and_then(|id| store.chats.get(&id));
            chat.and_then(|chat| Group::of(&store, chat))
        };
        if let Some(group) = group {
            let sender = sender.clone();
            invites::requests::present(&self.panel, &self.store, group, move |id| {
                let person = members::sender_of(id);
                sender.input(ChatPageMsg::Person(ProfileOutput::Person(person)));
            });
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
                can_search: self.chat_id == Some(chat_id) && self.can_search(),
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

        let is_known = self.store.borrow().chats.contains_key(&chat_id);
        self.awaited_id = (!is_known).then_some(chat_id);
        if !is_known {
            tdlib::fire(functions::get_chat(chat_id, tdlib::client_id()));
            return;
        }

        self.chat_id = Some(chat_id);
        self.enter(chat_id);
        self.header.emit(HeaderMsg::Open(chat_id));
        self.search.emit(ChatSearchMsg::Open(chat_id, None));
        self.composer.emit(ComposerMsg::Open(chat_id));
        if let Some((_, msg)) = self.pending_compose.take_if(|(id, _)| *id == chat_id) {
            self.composer.emit(msg);
        }
        tdlib::fire(functions::open_chat(chat_id, tdlib::client_id()));
        self.pinned.emit(PinnedMsg::Open(chat_id, None));
        self.history.emit(HistoryMsg::Open(chat_id));
        if is_back {
            self.history.emit(HistoryMsg::Return);
        }
        if let Some((_, target)) = self.pending_jump.take_if(|(id, _)| *id == chat_id) {
            self.history.emit(HistoryMsg::JumpTo(target));
        }
    }

    /// Before the first message shows: what it may download depends on the chat.
    fn enter(&self, chat_id: i64) {
        let store = self.store.borrow();
        automatic::enter(match store.chats.get(&chat_id) {
            Some(chat) if is_channel(chat) => auto_download::Place::Channels,
            Some(chat) if store::is_group(chat) => auto_download::Place::Groups,
            _ => auto_download::Place::PrivateChats,
        });
    }

    fn open_thread(&mut self, thread: Arc<Thread>, visit: Visit, sender: &ComponentSender<Self>) {
        self.show_person(None);
        self.close();
        let chat_id = thread.chat_id;
        self.trail = visit.trail;
        self.chat_id = Some(chat_id);
        self.enter(chat_id);
        self.thread = Some(thread.clone());
        self.header.emit(HeaderMsg::OpenThread(thread.clone()));
        self.composer.emit(ComposerMsg::OpenThread(thread.clone()));
        if thread.is_topic() {
            let topic = Some(thread.topic());
            self.search.emit(ChatSearchMsg::Open(chat_id, topic));
        }
        if let Some(topic) = thread.forum_topic() {
            let topic_id = Some(topic.forum_topic_id);
            self.pinned.emit(PinnedMsg::Open(chat_id, topic_id));
        }
        self.count_saved(sender);
        tdlib::fire(functions::open_chat(chat_id, tdlib::client_id()));
        self.history.emit(HistoryMsg::OpenThread(thread));
    }

    /// Only a part of the chat's messages is shown.
    fn is_part(&self) -> bool {
        self.thread.is_some() || self.is_schedule
    }

    fn can_search(&self) -> bool {
        let is_topic = |thread: &Arc<Thread>| thread.is_topic();
        !self.is_schedule && self.thread.as_ref().is_none_or(is_topic)
    }

    fn open_schedule(&mut self, chat_id: i64, visit: Visit) {
        self.show_person(None);
        self.close();
        self.trail = visit.trail;
        self.chat_id = Some(chat_id);
        self.is_schedule = true;
        self.header.emit(HeaderMsg::OpenSchedule(chat_id));
        self.composer.emit(ComposerMsg::OpenSchedule(chat_id));
        tdlib::fire(functions::open_chat(chat_id, tdlib::client_id()));
        self.history.emit(HistoryMsg::OpenSchedule(chat_id));
    }

    fn leave_all(&mut self) {
        self.close();
        self.show_person(None);
        self.trail.clear();
        self.visit = None;
        self.listed_id = None;
        self.awaited_id = None;
    }

    fn close(&mut self) {
        let Some(chat_id) = self.chat_id.take() else {
            return;
        };

        self.thread = None;
        self.is_schedule = false;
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
            HistoryOutput::ShowTag(tag) => {
                self.search.emit(ChatSearchMsg::Tag(Some(tag)));
                self.search(sender);
            }
            HistoryOutput::OpenProfile(chat_id) => self.visit(Place::Profile(chat_id), sender),
            HistoryOutput::StartBot {
                chat_id,
                parameter,
                is_automatic,
            } => {
                let start = ComposerMsg::OfferStart {
                    parameter,
                    is_automatic,
                };
                self.compose_in(chat_id, start, sender);
            }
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
            HistoryOutput::Write { chat_id, text } => match chat_id {
                Some(chat_id) => self.compose_in(chat_id, ComposerMsg::Write(text), sender),
                None => self.composer.emit(ComposerMsg::Write(text)),
            },
            HistoryOutput::SendCommand(command) => {
                self.composer.emit(ComposerMsg::SendCommand(command));
            }
            HistoryOutput::Mention(id) => self.composer.emit(ComposerMsg::Mention(id)),
            HistoryOutput::SearchFrom(member) => {
                self.search(sender);
                self.search.emit(ChatSearchMsg::From(Some(member)));
            }
            HistoryOutput::Edit(target) => self.composer.emit(ComposerMsg::Edit(target)),
            HistoryOutput::Pin(message_id) => self.pinned.emit(PinnedMsg::Pin(message_id)),
            HistoryOutput::Unpin(message_id) => self.pinned.emit(PinnedMsg::Unpin(message_id)),
            HistoryOutput::PinChanged => self.pinned.emit(PinnedMsg::PinChanged),
            HistoryOutput::PinnedDeleted(ids) => self.pinned.emit(PinnedMsg::Deleted(ids)),
            HistoryOutput::Selection(summary) => self.show_selection(summary),
            HistoryOutput::Translation(offer) => self.translate.show(offer.as_ref()),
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
            ProfileOutput::Chat(chat_id) => self.visit(Place::Chat(chat_id), sender),
            ProfileOutput::OpenMessage {
                chat_id,
                message_id,
            } => {
                self.pending_jump = Some((chat_id, message_id.into()));
                self.visit(Place::Chat(chat_id), sender);
            }
            ProfileOutput::Hide => self.back(sender),
            ProfileOutput::Search => {
                self.back(sender);
                self.header.emit(HeaderMsg::SetSearching(true));
            }
            ProfileOutput::Link(uri) => self.history.emit(HistoryMsg::Link(uri)),
            ProfileOutput::Community(id) => {
                let _ = sender.output(ChatPageOutput::OpenCommunity(id));
            }
            ProfileOutput::Person(person) => self.history.emit(HistoryMsg::OpenPerson(person)),
            ProfileOutput::Toast(text) => {
                let _ = sender.output(ChatPageOutput::Toast(text));
            }
        }
    }

    fn show_selection(&mut self, summary: Option<Summary>) {
        self.is_selecting = summary.is_some();
        self.selection.emit(SelectionMsg::Set(summary));
        self.header.emit(HeaderMsg::SetSelecting(summary.is_some()));
        let [cancel, copy, delete] = &self.selection_actions;
        cancel.set_enabled(summary.is_some());
        copy.set_enabled(summary.is_some_and(|summary| summary.can_copy));
        delete.set_enabled(summary.is_some_and(|summary| summary.count > 0));
    }

    fn search(&mut self, sender: &ComponentSender<Self>) {
        // Another person's profile isn't this chat.
        if !self.can_search() || self.person_id.is_some_and(|id| self.chat_id != Some(id)) {
            return;
        }
        if self.person_id.is_some() {
            self.back(sender);
        }
        if self.is_searching {
            self.search.emit(ChatSearchMsg::Focus);
        } else {
            self.header.emit(HeaderMsg::SetSearching(true));
        }
    }

    fn end_search(&mut self) {
        self.is_searching = false;
        // Hidden, not just collapsed: the top-bar box adds its 6 px spacing before any
        // visible child, so a closed search bar made the header 53 px instead of 47.
        self.search.widget().set_visible(false);
        self.search.emit(ChatSearchMsg::Activate(false));
        self.header.emit(HeaderMsg::SetSearching(false));
    }
}

/// Without a chat the header has nothing to put on its card.
fn pane_classes(has_chat: bool) -> &'static [&'static str] {
    if has_chat {
        &["chat-pane"]
    } else {
        &["chat-pane", "no-chat"]
    }
}

/// Lays the found messages over the chat. A click beside them closes them.
fn place_results(content: &gtk::Overlay, search: &Controller<ChatSearch>) {
    let results = search.model().results();
    content.add_overlay(&results);
    let click = gtk::GestureClick::builder()
        .button(0)
        .propagation_phase(gtk::PropagationPhase::Capture)
        .build();
    let input = search.sender().clone();
    click.connect_pressed(move |click, _, x, y| {
        let picked = click
            .widget()
            .and_then(|content| content.pick(x, y, gtk::PickFlags::DEFAULT));
        let is_beside = picked.is_none_or(|it| it != results && !it.is_ancestor(&results));
        if results.is_visible() && is_beside {
            input.emit(ChatSearchMsg::CloseList);
        }
    });
    content.add_controller(click);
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
