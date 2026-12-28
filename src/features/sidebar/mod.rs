mod archive;
mod chat_list;
mod community;
mod folders;
pub mod global_search;
mod main_menu;
pub mod quick_switcher;
pub mod recent_switcher;
mod row_actions;
mod saved_chats;
mod topics;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::glib;
use relm4::{
    Component, ComponentController, ComponentParts, ComponentSender, Controller, SimpleComponent,
    adw, gtk,
};
use std::path::PathBuf;
use tdlib_rs::enums::{ChatList as TdChatList, Update};
use tdlib_rs::types::ForumTopic;

use crate::components::chat_tile::IdentityBadge;
use crate::components::classes::Classes;
use crate::components::swipe;
use crate::components::widgets::{icon_button, sidebar_button};
use crate::features::contacts::{Contacts, ContactsMsg, ContactsOutput};
use crate::features::picker::status_chooser;
use crate::features::player;
use crate::libs::launcher;
use crate::modules::preferences::{self, UnreadBadge};
use crate::modules::store::{SharedStore, UnreadTotals};
use chat_list::{ChatList, ChatListMsg, ChatListOutput};
use community::{CommunityList, CommunityListMsg, CommunityListOutput};
use folders::strip::TabStrip;
use folders::{Folders, FoldersMsg, FoldersOutput};
use global_search::{GlobalSearch, GlobalSearchMsg, GlobalSearchOutput};
use main_menu::MainMenu;
use saved_chats::{SavedChats, SavedChatsMsg, SavedChatsOutput};
use topics::{TopicList, TopicListMsg, TopicListOutput};

pub use main_menu::Page;

#[derive(Clone, Copy, Debug)]
pub enum SelectDirection {
    Next,
    Previous,
}

/// What a key does to the rows of the shown list.
#[derive(Clone, Copy, Debug)]
pub enum RowKey {
    Highlight(SelectDirection),
    OpenHighlighted,
    Unhighlight,
    OpenNeighbour(SelectDirection),
    /// Counts from 0.
    OpenAt(u32),
}

/// Milliseconds a switch of folders takes, for the tabs and the chat list alike.
const SWITCH_MS: u32 = 250;

pub struct Sidebar {
    store: SharedStore,
    chat_list: Controller<ChatList>,
    topics: Controller<TopicList>,
    saved_chats: Controller<SavedChats>,
    /// The group whose topics show instead of the chats, or Saved Messages.
    forum_id: Option<i64>,
    community: Controller<CommunityList>,
    /// The community whose chats show instead of all chats.
    community_id: Option<i64>,
    folders: Controller<Folders>,
    search: Controller<GlobalSearch>,
    contacts: Controller<Contacts>,
    main_menu: MainMenu,
    /// The user's own status emoji; only Premium users have one.
    status: IdentityBadge,
    has_status: bool,
    search_entry: gtk::SearchEntry,
    cancel_button: gtk::Button,
    /// The search was opened; nothing may be typed yet.
    is_searching: bool,
    page: Page,
    is_collapsed: bool,
    has_sound: bool,
    query: String,
    connection: Option<String>,
    is_archive_shown: bool,
    /// The main list or the folder picked in the tabs; the archive shows instead while open.
    list: TdChatList,
}

