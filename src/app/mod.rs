mod accounts;
mod chat_window;
pub mod first_look;
mod keys;
mod last_chat;
mod notifications;
pub mod outside_links;
mod router;
mod scheduled;
mod session;
mod sidebar_resize;
mod window_size;
mod windows;

use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::{gio, glib};
use relm4::{
    Component, ComponentController, ComponentParts, ComponentSender, Controller, adw, gtk,
};
use tdlib_rs::enums::{AuthorizationState, Update};
use tdlib_rs::types::{ForumTopic, Message, User};
use tdlib_rs::{Answer, Received};

use crate::bench;
use crate::components::composer;
use crate::components::crop;
use crate::components::links;
use crate::components::touchpad;
use crate::components::widgets::{close_dialogs_on_outside_click, confirm, track_dark_style};
use crate::features::auth::{AuthMsg, AuthOutput, AuthPage};
use crate::features::chat::preview::ChatPreview;
use crate::features::chat::{ChatPage, ChatPageMsg, ChatPageOutput, Shown};
use crate::features::chat_removal::{self, Removal};
use crate::features::communities;
use crate::features::lock;
use crate::features::media::{self, viewer};
use crate::features::new_channel;
use crate::features::new_group::{NewGroup, NewGroupMsg, NewGroupOutput};
use crate::features::picker::{dock, favorites};
use crate::features::player;
use crate::features::settings::{self, Settings, SettingsMsg, SettingsOutput};
use crate::features::sidebar::{
    Page, RowKey, SelectDirection, Sidebar, SidebarMsg, SidebarOutput, global_search,
    quick_switcher, recent_switcher,
};
use crate::libs::frame_log;
use crate::libs::tdlib::{fire, run};
use crate::libs::{paths, recorder, tdlib, video_clip, video_edit, video_note};
use crate::modules::shortcuts::{self, Shortcut};
use crate::modules::store::SharedStore;
use crate::modules::{power, preferences};
use accounts::Accounts;
use chat_window::ChatWindowOutput;
use recent_switcher::RecentSwitcher;
use scheduled::Scheduled;
use session::{Replay, Target};
use windows::OwnWindow;

const COLLAPSED_SIDEBAR_MIN_WIDTH: f64 = 0.0;
const COLLAPSED_SIDEBAR_MAX_WIDTH: f64 = 10_000.0;
const ARCHIVED_CHATS: i32 = 20;
const CHATS_AT_ONCE: i32 = 100;
/// The rows of the last ones are made meanwhile.
const BETWEEN_CHATS: Duration = Duration::from_millis(300);
const QUIT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);
/// How long a deleted message can be brought back with Undo.
const DELETE_UNDO_SECONDS: u32 = 5;

struct WindowAction {
    name: &'static str,
    title: fn() -> String,
    accels: &'static [&'static str],
    msg: fn() -> AppMsg,
}

const ACTIONS: &[WindowAction] = &[
    WindowAction {
        name: "quit",
        title: || gettext("Quit"),
        accels: &["<Control>q"],
        msg: || AppMsg::Quit,
    },
    WindowAction {
        name: "shortcuts",
        title: || gettext("Keyboard Shortcuts"),
        accels: &["<Control>question", "<Control>slash"],
        msg: || AppMsg::ShowShortcuts,
    },
    WindowAction {
        name: "about",
        title: || gettext("About Telegnome"),
        accels: &[],
        msg: || AppMsg::ShowAbout,
    },
    WindowAction {
        name: "show-playing",
        title: || gettext("Show in Chat"),
        accels: &[],
        msg: || AppMsg::ShowPlaying,
    },
    WindowAction {
        name: "log-out",
        title: || gettext("Log Out"),
        accels: &[],
        msg: || AppMsg::LogOut,
    },
    WindowAction {
        name: "quick-search",
        title: || gettext("Quick Search"),
        accels: &["<Control>k"],
        msg: || AppMsg::QuickSearch,
    },
    WindowAction {
        name: "search",
        title: || gettext("Global Search"),
        accels: &["<Control><Shift>f"],
        msg: || AppMsg::Search,
    },
    WindowAction {
        name: "search-messages",
        title: || gettext("Search Messages"),
        accels: &["<Control>f"],
        msg: || AppMsg::SearchMessages,
    },
    WindowAction {
        name: "record",
        title: || gettext("Record Voice/Video Message"),
        accels: &["<Control>r"],
        msg: || AppMsg::Record,
    },
    WindowAction {
        name: "settings",
        title: || gettext("Settings"),
        accels: &["<Control>comma"],
        msg: || AppMsg::ShowSettings,
    },
    WindowAction {
        name: "sticker-settings",
        title: || gettext("Stickers and Emoji"),
        accels: &[],
        msg: || AppMsg::ShowStickerSettings,
    },
    WindowAction {
        name: "chats",
        title: || gettext("Chats"),
        accels: &[],
        msg: || AppMsg::ShowPage(Page::Chats),
    },
    WindowAction {
        name: "contacts",
        title: || gettext("Contacts"),
        accels: &[],
        msg: || AppMsg::ShowPage(Page::Contacts),
    },
    WindowAction {
        name: "calls",
        title: || gettext("Calls"),
        accels: &[],
        msg: || AppMsg::ShowPage(Page::Calls),
    },
    WindowAction {
        name: "toggle-sidebar",
        title: || gettext("Toggle Chat List"),
        accels: &["F9"],
        msg: || AppMsg::ToggleSidebar,
    },
    WindowAction {
        name: "back",
        title: || gettext("Back"),
        accels: &["<Alt>Left", "<Control>bracketleft"],
        msg: || AppMsg::Back,
    },
    WindowAction {
        name: "next-chat",
        title: || gettext("Next Chat"),
        accels: &["<Alt>Down"],
        msg: || AppMsg::SelectChat(SelectDirection::Next),
    },
    WindowAction {
        name: "previous-chat",
        title: || gettext("Previous Chat"),
        accels: &["<Alt>Up"],
        msg: || AppMsg::SelectChat(SelectDirection::Previous),
    },
    WindowAction {
        name: "recent-chats",
        title: || gettext("Recent Chats"),
        accels: &["<Control>Tab"],
        msg: || AppMsg::RecentChats(SelectDirection::Next),
    },
    WindowAction {
        name: "recent-chats-back",
        title: || gettext("Recent Chats, Backwards"),
        accels: &["<Control><Shift>Tab"],
        msg: || AppMsg::RecentChats(SelectDirection::Previous),
    },
    WindowAction {
        name: "saved-messages",
        title: || gettext("Saved Messages"),
        accels: &["<Control>0"],
        msg: || AppMsg::SavedMessages,
    },
    WindowAction {
        name: "attach-files",
        title: || gettext("Attach File"),
        accels: &["<Control>o"],
        msg: || AppMsg::AttachFiles,
    },
    WindowAction {
        name: "account-menu",
        title: || gettext("Accounts"),
        accels: &["<Control><Shift>m"],
        msg: || AppMsg::AccountMenu,
    },
    WindowAction {
        name: "new-group",
        title: || gettext("New Group"),
        accels: &["<Control>n"],
        msg: || AppMsg::NewGroup(Vec::new()),
    },
    WindowAction {
        name: "new-channel",
        title: || gettext("New Channel"),
        accels: &[],
        msg: || AppMsg::NewChannel,
    },
    WindowAction {
        name: "lock",
        title: || gettext("Lock"),
        accels: &["<Control>l"],
        msg: || AppMsg::Lock,
    },
    WindowAction {
        name: "add-account",
        title: || gettext("Add Account"),
        accels: &[],
        msg: || AppMsg::AddAccount,
    },
    WindowAction {
        name: "close-chat",
        title: || gettext("Close Chat"),
        accels: &["<Control>w"],
        msg: || AppMsg::CloseChat,
    },
];

