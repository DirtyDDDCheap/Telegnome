mod drop;
mod keys;
mod lists;
pub(super) mod reorder;
pub(super) mod row;
mod swipe_buttons;

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use relm4::adw::prelude::*;
use relm4::gtk::glib;
use relm4::{ComponentParts, ComponentSender, SimpleComponent, adw, gtk};
use tdlib_rs::enums::ChatList as TdChatList;
use tdlib_rs::functions;

use super::folders::strip::TabStrip;
use super::row_actions::{ShownList, row_actions};
use super::{RowKey, SWITCH_MS, archive};
use crate::features::communities as communities_ui;
use crate::libs::frame_log;
use crate::libs::tdlib;
use crate::libs::tdlib::{TdError, call};
use crate::modules::communities;
use crate::modules::folder_tags::{self, FolderTag};
use crate::modules::preload;
use crate::modules::store;
use crate::modules::store::SharedStore;
pub(super) use keys::Highlight;
use lists::ListPage;
use row::ChatRow;
use swipe_buttons::SwipeButtons;

const CHATS_PAGE_SIZE: i32 = 50;
/// Of a frame, for rows that are not in view yet.
const FLUSH_LASTS: Duration = Duration::from_millis(4);
/// The priority right after a frame is drawn (120): idle there is none while the list moves.
const AFTER_FRAME: i32 = 130;

pub struct ChatList {
    store: SharedStore,
    stack: gtk::Stack,
    /// The tabs, whose segment moves with the lists.
    strip: TabStrip,
    /// The main list, the folders and, once opened, the archive.
    pages: Vec<ListPage>,
    /// The lists with a tab, in the order of the tabs.
    folders: Vec<TdChatList>,
    /// Those that the rows have now.
    tags: Vec<FolderTag>,
    open_chat_id: Option<i64>,
    /// Chat to open once the list has loaded: the last one, or the first if `None`.
    restore: Option<Option<i64>>,
    /// Chats changed since the last flush. TDLib sends bursts (hundreds of updates at
    /// startup or when a chat opens); each row is rebuilt and re-sorted once per burst.
    dirty: HashSet<i64>,
    is_flush_scheduled: bool,
    /// The first chats are there. All others may take their time.
    is_loaded: bool,
    is_growing: bool,
    /// Shared with the row actions, which live outside the model.
    shown: ShownList,
    swipe_buttons: SwipeButtons,
}

#[derive(Debug)]
pub enum ChatListMsg {
    Changed(i64),
    Flush,
    /// The lists get a few more rows.
    Grow,
    /// Open this chat (or the first one) as soon as it's in the list.
    Restore(Option<i64>),
    /// `load_chats` finished: restore now, falling back to the first chat.
    Loaded,
    LoadMore,
    MoreLoaded {
        list: TdChatList,
        has_all_chats: bool,
    },
    Show(i64),
    /// Another part of the window shows this chat already.
    Mark(i64),
    Clear,
    SelectionChanged,
    /// A click on the chat that is open already.
    ClickedOpen,
    Unselect,
    Key(RowKey),
    /// Open a chat found by search; it may not be in the list.
    OpenChat(i64),
    ShowList(TdChatList),
    ScrollToTop,
    /// The lists with a tab, in the order of the tabs.
    Folders(Vec<TdChatList>),
    /// The tags of the folders may have changed.
    FoldersChanged,
    Failed(String),
}

#[derive(Debug)]
pub enum ChatListOutput {
    Open(i64),
    OpenCommunity(i64),
    /// Opened automatically at startup, without leaving the list on narrow windows.
    Restore(i64),
    /// Files dropped on a chat.
    Drop {
        chat_id: i64,
        paths: Vec<PathBuf>,
    },
    Toast(String),
}

#[relm4::component(pub)]
impl SimpleComponent for ChatList {
    type Init = (SharedStore, TabStrip);
    type Input = ChatListMsg;
    type Output = ChatListOutput;

    view! {
        gtk::Overlay {
            set_hexpand: true,
            set_vexpand: true,

            #[local_ref]
            stack -> gtk::Stack {
                set_transition_duration: SWITCH_MS,
            },

            add_overlay = &adw::Spinner {
                #[watch]
                set_visible: model.shown_page().rows.is_empty() && !model.shown_page().has_all_chats,
            },
        }
    }