#[derive(Debug)]
pub enum SidebarMsg {
    /// Their names, as they are listed in Settings.
    Accounts(Vec<String>),
    Changed(i64),
    FoldersChanged,
    /// The number of what is unread, or what it counts.
    UnreadChanged,
    FolderLists(Vec<TdChatList>),
    SelectList(TdChatList),
    ScrollToTop,
    /// Counts the folder tabs from 0.
    SelectFolder(i32),
    Restore(Option<i64>),
    Loaded,
    /// The chat page shows this chat now.
    Show(i64),
    /// It did so all along.
    Mark(i64),
    Unselect,
    OpenTopics(i64),
    OpenCommunity(i64),
    FromCommunity(CommunityListOutput),
    TopicUpdate(Box<Update>),
    FromTopics(TopicListOutput),
    FromSaved(SavedChatsOutput),
    Key(RowKey),
    /// Text typed while no chat is open.
    TypeSearch(char),
    /// One step out of what the list shows.
    Escape,
    AccountMenu,
    ShowArchive(bool),
    FromArchive(archive::Pick),
    ShowPage(Page),
    Collapsed(bool),
    /// The player got something to play, or stopped.
    Sound(bool),
    NewGroup,
    NewChannel,
    Clear,
    Connection(Option<String>),
    FocusSearch,
    /// A click on a hashtag, and the chat it was in.
    SearchTag {
        tag: String,
        chat_id: Option<i64>,
    },
    /// The search field was clicked or got the shortcut: suggestions show under it.
    BeginSearch,
    EndSearch,
    Search(String),
    OpenFound(i64),
    OpenMessage {
        chat_id: i64,
        message_id: i64,
    },
    Toast(String),
}

#[derive(Debug)]
pub enum SidebarOutput {
    Open(i64),
    OpenMessage {
        chat_id: i64,
        message_id: i64,
    },
    Restore(i64),
    OpenTopic(Box<ForumTopic>),
    /// The messages saved from one chat.
    OpenSaved(i64),
    /// A group with topics, as one chat.
    OpenWhole(i64),
    /// The chats show again instead of the topics.
    TopicsClosed,
    OpenCommunity(i64),
    OpenInfo(i64),
    /// Files dropped on a chat.
    Drop {
        chat_id: i64,
        paths: Vec<PathBuf>,
    },
    NewGroup,
    NewChannel,
    /// Another page shows.
    Page(Page),
    Toast(String),
}

#[relm4::component(pub)]
impl SimpleComponent for Sidebar {
    type Init = SharedStore;
    type Input = SidebarMsg;
    type Output = SidebarOutput;