impl AppMsg {
    fn is_shortcut(&self) -> bool {
        matches!(
            self,
            AppMsg::Search
                | AppMsg::SearchMessages
                | AppMsg::QuickSearch
                | AppMsg::Record
                | AppMsg::SavedMessages
                | AppMsg::AttachFiles
                | AppMsg::AccountMenu
                | AppMsg::OpenChatAt(_)
                | AppMsg::ShowSettings
                | AppMsg::ShowStickerSettings
        )
    }
}

pub struct App {
    /// Of the shown account.
    store: SharedStore,
    accounts: Accounts,
    /// Set from leaving an account until the next one shows.
    switching: Option<Target>,
    replay: Option<Replay>,
    /// A chat to open once its account shows.
    pending_chat: Option<i64>,
    /// The account and chat of a notification that was clicked while the app was locked.
    after_unlock: Option<(u32, i64)>,
    /// A link from another app that came before the chats, or while the app was locked.
    waiting_link: Option<String>,
    auth: Controller<AuthPage>,
    sidebar: Controller<Sidebar>,
    chat_page: Controller<ChatPage>,
    /// The chats in windows of their own.
    chat_windows: Vec<OwnWindow>,
    /// A chat that gets its own window once the draft written here is stored.
    awaited_window: Option<i64>,
    preview: Option<ChatPreview>,
    /// While everything closes: the main window's draft is stored.
    is_draft_saved: bool,
    settings: Controller<Settings>,
    new_group: Controller<NewGroup>,
    is_ready: bool,
    /// Quit requested: the next `Closed` ends the app instead of starting a new client.
    is_quitting: bool,
    /// A chat was opened by the user: the narrow layout shows it instead of the list.
    shows_chat: bool,
    /// Settings fill the content pane; a collapsed window then hides the list.
    shows_settings: bool,
    /// The user hid the chat list in a window with room for it.
    is_sidebar_hidden: bool,
    /// The sidebar's page; the content pane shows Settings or the Contacts empty state for theirs.
    page: Page,
    /// The chat behind Settings and Contacts; picking Chats brings it back.
    open_chat: Option<i64>,
    /// The Undo toast of a deleted message, while it is shown.
    delete_toast: Option<adw::Toast>,
    /// The chats that go once their toasts are gone.
    removals: Vec<(Removal, adw::Toast)>,
    scheduled: Scheduled,
    /// The chats opened last, the latest first.
    recent: Vec<i64>,
    recent_switcher: Option<Rc<RecentSwitcher>>,
}

#[derive(Debug)]
pub enum AppMsg {
    /// An update of the client with this id.
    From(i32, Box<Update>),
    /// Waits its turn behind the updates before it: they bring the people and chats in it.
    Answer(Answer),
    /// The state of the client that is shown from now on.
    Replay(i32, Vec<Update>),
    LoggedIn(u32, Box<User>),
    AddAccount,
    Lock,
    Unlock(lock::Event),
    CancelLogin,
    /// The accounts count from 0, as Settings lists them.
    SwitchAccount(u32),
    ShowAccountChat(u32, i64),
    OpenChat(i64),
    OpenWindow(i64),
    /// From a chat's own window, by its number.
    Window(usize, ChatWindowOutput),
    PreviewChat(i64),
    /// A group with topics, as one chat.
    OpenWhole(i64),
    OpenTopics(i64),
    OpenCommunity(i64),
    OpenTopic(Box<ForumTopic>),
    /// The messages saved from one chat.
    OpenSaved(i64),
    /// The chats show again instead of the topics.
    TopicsClosed,
    OpenInfo(i64),
    /// A message found by a global search: its chat opens and jumps to the message.
    OpenMessage {
        chat_id: i64,
        message_id: i64,
    },
    /// Files dropped on a chat in the list.
    DropFiles {
        chat_id: i64,
        paths: Vec<PathBuf>,
    },
    /// The startup chat: opened without leaving the list on narrow windows.
    RestoreChat(i64),
    ChatsLoaded,
    /// The scheduled messages of a chat.
    Scheduled(Vec<Message>),
    ShowChat(i64),
    /// A link that leads to something inside Telegram.
    TelegramLink(String),
    /// The message of the song or voice message that plays.
    ShowPlaying,
    CloseChat,
    Escape,
    /// The left arrow, as the back button of the page that shows.
    StepBack,
    RecentChats(SelectDirection),
    PickRecentChat,
    /// Those of other devices and earlier runs.
    RecentLoaded(Vec<i64>),
    SavedMessages,
    AttachFiles,
    AccountMenu,
    /// Counts from 0.
    OpenChatAt(u32),
    /// To the chat or profile that was open before.
    Back,
    Collapsed(bool),
    Page(Page),
    SettingsBack,
    SelectChat(SelectDirection),
    /// Counts the folder tabs from 0, "All Chats" included.
    SelectFolder(i32),
    Search,
    SearchMessages,
    /// A hashtag, and the chat to search it in first.
    SearchTag(String, Option<i64>),
    QuickSearch,
    Record,
    ShowSettings,
    ShowStickerSettings,
    ToggleSidebar,
    Toast(String),
    MessageStyleChanged,
    LookChanged,
    BadgeChanged,
    DeletePending(i64),
    RemoveChat(Removal),
    UndoRemoval(i64),
    FinishRemoval(i64),
    /// The server took the chat away, or didn't.
    Removed {
        chat_id: i64,
        error: Option<String>,
    },
    /// The open chat's draft is stored: TDLib can close.
    DraftSaved,
    /// Asks the sidebar for it, which answers with `Page`.
    ShowPage(Page),
    /// With these users in it already.
    NewGroup(Vec<i64>),
    NewChannel,
    ShowShortcuts,
    ShowAbout,
    LogOut,
    Quit,
}

#[relm4::component(pub)]
impl Component for App {
    type Init = ();
    type Input = AppMsg;
    type Output = ();
    type CommandOutput = ();