    fn init(
        (store, strip): Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let shown = Rc::new(RefCell::new(TdChatList::Main));
        let mut model = ChatList {
            swipe_buttons: SwipeButtons::new(&root, store.clone(), shown.clone()),
            store,
            stack: gtk::Stack::new(),
            strip,
            pages: Vec::new(),
            folders: Vec::new(),
            tags: Vec::new(),
            open_chat_id: None,
            restore: None,
            dirty: HashSet::new(),
            is_flush_scheduled: false,
            is_loaded: false,
            is_growing: false,
            shown,
        };
        model.show_list(TdChatList::Main, &sender);
        let stack = &model.stack;
        let widgets = view_output!();
        let failed = sender.input_sender().clone();
        let actions = communities_ui::actions(&model.store, &root, move |error| {
            failed.emit(ChatListMsg::Failed(error));
        });
        root.insert_action_group(communities_ui::ACTION_GROUP, Some(&actions));
        let error_sender = sender.clone();
        root.insert_action_group(
            "chat",
            Some(&row_actions(
                model.store.clone(),
                model.shown.clone(),
                move |error| error_sender.input(ChatListMsg::Failed(error)),
            )),
        );

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: ChatListMsg, sender: ComponentSender<Self>) {
        match msg {
            ChatListMsg::LoadMore => self.load_more(&sender),
            ChatListMsg::MoreLoaded {
                list,
                has_all_chats,
            } => {
                if let Some(page) = self.pages.iter_mut().find(|page| page.list == list) {
                    page.is_loading = false;
                    page.has_all_chats = has_all_chats;
                }
            }
            ChatListMsg::Changed(chat_id) => self.mark_dirty(chat_id, &sender),
            ChatListMsg::Flush => self.flush(&sender),
            ChatListMsg::Grow => self.grow(&sender),
            ChatListMsg::Restore(chat_id) => self.restore = Some(chat_id),
            ChatListMsg::Loaded => {
                self.is_loaded = true;
                let first = self.chat_ids().take(preload::CHATS).collect();
                glib::spawn_future_local(preload::fetch_newest(first));
                let Some(saved) = self.restore else {
                    return;
                };
                let rows = &self.shown_page().rows;
                let chat_id = saved
                    .filter(|&id| rows.find(|row| row.id == id).is_some())
                    .or_else(|| self.chat_ids().next());
                if let Some(chat_id) = chat_id {
                    self.restore_chat(chat_id, &sender);
                }
            }
            ChatListMsg::Show(chat_id) => {
                let was_open = self.open_chat_id.replace(chat_id) == Some(chat_id);
                self.select_open();
                if was_open {
                    return;
                }

                let _ = sender.output(ChatListOutput::Open(chat_id));
            }
            ChatListMsg::Mark(chat_id) => {
                self.open_chat_id = Some(chat_id);
                self.select_open();
            }
            ChatListMsg::Clear => {
                for page in self.pages.drain(..) {
                    self.stack.remove(&page.root);
                }
                self.folders.clear();
                self.open_chat_id = None;
                self.restore = None;
                self.show_list(TdChatList::Main, &sender);
            }
            ChatListMsg::SelectionChanged => {
                let Some(chat_id) = self.selected_id() else {
                    return;
                };
                if self.open_chat_id == Some(chat_id) {
                    return;
                }
                if chat_id == archive::ROW_ID {
                    self.select_open();
                    let _ = self.stack.activate_action(archive::OPEN, None);
                    return;
                }
                if let Some(community_id) = communities::from_row_id(chat_id) {
                    // It is selected for the open chat behind it.
                    if self.open_row_id(&self.shown_list()) == Some(chat_id) {
                        return;
                    }
                    self.select_open();
                    let _ = sender.output(ChatListOutput::OpenCommunity(community_id));
                    return;
                }

                self.open_chat_id = Some(chat_id);
                self.select_open();
                let _ = sender.output(ChatListOutput::Open(chat_id));
            }
            ChatListMsg::ClickedOpen => {
                if let Some(id) = self.selected_id().and_then(communities::from_row_id) {
                    let _ = sender.output(ChatListOutput::OpenCommunity(id));
                } else if let Some(chat_id) = self.open_chat_id {
                    let _ = sender.output(ChatListOutput::Open(chat_id));
                }
            }
            ChatListMsg::Unselect => {
                self.open_chat_id = None;
                self.select_open();
            }
            ChatListMsg::Key(key) => {
                let page = self.shown_page();
                page.highlight.press(&page.rows, key);
            }
            ChatListMsg::OpenChat(chat_id) => {
                self.open_chat_id = Some(chat_id);
                self.select_open();
                let _ = sender.output(ChatListOutput::Open(chat_id));
            }
            ChatListMsg::ShowList(list) => self.show_list(list, &sender),
            ChatListMsg::ScrollToTop => self.shown_page().scroll_to_top(),
            ChatListMsg::Folders(lists) => self.set_folders(lists, &sender),
            ChatListMsg::FoldersChanged => self.refresh_tags(),
            ChatListMsg::Failed(error) => {
                let _ = sender.output(ChatListOutput::Toast(error));
            }
        }
    }
}