    view! {
        #[name = "overlay"]
        gtk::Overlay {
            #[watch]
            put_css_classes: if model.is_collapsed { &["chat-sidebar", "collapsed-sidebar"] } else { &["chat-sidebar"] },

            #[wrap(Some)]
            set_child = &gtk::Box {
                set_vexpand: true,

                // No transition: opacity animations on large widgets drop frames.
                // Not homogeneous: only the shown page is measured on a resize.
                gtk::Stack {
                    set_hexpand: true,
                    set_hhomogeneous: false,
                    set_vhomogeneous: false,
                    set_transition_type: gtk::StackTransitionType::None,

                    add_named[Some("chats")] = &adw::ToolbarView {
                        add_css_class: "sidebar-page",
                        add_top_bar = &adw::HeaderBar {
                            add_css_class: "sidebar-header",
                            #[wrap(Some)]
                            set_title_widget = &gtk::Box {
                                set_spacing: 2,

                                adw::WindowTitle::new(&gettext("Chats"), "") {
                                    #[watch]
                                    set_title: &if model.is_archive_shown { gettext("Archived Chats") } else { gettext("Chats") },
                                },

                                gtk::MenuButton {
                                    add_css_class: "flat",
                                    add_css_class: "own-status",
                                    set_valign: gtk::Align::Center,
                                    set_child: Some(&model.status.root),
                                    set_popover: Some(&status_popover),
                                    #[watch]
                                    set_visible: model.has_status && !model.is_archive_shown,
                                    set_tooltip_text: Some(&gettext("Change Emoji Status")),
                                    update_property: &[gtk::accessible::Property::Label(&gettext("Change Emoji Status"))],
                                },
                            },

                            pack_start = &icon_button("ggram-back-symbolic", &gettext("Back")) -> gtk::Button {
                                #[watch]
                                set_visible: model.is_archive_shown,
                                connect_clicked => SidebarMsg::ShowArchive(false),
                            },
                            pack_end = &model.main_menu.button(),
                            pack_end = &sidebar_button(true),
                        },

                        add_top_bar = &adw::Banner {
                            #[watch]
                            set_title: model.connection.as_deref().unwrap_or_default(),
                            #[watch]
                            set_revealed: model.connection.is_some(),
                            // Hidden, not just collapsed: a visible top-bar child adds 6 px of
                            // spacing between the header and the search field.
                            #[watch]
                            set_visible: model.connection.is_some(),
                        },

                        // Always visible, below the header; the entry itself is built in `init`.
                        #[name = "search_box"]
                        add_top_bar = &gtk::Box {
                            set_margin_start: 12,
                            set_margin_end: 12,
                            set_margin_bottom: 8,
                            set_spacing: 6,
                        },

                        // One pane has no chat page beside the list to show the player.
                        add_top_bar = &gtk::Box {
                            set_orientation: gtk::Orientation::Vertical,
                            add_css_class: "sidebar-player",
                            #[watch]
                            set_visible: model.is_collapsed && model.has_sound,
                            append: &player_bar,
                        },

                        // No transition: opacity animations on large widgets drop frames.
                        #[wrap(Some)]
                        #[name = "lists"]
                        set_content = &gtk::Stack {
                            set_hhomogeneous: false,
                            set_transition_type: gtk::StackTransitionType::None,

                            #[name = "chats_page"]
                            add_named[Some("chats")] = &gtk::Box {
                                set_orientation: gtk::Orientation::Vertical,
                            },

                            #[name = "results_page"]
                            add_named[Some("results")] = &gtk::Box {},

                            add_named: (model.topics.widget(), Some("topics")),

                            add_named: (model.saved_chats.widget(), Some("saved")),

                            add_named: (model.community.widget(), Some("community")),

                            #[watch]
                            set_visible_child_name: model.chats_page_name(),
                        },
                    },

                    add_named: (model.contacts.widget(), Some("contacts")),

                    // Calls aren't supported (no tgcalls): the page is a placeholder.
                    add_named[Some("calls")] = &adw::ToolbarView {
                        add_css_class: "sidebar-page",
                        add_top_bar = &adw::HeaderBar {
                            add_css_class: "sidebar-header",
                            #[wrap(Some)]
                            set_title_widget = &adw::WindowTitle::new(&gettext("Calls"), ""),
                            pack_start = &icon_button("ggram-back-symbolic", &gettext("Back")) -> gtk::Button {
                                connect_clicked => SidebarMsg::ShowPage(Page::Chats),
                            },
                            pack_end = &model.main_menu.button(),
                        },
                        #[wrap(Some)]
                        set_content = &adw::StatusPage {
                            add_css_class: "status-icon-circle",
                            set_icon_name: Some("ggram-calls-symbolic"),
                            set_title: &gettext("No Calls"),
                            set_description: Some(&gettext("Calls aren't supported yet")),
                        },
                    },

                    #[watch]
                    set_visible_child_name: model.page.stack_name(),
                },
            },
        }
    }