    view! {
        adw::ApplicationWindow {
            set_title: Some("Telegnome"),
            set_width_request: 360,
            set_height_request: 294,

            // The media viewer comes over everything.
            #[name = "stage"]
            gtk::Overlay {
                add_css_class: viewer::STAGE_CLASS,

                #[wrap(Some)]
                #[name = "toasts"]
                set_child = &adw::ToastOverlay {
                    gtk::Stack {
                        set_transition_type: gtk::StackTransitionType::Crossfade,

                        add_named: (model.auth.widget(), Some("auth")),

                        // Not a NavigationSplitView: that one moves both panes into a new
                        // NavigationView on every collapse, and re-rooting a widget tree drops
                        // every label's Pango layout (`gtk_label_root`) and restyles every
                        // node. Here the panes keep their parents: collapsing only turns the
                        // sidebar into a full-width overlay that slides over the chat.
                        #[name = "split_view"]
                        add_named[Some("main")] = &adw::OverlaySplitView {
                            // The chat page has its own swipe: it goes back page by page.
                            set_enable_show_gesture: false,
                            // Swiping the list away would only reveal an empty chat pane.
                            set_enable_hide_gesture: false,
                            set_sidebar: Some(model.sidebar.widget()),
                            #[wrap(Some)]
                            #[name = "content_overlay"]
                            set_content = &gtk::Overlay {
                                #[wrap(Some)]
                                set_child = &gtk::Stack {
                                set_hhomogeneous: false,
                                set_vhomogeneous: false,
                                set_transition_type: gtk::StackTransitionType::None,

                                add_named: (model.chat_page.widget(), Some("chat")),
                                add_named: (model.settings.widget(), Some("settings")),
                                add_named[Some("contacts")] = &adw::ToolbarView {
                                    add_top_bar: &player_bar,

                                    #[wrap(Some)]
                                    set_content = &adw::StatusPage {
                                        add_css_class: "status-icon-circle",
                                        set_icon_name: Some("ggram-contacts-symbolic"),
                                        set_title: &gettext("Choose a Contact"),
                                        set_description: Some(&gettext("Pick a contact to start a chat")),
                                    },
                                },

                                #[watch]
                                set_visible_child_name: model.content_name(),
                                },
                            },
                            // Pinned, the list stays up when the window collapses; unpinned,
                            // collapsing shows the open chat. Neither case animates.
                            #[watch]
                            set_pin_sidebar: !model.shows_content(),

                            connect_collapsed_notify[sender] => move |split| {
                                sender.input(AppMsg::Collapsed(split.is_collapsed()));
                            },
                            connect_show_sidebar_notify[sender] => move |split| {
                                if split.is_collapsed() && split.shows_sidebar() {
                                    sender.input(AppMsg::CloseChat);
                                }
                            },
                        },

                        // After the pages, so the names exist when first applied.
                        #[watch]
                        set_visible_child_name: if model.is_ready { "main" } else { "auth" },
                    },
                },
            },
        }
    }

    fn init(_: (), root: Self::Root, sender: ComponentSender<Self>) -> ComponentParts<Self> {
        // Before the pages: the history is laid out for bubbles or without them.
        let preferences = preferences::load();
        settings::apply_appearance(&preferences);
        media::automatic::apply(&preferences);
        power::start(&preferences, media::animation::start_all);
        for directory in [
            recorder::DIRECTORY,
            video_note::DIRECTORY,
            video_clip::DIRECTORY,
            composer::paste::DIRECTORY,
            crop::DIRECTORY,
            video_edit::DIRECTORY,
            media::song_cover::DIRECTORY,
        ] {
            paths::remove_stale_cache_files(directory);
        }
        let store = SharedStore::default();
        player::init(store.clone());
        let auth = AuthPage::builder()
            .launch(())
            .forward(sender.input_sender(), |out| match out {
                AuthOutput::Toast(error) => AppMsg::Toast(error),
                AuthOutput::Cancel => AppMsg::CancelLogin,
            });
        let sidebar = Sidebar::builder().launch(store.clone()).forward(
            sender.input_sender(),
            |out| match out {
                SidebarOutput::Open(chat_id) => AppMsg::OpenChat(chat_id),
                SidebarOutput::OpenMessage {
                    chat_id,
                    message_id,
                } => AppMsg::OpenMessage {
                    chat_id,
                    message_id,
                },
                SidebarOutput::OpenTopic(topic) => AppMsg::OpenTopic(topic),
                SidebarOutput::OpenSaved(id) => AppMsg::OpenSaved(id),
                SidebarOutput::OpenWhole(chat_id) => AppMsg::OpenWhole(chat_id),
                SidebarOutput::TopicsClosed => AppMsg::TopicsClosed,
                SidebarOutput::OpenCommunity(id) => AppMsg::OpenCommunity(id),
                SidebarOutput::OpenInfo(chat_id) => AppMsg::OpenInfo(chat_id),
                SidebarOutput::Restore(chat_id) => AppMsg::RestoreChat(chat_id),
                SidebarOutput::Drop { chat_id, paths } => AppMsg::DropFiles { chat_id, paths },
                SidebarOutput::NewGroup => AppMsg::NewGroup(Vec::new()),
                SidebarOutput::NewChannel => AppMsg::NewChannel,
                SidebarOutput::Page(page) => AppMsg::Page(page),
                SidebarOutput::Toast(text) => AppMsg::Toast(text),
            },
        );
        let new_group =
            NewGroup::builder()
                .launch(store.clone())
                .forward(sender.input_sender(), |output| match output {
                    NewGroupOutput::Created(chat_id) => AppMsg::ShowChat(chat_id),
                    NewGroupOutput::Toast(text) => AppMsg::Toast(text),
                });
        let chat_page = ChatPage::builder().launch(store.clone()).forward(
            sender.input_sender(),
            |out| match out {
                ChatPageOutput::Toast(text) => AppMsg::Toast(text),
                ChatPageOutput::DeletePending(message_id) => AppMsg::DeletePending(message_id),
                ChatPageOutput::OpenChat(chat_id) => AppMsg::OpenWhole(chat_id),
                ChatPageOutput::OpenTopics(chat_id) => AppMsg::OpenTopics(chat_id),
                ChatPageOutput::CreateGroup(user_id) => AppMsg::NewGroup(vec![user_id]),
                ChatPageOutput::OpenCommunity(id) => AppMsg::OpenCommunity(id),
                ChatPageOutput::Back => AppMsg::CloseChat,
                ChatPageOutput::DraftSaved => AppMsg::DraftSaved,
            },
        );

        let settings = Settings::builder().launch(store.clone()).forward(
            sender.input_sender(),
            |out| match out {
                SettingsOutput::Quit => AppMsg::Quit,
                SettingsOutput::Back => AppMsg::SettingsBack,
                SettingsOutput::Toast(text) => AppMsg::Toast(text),
                SettingsOutput::MessageStyleChanged => AppMsg::MessageStyleChanged,
                SettingsOutput::LookChanged => AppMsg::LookChanged,
                SettingsOutput::BadgeChanged => AppMsg::BadgeChanged,
            },
        );

        let mut model = App {
            store,
            accounts: Accounts::load(),
            switching: None,
            replay: None,
            pending_chat: None,
            after_unlock: None,
            waiting_link: None,
            auth,
            sidebar,
            chat_page,
            chat_windows: Vec::new(),
            awaited_window: None,
            preview: None,
            is_draft_saved: false,
            settings,
            new_group,
            // The benchmark has no login: its synthetic chats show at once.
            is_ready: bench::is_enabled(),
            is_quitting: false,
            shows_chat: false,
            shows_settings: false,
            is_sidebar_hidden: false,
            page: Page::Chats,
            open_chat: None,
            delete_toast: None,
            removals: Vec::new(),
            scheduled: Scheduled::new(),
            recent: Vec::new(),
            recent_switcher: None,
        };
        let player_bar = player::bar::bar();
        let widgets = view_output!();
        window_size::install(&root);
        player::floating::install(&widgets.stage);
        close_dialogs_on_outside_click(&root);

        settings::follow_system_accent();
        track_dark_style();
        touchpad::quicken_all_windows();
        // The last matching breakpoint wins: the narrow one goes after the panel's.
        let panel_breakpoint = dock::add_breakpoint(&root, model.chat_page.widget());
        dock::install_resize(model.chat_page.widget(), panel_breakpoint.clone());
        let sidebar_breakpoint =
            add_breakpoint(&root, &widgets.split_view, model.chat_page.widget());
        sidebar_resize::install(
            &widgets.split_view,
            &widgets.content_overlay,
            sidebar_breakpoint,
            panel_breakpoint,
        );
        add_actions(&root, &sender);
        let shown = model.chat_page.model().shown();
        keys::install(
            &root,
            keys::Keys {
                chat_page: model.chat_page.widget().clone().upcast(),
                shown,
                chat: model.chat_page.sender().clone(),
                main: Some(keys::Main {
                    split_view: widgets.split_view.clone(),
                    settings: model.settings.widget().clone().upcast(),
                    search_entry: model.sidebar.model().search_entry(),
                    app: sender.input_sender().clone(),
                    sidebar: model.sidebar.sender().clone(),
                }),
            },
        );
        let (input, toasts) = (sender.input_sender().clone(), sender.input_sender().clone());
        let removal = chat_removal::actions(
            &root,
            model.store.clone(),
            move |removal| input.emit(AppMsg::RemoveChat(removal)),
            move |error| toasts.emit(AppMsg::Toast(error)),
        );
        root.insert_action_group(chat_removal::ACTION_GROUP, Some(&removal));
        let quit_sender = sender.input_sender().clone();
        root.connect_close_request(move |_| {
            quit_sender.emit(AppMsg::Quit);
            glib::Propagation::Stop
        });
        notifications::add_notification_action(&sender);

        #[cfg(feature = "bench")]
        if bench::is_enabled() {
            model.start_bench(&root, &sender);
            return ComponentParts { model, widgets };
        }

        let input = sender.input_sender().clone();
        tdlib::spawn_receiver(move |received| {
            if let Received::Update(update, client) = &received
                && let Update::AuthorizationState(state) = &**update
                && state.authorization_state == AuthorizationState::WaitTdlibParameters
            {
                session::open_database(*client, input.clone());
            }
            input.emit(match received {
                Received::Update(update, client) => AppMsg::From(client, update),
                Received::Answer(answer) => AppMsg::Answer(answer),
            });
        });
        frame_log::follow(&root);
        model.start_clients();
        let input = sender.input_sender().clone();
        lock::watch_presence(&root, move || input.emit(AppMsg::Lock));
        if lock::is_set() {
            sender.input(AppMsg::Lock);
        } else {
            first_look::hold(&root);
        }

        ComponentParts { model, widgets }
    }

