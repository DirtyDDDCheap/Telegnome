//! Whose messages to look for: the members of a group, with a search of their own.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk;
use tdlib_rs::enums::{ChatMembers, MessageSender};
use tdlib_rs::functions;

use crate::components::chat_tile::{ChatTile, ChatTileData, TileLayout};
use crate::components::widgets::leave_search;
use crate::libs::tdlib::{self, call};
use crate::modules::store::{SharedStore, Store};

const MEMBERS_LIMIT: i32 = 100;

#[derive(Clone)]
pub struct SenderPicker {
    pub popover: gtk::Popover,
    parts: Rc<Parts>,
}

struct Parts {
    store: SharedStore,
    chat_id: Cell<i64>,
    /// Goes up with every search: older answers are dropped.
    run: Cell<u32>,
    entry: gtk::SearchEntry,
    list: gtk::ListBox,
    status: gtk::Label,
    members: RefCell<Vec<MessageSender>>,
}

impl SenderPicker {
    pub fn new(store: SharedStore, on_pick: impl Fn(MessageSender) + 'static) -> Self {
        let entry = gtk::SearchEntry::builder()
            .placeholder_text(gettext("Search members"))
            .build();
        entry.connect_stop_search(leave_search);
        let list = gtk::ListBox::builder()
            .css_classes(["navigation-sidebar", "compact-tiles"])
            .build();
        let status = gtk::Label::builder()
            .css_classes(["dim-label"])
            .margin_top(24)
            .margin_bottom(24)
            .build();
        list.set_placeholder(Some(&status));
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .min_content_width(260)
            .min_content_height(320)
            .child(&list)
            .build();
        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .build();
        content.append(&entry);
        content.append(&scrolled);
        let popover = gtk::Popover::builder().child(&content).build();

        let parts = Rc::new(Parts {
            store,
            chat_id: Cell::default(),
            run: Cell::default(),
            entry,
            list,
            status,
            members: RefCell::default(),
        });
        let on_pick = Rc::new(on_pick);
        parts.list.connect_row_activated({
            let (parts, on_pick) = (Rc::downgrade(&parts), on_pick.clone());
            move |_, row| {
                if let Some(member) = parts.upgrade().and_then(|parts| parts.member(row.index())) {
                    on_pick(member);
                }
            }
        });
        parts.entry.connect_activate({
            let parts = Rc::downgrade(&parts);
            move |_| {
                if let Some(member) = parts.upgrade().and_then(|parts| parts.member(0)) {
                    on_pick(member);
                }
            }
        });
        parts.entry.connect_search_changed({
            let parts = Rc::downgrade(&parts);
            move |_| {
                if let Some(parts) = parts.upgrade() {
                    parts.load();
                }
            }
        });
        popover.connect_show({
            let parts = Rc::downgrade(&parts);
            move |_| {
                if let Some(parts) = parts.upgrade() {
                    parts.entry.set_text("");
                    parts.entry.grab_focus();
                    parts.load();
                }
            }
        });
        Self { popover, parts }
    }

    pub fn set_chat(&self, chat_id: i64) {
        if self.parts.chat_id.replace(chat_id) != chat_id {
            self.parts.run.set(self.parts.run.get() + 1);
            self.parts.fill(Vec::new());
        }
    }
}

impl Parts {
    fn member(&self, index: i32) -> Option<MessageSender> {
        let index = usize::try_from(index).ok()?;
        self.members.borrow().get(index).cloned()
    }

    fn load(self: &Rc<Self>) {
        let run = self.run.get() + 1;
        self.run.set(run);
        if self.members.borrow().is_empty() {
            self.status.set_label(&gettext("Loading…"));
        }
        let (parts, query) = (self.clone(), self.entry.text().trim().to_owned());
        relm4::spawn_local(async move {
            let found = call(functions::search_chat_members(
                parts.chat_id.get(),
                query,
                MEMBERS_LIMIT,
                None,
                tdlib::client_id(),
            ))
            .await;
            if parts.run.get() != run {
                return;
            }
            match found {
                Ok(ChatMembers::ChatMembers(found)) => {
                    parts.status.set_label(&gettext("No Results Found"));
                    parts.fill(found.members.into_iter().map(|m| m.member_id).collect());
                }
                Err(error) => {
                    parts.status.set_label(&error.to_string());
                    parts.fill(Vec::new());
                }
            }
        });
    }

    fn fill(&self, found: Vec<MessageSender>) {
        self.list.remove_all();
        let store = self.store.borrow();
        let mut members = Vec::with_capacity(found.len());
        for member in found {
            if let Some(data) = tile_data(&store, &member) {
                let tile = ChatTile::new(TileLayout {
                    avatar_size: 32,
                    row_spacing: 0,
                    has_subtitle: false,
                    is_heading: false,
                    has_online_dot: false,
                });
                tile.bind(&data);
                self.list.append(&tile.root);
                members.push(member);
            }
        }
        drop(store);
        self.members.replace(members);
    }
}

fn tile_data(store: &Store, member: &MessageSender) -> Option<ChatTileData> {
    match member {
        MessageSender::User(user) => store.users.get(&user.user_id).map(ChatTileData::from_user),
        MessageSender::Chat(chat) => {
            let chat = store.chats.get(&chat.chat_id)?;
            Some(ChatTileData::from_chat(store, chat, false))
        }
    }
}