/// Other rows stand for a community or the archive.
fn is_chat(row_id: i64) -> bool {
    row_id != archive::ROW_ID && communities::from_row_id(row_id).is_none()
}

/// The selection doesn't change on a click on the selected row, so the list doesn't tell.
pub(super) fn open_row_click(on_click: impl Fn() + 'static) -> gtk::GestureClick {
    // Capture phase: the row isn't selected by this very click yet.
    let click = gtk::GestureClick::builder()
        .propagation_phase(gtk::PropagationPhase::Capture)
        .build();
    click.connect_released(move |gesture, presses, x, y| {
        let Some(view) = gesture.widget().filter(|_| presses == 1) else {
            return;
        };
        let picked = view.pick(x, y, gtk::PickFlags::DEFAULT);
        let is_selected = std::iter::successors(picked, |widget| widget.parent())
            .find(|widget| widget.parent().as_ref() == Some(&view))
            .is_some_and(|row| row.state_flags().contains(gtk::StateFlags::SELECTED));
        if is_selected {
            on_click();
        }
    });
    click
}

impl ChatList {
    /// Brings the chat's row in the shown list up to date; the others do it once they are shown.
    fn refresh_row(&mut self, chat_id: i64) {
        if is_chat(chat_id) && !self.store.borrow().chats.contains_key(&chat_id) {
            return;
        }

        let shown = self.shown_list();
        let Some(index) = self.pages.iter().position(|page| page.list == shown) else {
            return;
        };
        for page in self.pages.iter_mut().filter(|page| page.list != shown) {
            page.stale.insert(chat_id);
        }
        let row = self.build_row(chat_id, &shown);
        let is_open = self.open_row_id(&shown) == Some(chat_id);
        let page = &mut self.pages[index];
        let position = page.rows.find(|row| row.id == chat_id);
        let old = position.and_then(|position| page.rows.get(position));
        // Most updates are about something that the list doesn't show.
        let is_same = match (&old, &row) {
            (Some(old), Some(row)) => old.borrow().is_drawn_as(row),
            (None, None) => true,
            _ => false,
        };
        if is_same {
            return;
        }

        let is_at_top = page
            .rows
            .view
            .vadjustment()
            .is_none_or(|adjustment| adjustment.value() <= 0.0);
        if let Some(position) = position {
            page.rows.remove(position);
        }
        let Some(row) = row else {
            return;
        };
        page.rows.append(row);

        if is_open {
            page.select(Some(chat_id));
        }
        page.highlight.keep(&page.rows, chat_id);
        // ListView keeps its anchor row in view: a row sorted in above it at the top
        // would push the list down.
        let is_first = page
            .rows
            .get_visible(0)
            .is_some_and(|item| item.borrow().id == chat_id);
        if is_at_top && is_first {
            page.rows
                .view
                .scroll_to(0, gtk::ListScrollFlags::NONE, None);
        }
    }

    /// Runs for every new unread count too.
    fn refresh_tags(&mut self) {
        let tags = folder_tags::all(&self.store.borrow());
        if self.tags == tags {
            return;
        }

        self.tags = tags;
        let ids: HashSet<i64> = self
            .pages
            .iter()
            .flat_map(|page| {
                (0..page.rows.len())
                    .filter_map(|index| page.rows.get(index).map(|row| row.borrow().id))
            })
            .collect();
        for chat_id in ids {
            self.refresh_row(chat_id);
        }
    }

    /// For a list that is shown again.
    fn refresh_stale(&mut self) {
        let shown = self.shown_list();
        let page = self.pages.iter_mut().find(|page| page.list == shown);
        let stale = page.map(|page| std::mem::take(&mut page.stale));
        for chat_id in stale.into_iter().flatten() {
            self.refresh_row(chat_id);
        }
    }

    /// Queues a row rebuild. The flush runs at idle priority, after the main loop has
    /// drained the pending TDLib updates, so a burst costs one rebuild per chat.
    fn mark_dirty(&mut self, chat_id: i64, sender: &ComponentSender<Self>) {
        // It names the archived chats.
        self.dirty.extend([chat_id, archive::ROW_ID]);
        {
            let store = self.store.borrow();
            let communities = &store.communities;
            // The row of a community and those of its chats take each other's place.
            if let Some(id) = communities::from_row_id(chat_id) {
                self.dirty.extend(communities.touched_chats(id));
            }
            let row = communities.collapsed_of(chat_id).map(communities::row_id);
            self.dirty.extend(row);
        }
        if self.is_flush_scheduled {
            return;
        }

        self.is_flush_scheduled = true;
        let sender = sender.clone();
        glib::idle_add_local_once(move || sender.input(ChatListMsg::Flush));
    }