    fn update_with_view(
        &mut self,
        widgets: &mut Self::Widgets,
        msg: AppMsg,
        sender: ComponentSender<Self>,
        root: &Self::Root,
    ) {
        // A dialog keeps the keys of the window behind it from working.
        if msg.is_shortcut() && (!self.is_ready || root.visible_dialog().is_some()) {
            return;
        }
        match msg {
            AppMsg::From(client, update) => self.receive(client, *update, root, &sender),
            AppMsg::Answer(answer) => answer.deliver(),
            AppMsg::Replay(client, updates) => self.replay(client, updates, root, &sender),
            AppMsg::LoggedIn(id, user) => {
                if let Some(session) = self.accounts.get(id) {
                    session.is_saved = true;
                    session.set_user(&user);
                    self.accounts.save();
                    self.show_accounts();
                }
            }
            AppMsg::Lock if lock::is_set() => {
                viewer::pip::close();
                self.show_windows(false);
                let input = sender.input_sender().clone();
                lock::lock(root, move |event| input.emit(AppMsg::Unlock(event)));
            }
            AppMsg::Lock => sender.input(AppMsg::Toast(gettext(
                "Set a passcode in Settings → Privacy to lock the app",
            ))),
            AppMsg::Unlock(event) => {
                if matches!(event, lock::Event::LogOut) {
                    lock::forget_passcode();
                    self.log_out_everywhere();
                }
                lock::unlock(root);
                self.show_windows(true);
                self.chat_page.emit(ChatPageMsg::Watched);
                if !self.shows_list(&widgets.split_view) {
                    self.chat_page.emit(ChatPageMsg::FocusComposer);
                }
                if let Some((id, chat_id)) = self.after_unlock.take() {
                    sender.input(AppMsg::ShowAccountChat(id, chat_id));
                }
                self.follow_waiting_link(&sender);
            }
            AppMsg::ShowAccountChat(id, chat_id) if lock::is_locked() => {
                root.present();
                self.after_unlock = Some((id, chat_id));
            }
            AppMsg::AddAccount => self.add_account(&sender),
            AppMsg::CancelLogin => self.cancel_login(&sender),
            AppMsg::SwitchAccount(position) => {
                if let Some(id) = self.accounts.at(position as usize) {
                    self.switch_account(id, &sender);
                }
            }
            AppMsg::ShowAccountChat(id, chat_id) if id == self.accounts.current() => {
                sender.input(AppMsg::ShowChat(chat_id));
            }
            AppMsg::ShowAccountChat(id, chat_id) => {
                root.present();
                if self.accounts.get(id).is_some() {
                    self.pending_chat = Some(chat_id);
                    self.switch_account(id, &sender);
                }
            }
            AppMsg::OpenWindow(chat_id) => self.open_window(chat_id, &sender),
            AppMsg::Window(number, output) => self.on_window(number, output, root, &sender),
            AppMsg::PreviewChat(chat_id) => {
                self.preview_chat(chat_id, root);
            }
            AppMsg::OpenChat(chat_id) | AppMsg::OpenWhole(chat_id)
                if self.present_window(chat_id) => {}
            AppMsg::OpenChat(chat_id) if self.store.borrow().shows_topics(chat_id) => {
                self.open_topics(chat_id, &widgets.split_view);
            }
            AppMsg::OpenTopics(chat_id) => self.open_topics(chat_id, &widgets.split_view),
            AppMsg::OpenCommunity(id) => {
                self.reveal_list(&widgets.split_view);
                self.sidebar.emit(SidebarMsg::OpenCommunity(id));
            }
            AppMsg::OpenWhole(chat_id) => self.show_chat(chat_id, &widgets.split_view),
            AppMsg::OpenTopic(topic) => {
                let chat_id = topic.info.chat_id;
                self.note_open(chat_id);
                self.chat_page.emit(ChatPageMsg::OpenTopic(topic));
                self.show_content(&widgets.split_view);
            }
            AppMsg::OpenSaved(id) => {
                let own_id = self.store.borrow().my_id();
                self.note_open(own_id);
                self.chat_page.emit(ChatPageMsg::OpenSaved(id));
                self.show_content(&widgets.split_view);
            }
            AppMsg::TopicsClosed => self.sidebar.emit(match self.open_chat {
                Some(chat_id) => SidebarMsg::Mark(chat_id),
                None => SidebarMsg::Unselect,
            }),
            AppMsg::OpenInfo(chat_id) => {
                self.chat_page.emit(ChatPageMsg::ShowInfo(chat_id));
                self.show_content(&widgets.split_view);
            }
            AppMsg::OpenChat(chat_id) => {
                let is_seen = self.shows_chat
                    && self.content_name() == "chat"
                    && !widgets.split_view.is_collapsed();
                if is_seen && self.open_chat == Some(chat_id) {
                    self.chat_page.emit(ChatPageMsg::ScrollToBottom);
                    return;
                }
                self.show_chat(chat_id, &widgets.split_view);
            }
            AppMsg::OpenMessage {
                chat_id,
                message_id,
            } => {
                if self.present_window(chat_id) {
                    self.tell_window(chat_id, ChatPageMsg::JumpTo(message_id));
                    return;
                }
                self.show_chat(chat_id, &widgets.split_view);
                self.chat_page.emit(ChatPageMsg::JumpTo(message_id));
            }
            AppMsg::TelegramLink(uri) if !self.is_ready || lock::is_locked() => {
                root.present();
                self.waiting_link = Some(uri);
            }
            AppMsg::TelegramLink(uri) => {
                root.present();
                // It may have been in a dialog that would cover the chat.
                if let Some(dialog) = root.visible_dialog() {
                    dialog.close();
                }
                self.chat_page.emit(ChatPageMsg::Link(uri));
            }
            AppMsg::ShowPlaying => {
                if let Some(origin) = player::track().and_then(|track| track.origin) {
                    sender.input(AppMsg::OpenMessage {
                        chat_id: origin.chat_id,
                        message_id: origin.message_id,
                    });
                }
            }
            // Its topics would take the place of the chats before anyone saw them.
            AppMsg::RestoreChat(chat_id) if self.store.borrow().shows_topics(chat_id) => {
                self.sidebar.emit(SidebarMsg::Unselect);
            }
            AppMsg::RestoreChat(chat_id) => self.open_chat(chat_id),
            AppMsg::ChatsLoaded => {
                self.sidebar.emit(SidebarMsg::Loaded);
                first_look::release_with_pictures();
                self.follow_waiting_link(&sender);
            }
            AppMsg::ShowChat(chat_id) if self.present_window(chat_id) => {}
            AppMsg::ShowChat(chat_id) => {
                root.present();
                if self.store.borrow().shows_topics(chat_id) {
                    self.open_topics(chat_id, &widgets.split_view);
                } else {
                    self.show_chat(chat_id, &widgets.split_view);
                }
            }
            AppMsg::DropFiles { chat_id, paths } => {
                if self.present_window(chat_id) {
                    self.tell_window(chat_id, ChatPageMsg::SendFiles { chat_id, paths });
                    return;
                }
                self.show_chat(chat_id, &widgets.split_view);
                self.chat_page
                    .emit(ChatPageMsg::SendFiles { chat_id, paths });
            }
            AppMsg::CloseChat => {
                self.dismiss_delete_toast();
                self.chat_page.emit(ChatPageMsg::Close);
                self.sidebar.emit(SidebarMsg::Unselect);
                self.shows_chat = false;
                self.open_chat = None;
                self.is_sidebar_hidden = false;
                widgets.split_view.set_show_sidebar(true);
                // It would go to the search field, which has other uses for the arrows.
                gtk::prelude::GtkWindowExt::set_focus(root, None::<&gtk::Widget>);
            }
            AppMsg::Escape | AppMsg::StepBack if self.page == Page::Settings => {
                self.settings.emit(SettingsMsg::Back);
            }
            AppMsg::Escape | AppMsg::StepBack if self.page != Page::Chats => {
                self.sidebar.emit(SidebarMsg::ShowPage(Page::Chats));
            }
            AppMsg::Escape if self.shows_list(&widgets.split_view) => {
                self.sidebar.emit(SidebarMsg::Escape);
            }
            AppMsg::Escape => self.chat_page.emit(ChatPageMsg::Escape),
            AppMsg::StepBack => self.chat_page.emit(ChatPageMsg::StepBack),
            AppMsg::RecentChats(direction) => self.go_through_recent(direction, root, &sender),
            AppMsg::PickRecentChat => {
                if let Some(switcher) = self.recent_switcher.take().filter(|it| it.is_open()) {
                    switcher.open_picked();
                }
            }
            AppMsg::RecentLoaded(ids) => {
                for id in ids {
                    if !self.recent.contains(&id) {
                        self.recent.push(id);
                    }
                }
            }
            AppMsg::SavedMessages => {
                let my_id = self.store.borrow().my_user().map(|user| user.id);
                if let Some(my_id) = my_id {
                    let input = sender.input_sender().clone();
                    relm4::spawn_local(async move {
                        input.emit(match global_search::open_found(my_id, true).await {
                            Ok(chat_id) => AppMsg::OpenChat(chat_id),
                            Err(error) => AppMsg::Toast(error),
                        });
                    });
                }
            }
            AppMsg::AttachFiles if self.is_chat_seen(&widgets.split_view) => {
                self.chat_page.emit(ChatPageMsg::AttachFiles);
            }
            AppMsg::AttachFiles => {}
            AppMsg::AccountMenu => {
                self.reveal_sidebar(&widgets.split_view);
                self.sidebar.emit(SidebarMsg::AccountMenu);
            }
            AppMsg::OpenChatAt(position) => {
                self.sidebar.emit(SidebarMsg::Key(RowKey::OpenAt(position)));
            }
            AppMsg::Back => self.chat_page.emit(ChatPageMsg::Back),
            AppMsg::Page(page) => {
                let was_away = self.page != Page::Chats;
                self.page = page;
                self.shows_settings = page == Page::Settings;
                match page {
                    Page::Settings => {
                        self.settings.emit(SettingsMsg::Load);
                        if widgets.split_view.is_collapsed() {
                            widgets.split_view.set_show_sidebar(false);
                        }
                    }
                    Page::Chats => {
                        if let Some(chat_id) = self.open_chat
                            && !widgets.split_view.is_collapsed()
                        {
                            self.sidebar.emit(SidebarMsg::Mark(chat_id));
                            if was_away {
                                self.chat_page.emit(ChatPageMsg::FocusComposer);
                            }
                        }
                    }
                    Page::Contacts | Page::Calls => {}
                }
            }
            AppMsg::SettingsBack => {
                self.shows_settings = false;
                if widgets.split_view.is_collapsed() {
                    widgets.split_view.set_show_sidebar(true);
                }
                self.sidebar.emit(SidebarMsg::ShowPage(Page::Chats));
            }
            AppMsg::ToggleSidebar => {
                let split_view = &widgets.split_view;
                // One pane already shows either the list or the chat; Contacts needs its list.
                if !split_view.is_collapsed() && self.page != Page::Contacts {
                    self.is_sidebar_hidden = !self.is_sidebar_hidden;
                    split_view.set_show_sidebar(!self.is_sidebar_hidden);
                }
            }
            AppMsg::Collapsed(is_collapsed) => {
                // The split view shows the list again when the window grows back.
                widgets.split_view.set_show_sidebar(if is_collapsed {
                    !self.shows_content()
                } else {
                    !self.is_sidebar_hidden
                });
                self.chat_page.emit(ChatPageMsg::SetCollapsed(is_collapsed));
                self.sidebar.emit(SidebarMsg::Collapsed(is_collapsed));
            }
            AppMsg::SelectChat(direction) => {
                self.sidebar
                    .emit(SidebarMsg::Key(RowKey::OpenNeighbour(direction)));
            }
            AppMsg::SelectFolder(position) => {
                self.reveal_sidebar(&widgets.split_view);
                self.sidebar.emit(SidebarMsg::SelectFolder(position));
            }
            AppMsg::Search => self.search(&widgets.split_view),
            AppMsg::SearchMessages if self.is_chat_seen(&widgets.split_view) => {
                self.chat_page.emit(ChatPageMsg::Search);
            }
            AppMsg::SearchMessages => self.search(&widgets.split_view),
            AppMsg::SearchTag(tag, chat_id) => {
                if let Some(dialog) = root.visible_dialog() {
                    dialog.close();
                }
                self.reveal_list(&widgets.split_view);
                self.sidebar.emit(SidebarMsg::SearchTag { tag, chat_id });
            }
            AppMsg::QuickSearch => {
                let input = sender.input_sender().clone();
                let open_chat = self.open_chat;
                quick_switcher::present(root, self.store.clone(), open_chat, move |chat| {
                    input.emit(match chat {
                        Ok(chat_id) => AppMsg::OpenChat(chat_id),
                        Err(error) => AppMsg::Toast(error),
                    });
                });
            }
            AppMsg::Scheduled(messages) => {
                messages
                    .iter()
                    .for_each(|message| self.remember_scheduled(message));
            }
            AppMsg::Record if viewer::turn_shown() => {}
            AppMsg::Record if self.is_chat_seen(&widgets.split_view) => {
                self.chat_page.emit(ChatPageMsg::Record);
            }
            AppMsg::Record => {}
            AppMsg::ShowSettings => self.sidebar.emit(SidebarMsg::ShowPage(Page::Settings)),
            AppMsg::ShowStickerSettings => {
                self.settings.emit(SettingsMsg::OpenStickers);
                self.sidebar.emit(SidebarMsg::ShowPage(Page::Settings));
            }
            AppMsg::ShowPage(page) => {
                self.reveal_list(&widgets.split_view);
                self.sidebar.emit(SidebarMsg::ShowPage(page));
            }
            AppMsg::BadgeChanged => self.sidebar.emit(SidebarMsg::UnreadChanged),
            AppMsg::LookChanged => self.tell_chats(|| ChatPageMsg::LookChanged),
            AppMsg::MessageStyleChanged => {
                self.tell_chats(|| ChatPageMsg::MessageStyleChanged);
            }
            AppMsg::Toast(text) => widgets.toasts.add_toast(text_toast(&text)),
            AppMsg::DeletePending(message_id) => {
                self.show_delete_toast(message_id, &widgets.toasts);
            }
            AppMsg::RemoveChat(removal) => {
                if self.open_chat == Some(removal.chat_id) {
                    sender.input(AppMsg::CloseChat);
                }
                self.close_window(removal.chat_id);
                self.hold_removal(removal, &widgets.toasts, &sender);
            }
            AppMsg::UndoRemoval(chat_id) => {
                self.removals
                    .retain(|(removal, _)| removal.chat_id != chat_id);
                self.show_removed(chat_id, false);
            }
            AppMsg::FinishRemoval(chat_id) => self.finish_removal(chat_id, &sender),
            AppMsg::Removed { chat_id, error } => {
                self.show_removed(chat_id, false);
                if let Some(error) = error {
                    sender.input(AppMsg::Toast(error));
                }
            }
            AppMsg::DraftSaved if self.awaited_window.is_some() => {
                if let Some(chat_id) = self.awaited_window.take() {
                    self.open_window(chat_id, &sender);
                }
            }
            AppMsg::DraftSaved => {
                self.is_draft_saved = true;
                self.on_draft_saved(root, &sender);
            }
            AppMsg::NewGroup(user_ids) => {
                self.new_group.emit(NewGroupMsg::Open(user_ids));
                self.new_group.widget().present(Some(root));
            }
            AppMsg::NewChannel => {
                let input = sender.input_sender().clone();
                new_channel::present(root, &self.store, move |event| {
                    input.emit(match event {
                        new_channel::Event::Created(chat_id) => AppMsg::ShowChat(chat_id),
                        new_channel::Event::Toast(text) => AppMsg::Toast(text),
                    });
                });
            }
            AppMsg::ShowShortcuts => shortcuts_dialog().present(Some(root)),
            AppMsg::ShowAbout => about_dialog().present(Some(root)),
            AppMsg::LogOut => {
                let client = tdlib::client_id();
                confirm(
                    root,
                    &gettext("Log Out?"),
                    &gettext(
                        "Telegnome forgets this account on this computer. Your chats stay in the Telegram cloud.",
                    ),
                    &gettext("_Log Out"),
                    move || fire(tdlib_rs::functions::log_out(client)),
                );
            }
            AppMsg::Quit => self.quit(&sender),
        }

        self.update_view(widgets, sender);
    }
}