    fn init(
        store: SharedStore,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let strip = TabStrip::new();
        let chat_list = ChatList::builder()
            .launch((store.clone(), strip.clone()))
            .forward(sender.output_sender(), |output| match output {
                ChatListOutput::Open(chat_id) => SidebarOutput::Open(chat_id),
                ChatListOutput::OpenCommunity(id) => SidebarOutput::OpenCommunity(id),
                ChatListOutput::Restore(chat_id) => SidebarOutput::Restore(chat_id),
                ChatListOutput::Drop { chat_id, paths } => SidebarOutput::Drop { chat_id, paths },
                ChatListOutput::Toast(text) => SidebarOutput::Toast(text),
            });
        let topics = TopicList::builder()
            .launch(store.clone())
            .forward(sender.input_sender(), SidebarMsg::FromTopics);
        let saved_chats = SavedChats::builder()
            .launch(store.clone())
            .forward(sender.input_sender(), SidebarMsg::FromSaved);
        let community = CommunityList::builder()
            .launch(store.clone())
            .forward(sender.input_sender(), SidebarMsg::FromCommunity);
        let folders = Folders::builder().launch((store.clone(), strip)).forward(
            sender.input_sender(),
            |output| match output {
                FoldersOutput::Changed(lists) => SidebarMsg::FolderLists(lists),
                FoldersOutput::Select(list) => SidebarMsg::SelectList(list),
                FoldersOutput::ScrollToTop => SidebarMsg::ScrollToTop,
                FoldersOutput::NoTab(position) => SidebarMsg::Key(RowKey::OpenAt(position)),
                FoldersOutput::Toast(text) => SidebarMsg::Toast(text),
            },
        );
        let main_menu = MainMenu::new();
        let contacts = Contacts::builder()
            .launch((store.clone(), main_menu.button()))
            .forward(sender.input_sender(), |output| match output {
                ContactsOutput::Open(chat_id) => SidebarMsg::OpenFound(chat_id),
                ContactsOutput::Back => SidebarMsg::ShowPage(Page::Chats),
                ContactsOutput::NewGroup => SidebarMsg::NewGroup,
                ContactsOutput::NewChannel => SidebarMsg::NewChannel,
                ContactsOutput::Toast(text) => SidebarMsg::Toast(text),
            });
        let search = GlobalSearch::builder().launch(store.clone()).forward(
            sender.input_sender(),
            |output| match output {
                GlobalSearchOutput::Open(chat_id) => SidebarMsg::OpenFound(chat_id),
                GlobalSearchOutput::OpenMessage {
                    chat_id,
                    message_id,
                } => SidebarMsg::OpenMessage {
                    chat_id,
                    message_id,
                },
                GlobalSearchOutput::Toast(text) => SidebarMsg::Toast(text),
            },
        );

        let search_entry = gtk::SearchEntry::builder()
            .placeholder_text(gettext("Search chats"))
            .hexpand(true)
            .css_classes(["chat-search"])
            .build();
        let cancel_button = gtk::Button::builder()
            .label(gettext("Cancel"))
            .css_classes(["flat", "heading"])
            .visible(false)
            .build();
        let input = sender.input_sender().clone();
        cancel_button.connect_clicked(move |_| input.emit(SidebarMsg::EndSearch));
        let input = sender.input_sender().clone();
        search_entry.connect_stop_search(move |_| input.emit(SidebarMsg::EndSearch));
        // Not on focus: the window gives it to the field at the start.
        let click = gtk::GestureClick::builder()
            .propagation_phase(gtk::PropagationPhase::Capture)
            .build();
        let input = sender.input_sender().clone();
        click.connect_pressed(move |_, _, _, _| input.emit(SidebarMsg::BeginSearch));
        search_entry.add_controller(click);
        let changes = sender.input_sender().clone();
        search_entry.connect_search_changed(move |entry| {
            changes.emit(SidebarMsg::Search(entry.text().into()));
        });
        let activate = search.sender().clone();
        search_entry.connect_activate(move |_| activate.emit(GlobalSearchMsg::Activate));
        let keys = gtk::EventControllerKey::new();
        let input = sender.input_sender().clone();
        keys.connect_key_pressed(move |_, key, _, state| {
            use gtk::gdk::Key;
            let direction = match key {
                Key::Down | Key::KP_Down => SelectDirection::Next,
                Key::Up | Key::KP_Up => SelectDirection::Previous,
                _ => return glib::Propagation::Proceed,
            };
            if !(state & gtk::accelerator_get_default_mod_mask()).is_empty() {
                return glib::Propagation::Proceed;
            }
            input.emit(SidebarMsg::Key(RowKey::Highlight(direction)));
            glib::Propagation::Stop
        });
        search_entry.add_controller(keys);

        let toasts = sender.input_sender().clone();
        let status_popover = status_chooser::popover(move |error| {
            toasts.emit(SidebarMsg::Toast(error));
        });

        let status = IdentityBadge::new();
        status.root.set_halign(gtk::Align::Center);
        let model = Sidebar {
            store,
            chat_list,
            topics,
            forum_id: None,
            saved_chats,
            community,
            community_id: None,
            folders,
            search,
            contacts,
            main_menu,
            status,
            has_status: false,
            search_entry,
            cancel_button,
            is_searching: false,
            page: Page::Chats,
            is_collapsed: false,
            has_sound: false,
            query: String::new(),
            connection: None,
            is_archive_shown: false,
            list: TdChatList::Main,
        };
        let player_bar = player::bar::bar();
        let input = sender.input_sender().clone();
        player_bar.connect_visible_notify(move |bar| {
            input.emit(SidebarMsg::Sound(bar.get_visible()));
        });
        let widgets = view_output!();
        let (lists, input) = (widgets.lists.clone(), sender.input_sender().clone());
        let can_go = move || {
            let name = lists.visible_child_name();
            matches!(name.as_deref(), Some("topics" | "saved" | "community"))
        };
        let lists = widgets.lists.clone();
        swipe::install_back(&widgets.lists, &widgets.overlay, can_go, move || {
            input.emit(match lists.visible_child_name().as_deref() {
                Some("topics") => SidebarMsg::FromTopics(TopicListOutput::Back),
                Some("saved") => SidebarMsg::FromSaved(SavedChatsOutput::Back),
                _ => SidebarMsg::FromCommunity(CommunityListOutput::Back),
            });
        });
        let input = sender.input_sender().clone();
        let actions = archive::actions(move |pick| input.emit(SidebarMsg::FromArchive(pick)));
        root.insert_action_group(archive::ACTION_GROUP, Some(&actions));
        widgets.search_box.append(&model.search_entry);
        widgets.search_box.append(&model.cancel_button);
        widgets.chats_page.append(model.folders.widget());
        widgets.chats_page.append(model.chat_list.widget());
        widgets.results_page.append(model.search.widget());
        model.refresh_unread();

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: SidebarMsg, sender: ComponentSender<Self>) {
        match msg {
            SidebarMsg::Changed(chat_id) => {
                self.refresh_status();
                self.chat_list.emit(ChatListMsg::Changed(chat_id));
                self.refresh_unread();
                if self.forum_id == Some(chat_id) {
                    if self.can_show_topics(chat_id) {
                        self.topics.emit(TopicListMsg::ChatChanged);
                        self.saved_chats.emit(SavedChatsMsg::Changed);
                    } else {
                        self.close_topics(&sender);
                    }
                }
                if self.community_id.is_some() {
                    self.community.emit(CommunityListMsg::Changed(chat_id));
                }
            }
            SidebarMsg::UnreadChanged => self.refresh_unread(),
            SidebarMsg::FoldersChanged => {
                self.folders.emit(FoldersMsg::Refresh);
                self.chat_list.emit(ChatListMsg::Changed(archive::ROW_ID));
                self.chat_list.emit(ChatListMsg::FoldersChanged);
            }
            SidebarMsg::FolderLists(lists) => self.chat_list.emit(ChatListMsg::Folders(lists)),
            SidebarMsg::SelectList(list) => {
                if self.list != list {
                    self.list = list;
                    self.show_list();
                }
            }
            SidebarMsg::ScrollToTop => self.chat_list.emit(ChatListMsg::ScrollToTop),
            SidebarMsg::SelectFolder(position) => {
                self.show_page(Page::Chats, &sender);
                if self.forum_id.is_some() && !self.shows_results() {
                    return self.press(RowKey::OpenAt(position as u32));
                }
                // Search results would hide the folder.
                self.end_search();
                self.close_community();
                self.folders.emit(FoldersMsg::Select(position));
            }
            SidebarMsg::Restore(chat_id) => self.chat_list.emit(ChatListMsg::Restore(chat_id)),
            SidebarMsg::Loaded => {
                self.refresh_status();
                self.chat_list.emit(ChatListMsg::Loaded);
                self.refresh_unread();
            }
            SidebarMsg::Show(chat_id) => {
                self.show_page(Page::Chats, &sender);
                self.chat_list.emit(ChatListMsg::Mark(chat_id));
                if self.forum_id.is_some_and(|forum_id| forum_id != chat_id) {
                    self.close_topics(&sender);
                }
                self.topics.emit(TopicListMsg::Unselect);
                self.saved_chats.emit(SavedChatsMsg::Unselect);
                self.leave_community_without(chat_id);
                self.community.emit(CommunityListMsg::Mark(Some(chat_id)));
            }
            SidebarMsg::Mark(chat_id) => {
                self.chat_list.emit(ChatListMsg::Mark(chat_id));
                self.community.emit(CommunityListMsg::Mark(Some(chat_id)));
            }
            SidebarMsg::Unselect => {
                self.chat_list.emit(ChatListMsg::Unselect);
                self.topics.emit(TopicListMsg::Unselect);
                self.saved_chats.emit(SavedChatsMsg::Unselect);
                self.community.emit(CommunityListMsg::Mark(None));
            }
            SidebarMsg::Key(key) => self.press(key),
            SidebarMsg::TypeSearch(typed) => {
                self.search_entry.grab_focus();
                self.search_entry
                    .set_text(&format!("{}{typed}", self.search_entry.text()));
                self.search_entry.set_position(-1);
            }
            SidebarMsg::Escape => self.escape(&sender),
            SidebarMsg::AccountMenu => self.main_menu.show_accounts(),
            SidebarMsg::OpenTopics(chat_id) => {
                self.forum_id = Some(chat_id);
                self.leave_community_without(chat_id);
                self.end_search();
                if self.shows_saved() {
                    self.topics.emit(TopicListMsg::Close);
                    self.saved_chats.emit(SavedChatsMsg::Open(chat_id));
                } else {
                    self.saved_chats.emit(SavedChatsMsg::Close);
                    self.topics.emit(TopicListMsg::Open(chat_id));
                }
                self.show_page(Page::Chats, &sender);
            }
            SidebarMsg::OpenCommunity(id) => {
                self.close_topics(&sender);
                self.community_id = Some(id);
                self.end_search();
                self.community.emit(CommunityListMsg::Open(id));
                self.show_page(Page::Chats, &sender);
            }
            SidebarMsg::FromCommunity(output) => {
                let _ = sender.output(match output {
                    CommunityListOutput::Open(chat_id) => SidebarOutput::Open(chat_id),
                    CommunityListOutput::Toast(text) => SidebarOutput::Toast(text),
                    CommunityListOutput::Back => return self.close_community(),
                });
            }
            SidebarMsg::TopicUpdate(update) => {
                if self.forum_id.is_some() {
                    self.topics.emit(TopicListMsg::Td(update));
                }
            }
            SidebarMsg::FromTopics(output) => {
                let _ = sender.output(match output {
                    TopicListOutput::Open(topic) => SidebarOutput::OpenTopic(topic),
                    TopicListOutput::OpenAll(chat_id) => SidebarOutput::OpenWhole(chat_id),
                    TopicListOutput::Info(chat_id) => SidebarOutput::OpenInfo(chat_id),
                    TopicListOutput::Toast(text) => SidebarOutput::Toast(text),
                    TopicListOutput::Back => return self.close_topics(&sender),
                });
            }
            SidebarMsg::FromSaved(output) => {
                let _ = sender.output(match output {
                    SavedChatsOutput::Open(id) => SidebarOutput::OpenSaved(id),
                    SavedChatsOutput::OpenAll(chat_id) => SidebarOutput::OpenWhole(chat_id),
                    SavedChatsOutput::Toast(text) => SidebarOutput::Toast(text),
                    SavedChatsOutput::Back => return self.close_topics(&sender),
                });
            }
            SidebarMsg::ShowArchive(is_shown) => {
                self.show_page(Page::Chats, &sender);
                self.show_archive(is_shown, &sender);
            }
            SidebarMsg::FromArchive(archive::Pick::Open) => {
                sender.input(SidebarMsg::ShowArchive(true));
            }
            SidebarMsg::FromArchive(archive::Pick::KeepInList(is_kept)) => {
                preferences::update(|it| it.hides_archive = !is_kept);
                self.chat_list.emit(ChatListMsg::Changed(archive::ROW_ID));
                if !is_kept {
                    let hint = gettext("The archive is in the main menu now");
                    let _ = sender.output(SidebarOutput::Toast(hint));
                }
            }
            SidebarMsg::ShowPage(page) => self.show_page(page, &sender),
            SidebarMsg::Collapsed(is_collapsed) => self.is_collapsed = is_collapsed,
            SidebarMsg::Sound(has_sound) => self.has_sound = has_sound,
            SidebarMsg::NewGroup => {
                let _ = sender.output(SidebarOutput::NewGroup);
            }
            SidebarMsg::NewChannel => {
                let _ = sender.output(SidebarOutput::NewChannel);
            }
            SidebarMsg::Clear => {
                self.query.clear();
                self.end_search();
                self.forum_id = None;
                self.topics.emit(TopicListMsg::Close);
                self.saved_chats.emit(SavedChatsMsg::Close);
                self.close_community();
                self.is_archive_shown = false;
                self.list = TdChatList::Main;
                self.folders.emit(FoldersMsg::ArchiveShown(false));
                self.folders.emit(FoldersMsg::Clear);
                self.chat_list.emit(ChatListMsg::Clear);
                self.search.emit(GlobalSearchMsg::Clear);
                self.search
                    .emit(GlobalSearchMsg::ShowList(TdChatList::Main));
                self.contacts.emit(ContactsMsg::Clear);
                self.show_page(Page::Chats, &sender);
            }
            SidebarMsg::Accounts(names) => self.main_menu.set_accounts(names),
            SidebarMsg::Connection(text) => self.connection = text,
            SidebarMsg::FocusSearch => {
                self.show_page(Page::Chats, &sender);
                self.search_entry.grab_focus();
                sender.input(SidebarMsg::BeginSearch);
            }
            SidebarMsg::SearchTag { tag, chat_id } => {
                self.show_page(Page::Chats, &sender);
                self.is_searching = true;
                self.query = tag.clone();
                // `set_text` empties the field in between, which would end the search of the tag.
                let mut end = 0;
                self.search_entry.insert_text(&tag, &mut end);
                self.search_entry.delete_text(end, -1);
                self.search_entry.grab_focus();
                self.search_entry.set_position(-1);
                self.search.emit(GlobalSearchMsg::Tag { tag, chat_id });
            }
            SidebarMsg::BeginSearch => {
                self.is_searching = true;
                self.search.emit(GlobalSearchMsg::Suggest);
            }
            SidebarMsg::EndSearch => self.end_search(),
            SidebarMsg::Search(text) => {
                self.query = text.trim().to_owned();
                self.is_searching |= !self.query.is_empty();
                self.search.emit(GlobalSearchMsg::Query(text));
            }
            SidebarMsg::OpenFound(chat_id) => {
                self.show_page(Page::Chats, &sender);
                self.is_searching &= !self.query.is_empty();
                self.chat_list.emit(ChatListMsg::OpenChat(chat_id));
            }
            SidebarMsg::OpenMessage {
                chat_id,
                message_id,
            } => {
                let _ = sender.output(SidebarOutput::OpenMessage {
                    chat_id,
                    message_id,
                });
            }
            SidebarMsg::Toast(text) => {
                let _ = sender.output(SidebarOutput::Toast(text));
            }
        }
        self.cancel_button.set_visible(self.is_searching);
    }
}

