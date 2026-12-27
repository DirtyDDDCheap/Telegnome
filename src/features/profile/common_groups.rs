//! The groups that the user and another person are both in.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::gtk::prelude::*;
use relm4::typed_view::list::{RelmListItem, TypedListView};
use relm4::{Sender, gtk};
use tdlib_rs::enums::Chats;
use tdlib_rs::functions;

use super::shared_media::SharedMediaOutput;
use crate::components::chat_tile::{ChatTile, ChatTileData, TileLayout};
use crate::libs::tdlib::{call, client_id};
use crate::modules::store::SharedStore;

const PAGE_SIZE: i32 = 100;

pub struct CommonGroups {
    pub root: gtk::ScrolledWindow,
    list: Rc<List>,
}

struct List {
    store: SharedStore,
    output: Sender<SharedMediaOutput>,
    rows: RefCell<TypedListView<Row, gtk::NoSelection>>,
    user_id: Cell<i64>,
    /// The last group shown; `None` once there are no more.
    from: Cell<Option<i64>>,
    /// Bumped by every person: late answers are dropped.
    epoch: Cell<u32>,
}

impl CommonGroups {
    pub fn new(store: &SharedStore, output: &Sender<SharedMediaOutput>) -> Self {
        let rows = TypedListView::<Row, gtk::NoSelection>::new();
        rows.view.add_css_class("navigation-sidebar");
        rows.view.add_css_class("member-list");
        rows.view.set_single_click_activate(true);
        let root = gtk::ScrolledWindow::builder()
            .vexpand(true)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&rows.view)
            .build();
        let view = rows.view.clone();
        let list = Rc::new(List {
            store: store.clone(),
            output: output.clone(),
            rows: RefCell::new(rows),
            user_id: Cell::default(),
            from: Cell::default(),
            epoch: Cell::default(),
        });
        let shown = list.clone();
        view.connect_activate(move |_, position| {
            let row = shown.rows.borrow().get(position);
            if let Some(row) = row {
                let id = row.borrow().chat_id;
                shown.output.emit(SharedMediaOutput::Chat(id));
            }
        });
        let shown = list.clone();
        root.connect_edge_reached(move |_, edge| {
            if edge == gtk::PositionType::Bottom {
                shown.load();
            }
        });
        Self { root, list }
    }

    pub fn open(&self, user_id: i64) {
        self.list.rows.borrow_mut().clear();
        self.list.user_id.set(user_id);
        self.list.epoch.set(self.list.epoch.get() + 1);
        self.list.from.set(Some(0));
        self.list.load();
    }
}

impl List {
    fn load(self: &Rc<Self>) {
        // Taken, so a second edge while loading asks for nothing.
        let Some(from) = self.from.take() else {
            return;
        };
        let request =
            functions::get_groups_in_common(self.user_id.get(), from, PAGE_SIZE, client_id());
        let (this, epoch) = (self.clone(), self.epoch.get());
        relm4::spawn_local(async move {
            let found = call(request).await;
            if this.epoch.get() != epoch {
                return;
            }
            match found {
                Ok(Chats::Chats(found)) => {
                    this.from.set(found.chat_ids.last().copied());
                    let store = this.store.borrow();
                    let rows = found.chat_ids.iter().filter_map(|id| {
                        let chat = store.chats.get(id)?;
                        let mut tile = ChatTileData::from_chat(&store, chat, false);
                        tile.subtitle = store.chat_subtitle(chat);
                        Some(Row { chat_id: *id, tile })
                    });
                    this.rows.borrow_mut().extend_from_iter(rows);
                }
                Err(error) => this
                    .output
                    .emit(SharedMediaOutput::Toast(error.to_string())),
            }
        });
    }
}

struct Row {
    chat_id: i64,
    tile: ChatTileData,
}

impl RelmListItem for Row {
    type Root = gtk::Box;
    type Widgets = ChatTile;

    fn setup(_item: &gtk::ListItem) -> (gtk::Box, ChatTile) {
        let tile = ChatTile::new(TileLayout {
            avatar_size: 40,
            row_spacing: 2,
            has_subtitle: true,
            is_heading: true,
            has_online_dot: false,
        });
        (tile.root.clone(), tile)
    }

    fn bind(&mut self, tile: &mut ChatTile, _root: &mut gtk::Box) {
        tile.bind(&self.tile);
    }
}