impl App {
    /// Stores the open chat's draft, then closes the TDLib clients (`DraftSaved`) and quits
    /// once all are `Closed`. Exiting while the client runs makes TDLib's teardown race the
    /// receive thread (SIGSEGV on exit). The timeout quits anyway if TDLib hangs.
    fn quit(&mut self, sender: &ComponentSender<Self>) {
        if self.is_quitting {
            return;
        }

        self.is_quitting = true;
        self.leave_account(sender);
        glib::timeout_add_local_once(QUIT_TIMEOUT, || relm4::main_application().quit());
    }

    #[cfg(feature = "bench")]
    fn start_bench(&self, window: &adw::ApplicationWindow, sender: &ComponentSender<Self>) {
        let chat_ids = bench::fill_store(&mut self.store.borrow_mut());
        for &chat_id in &chat_ids {
            self.sidebar.emit(SidebarMsg::Changed(chat_id));
        }
        self.sidebar.emit(SidebarMsg::FoldersChanged);
        if std::env::var("GGRAM_BENCH").as_deref() == Ok("shots") {
            bench::shots::start(window, sender.input_sender(), &chat_ids);
        } else {
            bench::start(window, sender.input_sender(), &chat_ids);
        }
    }

    /// Whether a window with one pane shows the content. Contacts have nothing but a hint there.
    fn shows_content(&self) -> bool {
        self.shows_settings || self.shows_chat && self.page != Page::Contacts
    }