impl Sidebar {
    pub fn search_entry(&self) -> gtk::SearchEntry {
        self.search_entry.clone()
    }

    fn press(&self, key: RowKey) {
        if self.shows_results() {
            self.search.emit(GlobalSearchMsg::Key(key));
        } else if self.shows_saved() {
            self.saved_chats.emit(SavedChatsMsg::Key(key));
        } else if self.forum_id.is_some() {
            self.topics.emit(TopicListMsg::Key(key));
        } else if self.community_id.is_some() {
            self.community.emit(CommunityListMsg::Key(key));
        } else {
            self.chat_list.emit(ChatListMsg::Key(key));
        }
    }

    fn escape(&mut self, sender: &ComponentSender<Self>) {
        if self.is_searching {
            self.end_search();
        } else if self.forum_id.is_some() {
            self.close_topics(sender);
        } else if self.community_id.is_some() {
            self.close_community();
        } else if self.is_archive_shown {
            self.show_archive(false, sender);
        } else if self.list != TdChatList::Main {
            self.folders.emit(FoldersMsg::SelectMain);
        } else {
            self.press(RowKey::Unhighlight);
        }
    }

    fn show_archive(&mut self, is_shown: bool, sender: &ComponentSender<Self>) {
        self.close_topics(sender);
        self.close_community();
        self.end_search();
        self.is_archive_shown = is_shown;
        self.folders.emit(FoldersMsg::ArchiveShown(is_shown));
        self.show_list();
    }

