mod drop;
mod lists;
mod row;

use gettextrs::gettext;
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

use relm4::adw::prelude::*;
use relm4::gtk::glib;
use relm4::{ComponentParts, ComponentSender, SimpleComponent, adw, gtk};
use tdlib_rs::enums::ChatList as TdChatList;
use tdlib_rs::functions;

use super::folders::strip::TabStrip;
use super::row_actions::{ShownList, row_actions};
use super::{SWITCH_MS, SelectDirection};
use crate::components::chat_tile::ChatTileData;
use crate::components::custom_emoji;
use crate::features::chat_removal;
use crate::features::folder_editor;
use crate::features::media;
use crate::libs::format::format_date;
use crate::libs::tdlib;
use crate::libs::tdlib::{TdError, call};
use crate::modules::message_body;
use crate::modules::store;
use crate::modules::store::SharedStore;
use lists::ListPage;
use row::ChatRow;

const CHATS_PAGE_SIZE: i32 = 50;

pub struct ChatList {
    store: SharedStore,
    stack: gtk::Stack,
    /// The tabs, whose segment moves with the lists.
    strip: TabStrip,
    /// The main list, the folders and, once opened, the archive.
    pages: Vec<ListPage>,
    /// The lists with a tab, in the order of the tabs.
    folders: Vec<TdChatList>,
    open_chat_id: Option<i64>,
    /// Chat to open once the list has loaded: the last one, or the first if `None`.
    restore: Option<Option<i64>>,
    /// Chats changed since the last flush. TDLib sends bursts (hundreds of updates at
    /// startup or when a chat opens); each row is rebuilt and re-sorted once per burst.
    dirty: HashSet<i64>,
    is_flush_scheduled: bool,
    /// Shared with the row actions, which live outside the model.
    shown: ShownList,
}

#[derive(Debug)]
pub enum ChatListMsg {
    Changed(i64),
    Flush,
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
    Clear,
    SelectionChanged,
    /// A click on the chat that is open already.
    ClickedOpen,
    Unselect,
    Select(SelectDirection),
    /// Open a chat found by search; it may not be in the list.
    OpenChat(i64),
    ShowList(TdChatList),
    ScrollToTop,
    /// The lists with a tab, in the order of the tabs.
    Folders(Vec<TdChatList>),
    Failed(String),
}

#[derive(Debug)]
pub enum ChatListOutput {
    Open(i64),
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
        let mut model = ChatList {
            store,
            stack: gtk::Stack::new(),
            strip,
            pages: Vec::new(),
            folders: Vec::new(),
            open_chat_id: None,
            restore: None,
            dirty: HashSet::new(),
            is_flush_scheduled: false,
            shown: Rc::new(RefCell::new(TdChatList::Main)),
        };
        model.add_page(&TdChatList::Main, &sender);
        let stack = &model.stack;
        let widgets = view_output!();
        let error_sender = sender.clone();
        let (folders_store, parent) = (model.store.clone(), root.downgrade());
        root.insert_action_group(
            "chat",
            Some(&row_actions(
                model.store.clone(),
                model.shown.clone(),
                move |chat_id| {
                    if let Some(parent) = parent.upgrade() {
                        folder_editor::present_membership(&parent, &folders_store, chat_id);
                    }
                },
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
            ChatListMsg::Restore(chat_id) => self.restore = Some(chat_id),
            ChatListMsg::Loaded => {
                let Some(saved) = self.restore else {
                    return;
                };
                let rows = &self.shown_page().rows;
                let chat_id = saved
                    .filter(|&id| rows.find(|row| row.id == id).is_some())
                    .or_else(|| rows.get_visible(0).map(|item| item.borrow().id));
                if let Some(chat_id) = chat_id {
                    self.restore_chat(chat_id, &sender);
                }
            }
            ChatListMsg::Show(chat_id) => {
                self.select_id(chat_id);
                if self.open_chat_id == Some(chat_id) {
                    return;
                }

                self.open_chat_id = Some(chat_id);
                let _ = sender.output(ChatListOutput::Open(chat_id));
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

                self.open_chat_id = Some(chat_id);
                self.select_id(chat_id);
                let _ = sender.output(ChatListOutput::Open(chat_id));
            }
            ChatListMsg::ClickedOpen => {
                if let Some(chat_id) = self.open_chat_id {
                    let _ = sender.output(ChatListOutput::Open(chat_id));
                }
            }
            ChatListMsg::Unselect => {
                self.open_chat_id = None;
                for page in &self.pages {
                    page.select(None);
                }
            }
            ChatListMsg::Select(direction) => self.select_neighbour(direction),
            ChatListMsg::OpenChat(chat_id) => {
                self.select_id(chat_id);
                self.open_chat_id = Some(chat_id);
                let _ = sender.output(ChatListOutput::Open(chat_id));
            }
            ChatListMsg::ShowList(list) => self.show_list(list, &sender),
            ChatListMsg::ScrollToTop => self.shown_page().scroll_to_top(),
            ChatListMsg::Folders(lists) => self.set_folders(lists, &sender),
            ChatListMsg::Failed(error) => {
                let _ = sender.output(ChatListOutput::Toast(error));
            }
        }
    }
}

/// The selection doesn't change on a click on the selected row, so the list doesn't tell.
fn open_row_click(sender: ComponentSender<ChatList>) -> gtk::GestureClick {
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
            sender.input(ChatListMsg::ClickedOpen);
        }
    });
    click
}