    /// A chat restored at the start shows beside the list only.
    fn is_chat_seen(&self, split_view: &adw::OverlaySplitView) -> bool {
        self.open_chat.is_some()
            && self.content_name() == "chat"
            && (self.shows_chat || !split_view.is_collapsed())
    }

    fn shows_list(&self, split_view: &adw::OverlaySplitView) -> bool {
        (split_view.is_collapsed() && split_view.shows_sidebar())
            || self.chat_page.model().shown().get() == Shown::Nothing
    }

    fn go_through_recent(
        &mut self,
        direction: SelectDirection,
        root: &adw::ApplicationWindow,
        sender: &ComponentSender<Self>,
    ) {
        if let Some(switcher) = self.recent_switcher.as_ref().filter(|it| it.is_open()) {
            switcher.step(direction);
        } else if self.is_ready && !lock::is_locked() && root.visible_dialog().is_none() {
            let input = sender.input_sender().clone();
            self.recent_switcher =
                RecentSwitcher::present(root, &self.store, &self.recent, move |chat_id| {
                    input.emit(AppMsg::OpenChat(chat_id));
                });
        }
    }

    fn search(&mut self, split_view: &adw::OverlaySplitView) {
        self.reveal_list(split_view);
        self.sidebar.emit(SidebarMsg::FocusSearch);
    }

    fn reveal_sidebar(&mut self, split_view: &adw::OverlaySplitView) {
        if self.is_sidebar_hidden && !split_view.is_collapsed() {
            self.is_sidebar_hidden = false;
            split_view.set_show_sidebar(true);
        }
    }

    /// The narrow layout shows the chat instead of the list.
    fn follow_waiting_link(&mut self, sender: &ComponentSender<Self>) {
        if let Some(uri) = self.waiting_link.take() {
            sender.input(AppMsg::TelegramLink(uri));
        }
    }

    fn show_chat(&mut self, chat_id: i64, split_view: &adw::OverlaySplitView) {
        viewer::dismiss();
        self.open_chat(chat_id);
        self.sidebar.emit(SidebarMsg::Show(chat_id));
        self.show_content(split_view);
    }

    fn open_topics(&mut self, chat_id: i64, split_view: &adw::OverlaySplitView) {
        self.reveal_list(split_view);
        self.sidebar.emit(SidebarMsg::OpenTopics(chat_id));
    }

    /// In the narrow layout the list comes over the chat.
    fn reveal_list(&mut self, split_view: &adw::OverlaySplitView) {
        self.reveal_sidebar(split_view);
        if split_view.is_collapsed() {
            split_view.set_show_sidebar(true);
        }
    }