    fn shows_results(&self) -> bool {
        !self.query.is_empty() || self.is_searching
    }

    fn chats_page_name(&self) -> &'static str {
        if self.shows_results() {
            "results"
        } else if self.shows_saved() {
            "saved"
        } else if self.forum_id.is_some() {
            "topics"
        } else if self.community_id.is_some() {
            "community"
        } else {
            "chats"
        }
    }

    /// The list of topics is that of Saved Messages.
    fn shows_saved(&self) -> bool {
        let store = self.store.borrow();
        self.forum_id
            .and_then(|id| store.chats.get(&id))
            .is_some_and(|chat| store.is_saved_messages(chat))
    }

    fn can_show_topics(&self, chat_id: i64) -> bool {
        let store = self.store.borrow();
        store.shows_topics(chat_id) && !store.removed_chats.contains(&chat_id)
    }

    fn close_topics(&mut self, sender: &ComponentSender<Self>) {
        if self.forum_id.take().is_some() {
            self.topics.emit(TopicListMsg::Close);
            self.saved_chats.emit(SavedChatsMsg::Close);
            let _ = sender.output(SidebarOutput::TopicsClosed);
        }
    }

    fn close_community(&mut self) {
        if self.community_id.take().is_some() {
            self.community.emit(CommunityListMsg::Close);
        }
    }

    /// The open community stays only for its own chats.
    fn leave_community_without(&mut self, chat_id: i64) {
        let has_chat = self.community_id.is_none_or(|id| {
            let store = self.store.borrow();
            store
                .communities
                .touched_chats(id)
                .any(|known| known == chat_id)
        });
        if !has_chat {
            self.close_community();
        }
    }

    fn end_search(&mut self) {
        self.is_searching = false;
        self.search_entry.set_text("");
    }

    fn refresh_status(&mut self) {
        let identity = self.store.borrow().my_identity();
        self.has_status = identity.is_some();
        self.status.set(identity);
    }

    fn refresh_unread(&self) {
        let totals = self.store.borrow().unread_totals;
        let unread = badge_count(totals, preferences::load().unread_badge);
        launcher::set_count(unread);
    }

    /// The list the rows and the global search show: the archive while it's open, else the
    /// main list or the picked folder.
    fn shown_list(&self) -> TdChatList {
        if self.is_archive_shown {
            TdChatList::Archive
        } else {
            self.list.clone()
        }
    }

    fn show_list(&self) {
        let list = self.shown_list();
        self.chat_list.emit(ChatListMsg::ShowList(list.clone()));
        self.search.emit(GlobalSearchMsg::ShowList(list));
    }

    fn show_page(&mut self, page: Page, sender: &ComponentSender<Self>) {
        if self.page == page {
            return;
        }

        self.page = page;
        if page == Page::Contacts {
            self.contacts.emit(ContactsMsg::Load);
        }
        // A click on any row, the open one included, then opens it again.
        if matches!(page, Page::Contacts | Page::Settings) {
            self.chat_list.emit(ChatListMsg::Unselect);
        }
        let _ = sender.output(SidebarOutput::Page(page));
    }
}

fn badge_count(unread: UnreadTotals, badge: UnreadBadge) -> i32 {
    match (badge.is_on, badge.counts_messages, badge.counts_muted) {
        (false, _, _) => 0,
        (true, false, false) => unread.unmuted_chats,
        (true, false, true) => unread.chats,
        (true, true, false) => unread.unmuted_messages,
        (true, true, true) => unread.messages,
    }
}