impl ChatList {
    /// Rebuilds the chat's row in every list that has it.
    fn refresh_row(&mut self, chat_id: i64) {
        if !self.store.borrow().chats.contains_key(&chat_id) {
            return;
        }

        for index in 0..self.pages.len() {
            let row = self.build_row(chat_id, &self.pages[index].list);
            let page = &mut self.pages[index];
            let is_at_top = page
                .rows
                .view
                .vadjustment()
                .is_none_or(|adjustment| adjustment.value() <= 0.0);

            if let Some(position) = page.rows.find(|row| row.id == chat_id) {
                page.rows.remove(position);
            }
            let Some(row) = row else {
                continue;
            };
            page.rows.append(row);

            if self.open_chat_id == Some(chat_id) {
                page.select(Some(chat_id));
            }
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
    }

    /// Queues a row rebuild. The flush runs at idle priority, after the main loop has
    /// drained the pending TDLib updates, so a burst costs one rebuild per chat.
    fn mark_dirty(&mut self, chat_id: i64, sender: &ComponentSender<Self>) {
        self.dirty.insert(chat_id);
        if self.is_flush_scheduled {
            return;
        }

        self.is_flush_scheduled = true;
        let sender = sender.clone();
        glib::idle_add_local_once(move || sender.input(ChatListMsg::Flush));
    }

    fn flush(&mut self, sender: &ComponentSender<Self>) {
        self.is_flush_scheduled = false;

        let dirty = std::mem::take(&mut self.dirty);
        for chat_id in dirty {
            self.refresh_row(chat_id);
            if self.restore == Some(Some(chat_id)) {
                self.restore_chat(chat_id, sender);
            }
        }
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
        self.select_id(chat_id);
        let _ = sender.output(ChatListOutput::Restore(chat_id));
    }

    fn build_row(&self, chat_id: i64, list: &TdChatList) -> Option<ChatRow> {
        let store = self.store.borrow();
        let chat = store.chats.get(&chat_id)?;
        let order = store::list_order(chat, list);

        if order == 0 || store.removed_chats.contains(&chat_id) {
            return None;
        }

        let last_message = chat.last_message.as_ref();
        let activity = store.chat_activity(chat);
        let draft = store::draft_text(chat).filter(|_| activity.is_none());
        let (preview_author, preview, date) = match draft {
            Some((text, date)) => (
                Some(gettext("Draft")),
                Some(message_body::two_line_snippet(text)),
                format_date(date),
            ),
            None => (
                last_message.and_then(|m| store.preview_author(chat, m)),
                last_message.map(|m| message_body::two_line_snippet(&media::preview_text(m))),
                last_message
                    .map(|m| format!("{} {}", message_body::receipt(chat, m), format_date(m.date)))
                    .unwrap_or_default(),
            ),
        };

        let is_typing = activity.is_some();
        let subtitle = activity
            .map(message_body::plain)
            .or(preview)
            .unwrap_or_default();
        let thumbnail = last_message
            .filter(|_| draft.is_none() && !is_typing)
            .and_then(|m| media::preview_thumbnail(&m.content));
        let is_pinned = store::is_pinned(chat, list);
        Some(ChatRow {
            id: chat_id,
            order,
            tile: ChatTileData {
                places: custom_emoji::places_in(&subtitle),
                subtitle: subtitle.text,
                ..ChatTileData::from_chat(&store, chat, true)
            },
            has_mention: chat.unread_mention_count > 0,
            has_reaction: chat.unread_reaction_count > 0,
            is_typing,
            is_draft: draft.is_some(),
            preview_author,
            thumbnail,
            date: date.trim().to_owned(),
            unread_count: chat.unread_count,
            is_muted: store.is_muted(chat),
            is_pinned,
            is_archived: store::list_order(chat, &TdChatList::Archive) != 0,
            is_marked_unread: chat.is_marked_as_unread,
            removal: chat_removal::menu_entries(&store, chat),
        })
    }

    fn selected_id(&self) -> Option<i64> {
        let rows = &self.shown_page().rows;
        let position = rows.selection_model.selected();
        rows.get_visible(position).map(|item| item.borrow().id)
    }

    fn select_id(&self, chat_id: i64) {
        for page in &self.pages {
            page.select(Some(chat_id));
        }
    }

    fn select_neighbour(&self, direction: SelectDirection) {
        let rows = &self.shown_page().rows;
        let count = rows.selection_model.n_items();
        let selected = rows.selection_model.selected();

        if count == 0 {
            return;
        }

        let position = match (direction, selected == gtk::INVALID_LIST_POSITION) {
            (_, true) => 0,
            (SelectDirection::Next, false) => (selected + 1).min(count - 1),
            (SelectDirection::Previous, false) => selected.saturating_sub(1),
        };
        rows.selection_model.set_selected(position);
        rows.view
            .scroll_to(position, gtk::ListScrollFlags::FOCUS, None);
    }
}