    fn show_content(&mut self, split_view: &adw::OverlaySplitView) {
        self.shows_chat = true;
        self.shows_settings = false;
        self.page = Page::Chats;
        if split_view.is_collapsed() {
            split_view.set_show_sidebar(false);
        }
    }

    /// A chat switch deletes a pending message (`ChatPage::close`), so its Undo toast goes too.
    fn open_chat(&mut self, chat_id: i64) {
        self.note_open(chat_id);
        self.chat_page.emit(ChatPageMsg::Open(chat_id));
    }

    fn note_open(&mut self, chat_id: i64) {
        self.open_chat = Some(chat_id);
        self.recent.retain(|id| *id != chat_id);
        self.recent.insert(0, chat_id);
        self.dismiss_delete_toast();
        last_chat::save(chat_id);
        self.withdraw_notification(chat_id);
    }

    fn content_name(&self) -> &'static str {
        match self.page {
            Page::Settings => "settings",
            Page::Contacts => "contacts",
            Page::Chats | Page::Calls => "chat",
        }
    }

    fn show_delete_toast(&mut self, message_id: i64, toasts: &adw::ToastOverlay) {
        let toast = delete_toast(self.chat_page.sender(), message_id);
        toasts.add_toast(toast.clone());
        self.delete_toast = Some(toast);
    }

    fn hold_removal(
        &mut self,
        removal: Removal,
        toasts: &adw::ToastOverlay,
        sender: &ComponentSender<Self>,
    ) {
        let chat_id = removal.chat_id;
        let toast = adw::Toast::builder()
            .title(removal.done_text())
            .button_label(gettext("Undo"))
            .timeout(DELETE_UNDO_SECONDS)
            .build();
        let input = sender.input_sender().clone();
        toast.connect_button_clicked(move |toast| {
            input.emit(AppMsg::UndoRemoval(chat_id));
            toast.dismiss();
        });
        let input = sender.input_sender().clone();
        toast.connect_dismissed(move |_| input.emit(AppMsg::FinishRemoval(chat_id)));
        toasts.add_toast(toast.clone());
        self.removals.push((removal, toast));
        self.show_removed(chat_id, true);
    }

    /// Nothing happens after an Undo, which has taken the removal back.
    fn finish_removal(&mut self, chat_id: i64, sender: &ComponentSender<Self>) {
        let held = self
            .removals
            .iter()
            .position(|(removal, _)| removal.chat_id == chat_id);
        let Some(held) = held else {
            return;
        };
        let (removal, toast) = self.removals.remove(held);
        toast.dismiss();
        let (input, client) = (sender.input_sender().clone(), tdlib::client_id());
        relm4::spawn_local(async move {
            let error = removal.commit(client).await.err();
            input.emit(AppMsg::Removed {
                chat_id,
                error: error.map(|error| error.to_string()),
            });
        });
    }

    fn show_removed(&self, chat_id: i64, is_removed: bool) {
        let mut store = self.store.borrow_mut();
        if is_removed {
            store.removed_chats.insert(chat_id);
        } else {
            store.removed_chats.remove(&chat_id);
        }
        drop(store);
        self.sidebar.emit(SidebarMsg::Changed(chat_id));
    }

    fn dismiss_delete_toast(&mut self) {
        if let Some(toast) = self.delete_toast.take() {
            toast.dismiss();
        }
    }

    fn set_authorization_state(
        &mut self,
        auth_state: AuthorizationState,
        sender: &ComponentSender<Self>,
    ) {
        match auth_state {
            AuthorizationState::Ready => {
                self.is_ready = true;
                let chat_id = last_chat::load().filter(|_| self.pending_chat.is_none());
                self.sidebar.emit(SidebarMsg::Restore(chat_id));
                load_main_chat_list(sender);
                self.recent.clear();
                let input = sender.input_sender().clone();
                relm4::spawn_local(async move {
                    input.emit(AppMsg::RecentLoaded(
                        quick_switcher::opened_last(recent_switcher::LIMIT as i32).await,
                    ));
                });
                favorites::set([]);
                relm4::spawn_local(favorites::fetch());
                // The answer is only their ids: each comes as an update, which the router takes.
                relm4::spawn_local(async {
                    if let Err(error) = communities::load_joined().await {
                        eprintln!("Can't load the communities: {error}");
                    }
                });
            }
            AuthorizationState::WaitTdlibParameters => {
                self.auth.emit(AuthMsg::State(auth_state));
            }
            auth_state => {
                self.auth.emit(AuthMsg::State(auth_state));
                first_look::release();
            }
        }
    }
}

fn load_main_chat_list(sender: &ComponentSender<App>) {
    let sender = sender.clone();
    relm4::spawn(async move {
        let chat_list = Some(tdlib_rs::enums::ChatList::Main);
        let client = tdlib::client_id();
        run(tdlib_rs::functions::load_chats(
            chat_list,
            CHATS_AT_ONCE,
            client,
        ))
        .await;
        frame_log::milestone("chats", "");
        sender.input(AppMsg::ChatsLoaded);
        // The first row of the chat list names some of them. Fails when there are none.
        let archive = Some(tdlib_rs::enums::ChatList::Archive);
        let _ = tdlib_rs::functions::load_chats(archive, ARCHIVED_CHATS, client).await;
        // A swipe through the list shouldn't have to wait for its rest. Fails at the end.
        let rest = || Some(tdlib_rs::enums::ChatList::Main);
        while tdlib_rs::functions::load_chats(rest(), CHATS_AT_ONCE, client)
            .await
            .is_ok()
        {
            relm4::tokio::time::sleep(BETWEEN_CHATS).await;
        }
    });
}

fn add_breakpoint(
    window: &adw::ApplicationWindow,
    split_view: &adw::OverlaySplitView,
    panel: &adw::OverlaySplitView,
) -> adw::Breakpoint {
    let breakpoint = adw::Breakpoint::new(sidebar_resize::collapse_condition(
        preferences::SIDEBAR_WIDTH,
    ));
    breakpoint.add_setter(split_view, "collapsed", Some(&true.to_value()));
    breakpoint.add_setter(
        split_view,
        "min-sidebar-width",
        Some(&COLLAPSED_SIDEBAR_MIN_WIDTH.to_value()),
    );
    breakpoint.add_setter(
        split_view,
        "max-sidebar-width",
        Some(&COLLAPSED_SIDEBAR_MAX_WIDTH.to_value()),
    );
    // The collapsed sidebar is an overlay as wide as the window.
    breakpoint.add_setter(
        split_view,
        "sidebar-width-fraction",
        Some(&1.0_f64.to_value()),
    );
    dock::collapse_in(&breakpoint, panel);
    window.add_breakpoint(breakpoint.clone());
    breakpoint
}