    fn flush(&mut self, sender: &ComponentSender<Self>) {
        let _step = frame_log::step("chat list");
        self.is_flush_scheduled = false;

        let start = Instant::now();
        let mut dirty = std::mem::take(&mut self.dirty).into_iter();
        for chat_id in dirty.by_ref() {
            self.refresh_row(chat_id);
            if self.restore == Some(Some(chat_id)) {
                self.restore_chat(chat_id, sender);
            }
            if self.is_loaded && start.elapsed() > FLUSH_LASTS {
                break;
            }
        }
        self.dirty.extend(dirty);
        if !self.dirty.is_empty() {
            self.is_flush_scheduled = true;
            let sender = sender.clone();
            glib::idle_add_local_full(AFTER_FRAME.into(), move || {
                sender.input(ChatListMsg::Flush);
                glib::ControlFlow::Break
            });
        }
        let buttons = self.swipe_buttons.clone();
        glib::idle_add_local_once(move || buttons.check());
    }

    fn load_more(&mut self, sender: &ComponentSender<Self>) {
        let page = self.shown_page();
        if page.is_loading || page.has_all_chats || page.rows.is_empty() {
            return;
        }

        self.request_chats(&self.shown_list(), sender);
    }

    fn request_chats(&mut self, list: &TdChatList, sender: &ComponentSender<Self>) {
        if let Some(page) = self.pages.iter_mut().find(|page| page.list == *list) {
            page.is_loading = true;
        }
        let list = list.clone();
        let sender = sender.clone();
        relm4::spawn(async move {
            let result = call(functions::load_chats(
                Some(list.clone()),
                CHATS_PAGE_SIZE,
                tdlib::client_id(),
            ))
            .await;
            let has_all_chats = result == Err(TdError::NotFound);
            sender.input(ChatListMsg::MoreLoaded {
                list,
                has_all_chats,
            });
        });
    }

    /// Of the shown list, from its top.
    fn chat_ids(&self) -> impl Iterator<Item = i64> {
        let rows = &self.shown_page().rows;
        (0..rows.len())
            .filter_map(|i| rows.get_visible(i).map(|item| item.borrow().id))
            .filter(|&id| is_chat(id))
    }

    fn shown_list(&self) -> TdChatList {
        self.shown.borrow().clone()
    }

    fn shown_page(&self) -> &ListPage {
        let shown = self.shown.borrow();
        self.pages
            .iter()
            .find(|page| page.list == *shown)
            .expect("a list gets its page before it is shown")
    }

    fn restore_chat(&mut self, chat_id: i64, sender: &ComponentSender<Self>) {
        self.restore = None;
        if self.open_chat_id.is_some() {
            return;
        }

        self.open_chat_id = Some(chat_id);
        self.select_open();
        let _ = sender.output(ChatListOutput::Restore(chat_id));
    }

    fn build_row(&self, chat_id: i64, list: &TdChatList) -> Option<ChatRow> {
        let store = self.store.borrow();
        if chat_id == archive::ROW_ID {
            let is_shown = matches!(list, TdChatList::Main) && !archive::is_hidden();
            return is_shown.then(|| ChatRow::of_archive(&store)).flatten();
        }
        let is_grouped = communities::is_grouped_in(list);
        if let Some(id) = communities::from_row_id(chat_id) {
            let is_shown = is_grouped && store.communities.collapsed().any(|known| known == id);
            return is_shown
                .then(|| ChatRow::of_community(&store, id, list))
                .flatten();
        }
        if is_grouped && store.communities.collapsed_of(chat_id).is_some() {
            return None;
        }
        let chat = store.chats.get(&chat_id)?;
        let order = store::list_order(chat, list);

        if order == 0 || store.removed_chats.contains(&chat_id) {
            return None;
        }

        let is_pinned = store::is_pinned(chat, list);
        let activity = store.chat_activity(chat);
        let mut row = ChatRow::of(&store, chat, order, is_pinned, activity);
        row.is_in_folder = matches!(list, TdChatList::Folder(_));
        row.tags = folder_tags::of(&store, chat, list);
        Some(row)
    }

    fn selected_id(&self) -> Option<i64> {
        let rows = &self.shown_page().rows;
        let position = rows.selection_model.selected();
        rows.get_visible(position).map(|item| item.borrow().id)
    }

    fn select_open(&self) {
        for page in &self.pages {
            page.select(self.open_row_id(&page.list));
        }
    }

    /// The row of the open chat, or that of the community it is behind.
    fn open_row_id(&self, list: &TdChatList) -> Option<i64> {
        let chat_id = self.open_chat_id?;
        let store = self.store.borrow();
        let community = store
            .communities
            .collapsed_of(chat_id)
            .filter(|_| communities::is_grouped_in(list));
        Some(community.map_or(chat_id, communities::row_id))
    }
}