/// CSS `prefers-color-scheme` follows the desktop, not a theme forced in Settings, so dark
/// styles hang off a `dark` class kept in sync with `adw::StyleManager`.
fn add_actions(window: &adw::ApplicationWindow, sender: &ComponentSender<App>) {
    let app = relm4::main_application();

    for action in ACTIONS {
        let simple = gtk::gio::SimpleAction::new(action.name, None);
        let input = sender.input_sender().clone();
        let msg = action.msg;
        simple.connect_activate(move |_, _| input.emit(msg()));
        window.add_action(&simple);
    }
    shortcuts::install(
        ACTIONS
            .iter()
            .map(|action| Shortcut {
                name: action.name,
                title: action.title,
                defaults: action.accels,
            })
            .collect(),
    );

    let input = sender.input_sender().clone();
    window.add_action(&links::telegram_action(move |uri| {
        input.emit(AppMsg::TelegramLink(uri));
    }));
    let input = sender.input_sender().clone();
    window.add_action(&links::tag_action(move |tag, chat_id| {
        search_tag(tag, chat_id, input.clone());
    }));
    let input = sender.input_sender().clone();
    window.add_action(&viewer::show_message_action(move |chat_id, message_id| {
        input.emit(AppMsg::OpenMessage {
            chat_id,
            message_id,
        });
    }));
    for name in ["open-window", "preview-chat"] {
        let action = gio::SimpleAction::new(name, Some(glib::VariantTy::INT64));
        let input = sender.input_sender().clone();
        action.connect_activate(move |_, chat_id| {
            if let Some(chat_id) = chat_id.and_then(|id| id.get()) {
                input.emit(match name {
                    "open-window" => AppMsg::OpenWindow(chat_id),
                    _ => AppMsg::PreviewChat(chat_id),
                });
            }
        });
        window.add_action(&action);
    }

    let account = gio::SimpleAction::new("account", Some(glib::VariantTy::UINT32));
    let input = sender.input_sender().clone();
    account.connect_activate(move |_, position| {
        if let Some(position) = position.and_then(|v| v.get::<u32>()) {
            input.emit(AppMsg::SwitchAccount(position));
        }
    });
    window.add_action(&account);
    for position in 0..settings::ACCOUNT_LIMIT {
        app.set_accels_for_action(
            &format!("win.account(uint32 {position})"),
            &[&format!("<Alt>{}", position + 1)],
        );
    }

    let folder = gio::SimpleAction::new("folder", Some(glib::VariantTy::INT32));
    let input = sender.input_sender().clone();
    folder.connect_activate(move |_, position| {
        if let Some(position) = position.and_then(|v| v.get::<i32>()) {
            input.emit(AppMsg::SelectFolder(position));
        }
    });
    window.add_action(&folder);
    for number in 1..=9 {
        app.set_accels_for_action(
            &format!("win.folder({})", number - 1),
            &[&format!("<Control>{number}")],
        );
    }
    let numbered = gio::SimpleAction::new("open-chat-at", Some(glib::VariantTy::UINT32));
    let input = sender.input_sender().clone();
    numbered.connect_activate(move |_, position| {
        if let Some(position) = position.and_then(|v| v.get::<u32>()) {
            input.emit(AppMsg::OpenChatAt(position));
        }
    });
    window.add_action(&numbered);
    for number in 1..=9 {
        app.set_accels_for_action(
            &format!("win.open-chat-at(uint32 {})", number - 1),
            &[&format!("<Control><Alt>{number}")],
        );
    }
    let input = sender.input_sender().clone();
    add_escape(window, move || input.emit(AppMsg::Escape));
}

/// Escape closes a dialog, or goes one step back in the window.
fn add_escape(window: &adw::ApplicationWindow, on_escape: impl Fn() + 'static) {
    let escape = gio::SimpleAction::new("escape", None);
    let weak = window.downgrade();
    escape.connect_activate(move |_, _| {
        // A dialog without a focus lets the key through; the chat behind it has to stay.
        match weak.upgrade().and_then(|window| window.visible_dialog()) {
            Some(dialog) => {
                dialog.close();
            }
            None => on_escape(),
        }
    });
    window.add_action(&escape);

    // Escape goes through a bubble-phase controller so focused entries and popovers handle it first.
    let escape = gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string("Escape"),
        Some(gtk::NamedAction::new("win.escape")),
    );
    let controller = gtk::ShortcutController::new();
    controller.add_shortcut(escape);
    window.add_controller(controller);
}

/// The chat is where the tag was clicked, 0 without one.
fn search_tag(tag: String, chat_id: i64, input: relm4::Sender<AppMsg>) {
    let chat_id = Some(chat_id).filter(|&id| id != 0);
    relm4::spawn_local(async move {
        let (tag, chat_id) = global_search::messages::place_of(&tag, chat_id).await;
        input.emit(AppMsg::SearchTag(tag, chat_id));
    });
}

fn text_toast(text: &str) -> adw::Toast {
    adw::Toast::builder().title(text).use_markup(false).build()
}

/// Its end deletes the message for good, unless its button took that back.
fn delete_toast(page: &relm4::Sender<ChatPageMsg>, message_id: i64) -> adw::Toast {
    let toast = adw::Toast::builder()
        .title(gettext("Message deleted"))
        .button_label(gettext("Undo"))
        .timeout(DELETE_UNDO_SECONDS)
        .build();
    let (undo, finish) = (page.clone(), page.clone());
    toast.connect_button_clicked(move |toast| {
        undo.emit(ChatPageMsg::UndoDelete(message_id));
        toast.dismiss();
    });
    toast.connect_dismissed(move |_| finish.emit(ChatPageMsg::FinishDelete(message_id)));
    toast
}

fn shortcuts_dialog() -> adw::ShortcutsDialog {
    let general = adw::ShortcutsSection::new(Some(&gettext("General")));
    let chats = adw::ShortcutsSection::new(Some(&gettext("Chats")));
    let composer_section = adw::ShortcutsSection::new(Some(&gettext("Composer")));

    for (name, title, keys) in shortcuts::all() {
        if keys.is_empty() {
            continue;
        }
        let section = if matches!(name, "quit" | "shortcuts" | "settings" | "lock") {
            &general
        } else {
            &chats
        };
        section.add(adw::ShortcutsItem::new(&title, &keys.join(" ")));
    }
    chats.add(adw::ShortcutsItem::new(
        &gettext("Switch Folder"),
        "<Control>1...9",
    ));
    general.add(adw::ShortcutsItem::new(
        &gettext("Switch Account"),
        "<Alt>1...4",
    ));
    chats.add(adw::ShortcutsItem::new(
        &gettext("Open Chat by Its Number"),
        "<Control><Alt>1...9",
    ));
    chats.add(adw::ShortcutsItem::new(
        &gettext("Go Through Chats While None Is Open"),
        "Up Down",
    ));
    chats.add(adw::ShortcutsItem::new(&gettext("Back"), "Left Escape"));
    chats.add(adw::ShortcutsItem::new(
        &gettext("Scroll Messages"),
        "Down Page_Up Page_Down",
    ));
    chats.add(adw::ShortcutsItem::new(&gettext("Open Info"), "Right"));
    let (send, new_line) = if preferences::load().sends_with_ctrl {
        ("<Control>Return", "Return")
    } else {
        ("Return", "<Shift>Return")
    };
    composer_section.add(adw::ShortcutsItem::new(&gettext("Send Message"), send));
    composer_section.add(adw::ShortcutsItem::new(&gettext("New Line"), new_line));
    composer_section.add(adw::ShortcutsItem::new(&gettext("Edit Last Message"), "Up"));
    composer_section.add(adw::ShortcutsItem::new(
        &gettext("Select Message to Reply"),
        "<Control>Up <Control>Down",
    ));
    for (title, accel) in composer::format::shortcuts() {
        composer_section.add(adw::ShortcutsItem::new(&title, accel));
    }

    let dialog = adw::ShortcutsDialog::new();
    dialog.add(general);
    dialog.add(chats);
    dialog.add(composer_section);
    dialog
}

fn about_dialog() -> adw::AboutDialog {
    adw::AboutDialog::builder()
        .application_name("Telegnome")
        .application_icon("ggram-chats-symbolic")
        .version(env!("CARGO_PKG_VERSION"))
        .comments(gettext(
            "A native GNOME Telegram client proof of concept, inspired by Unigram",
        ))
        .license_type(gtk::License::Gpl30)
        .copyright("© 2026 ggram contributors")
        .build()
}
