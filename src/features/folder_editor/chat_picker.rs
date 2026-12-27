//! A dialog to pick chats: one with a click, or several with checks.

use std::cell::RefCell;
use std::cmp::Reverse;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::glib;
use relm4::typed_view::list::{RelmListItem, TypedListView};
use relm4::{adw, gtk};
use tdlib_rs::enums::{ChatList, Chats};
use tdlib_rs::functions;

use super::ensure_chats;
use crate::components::chat_tile::{ChatTile, ChatTileData, TileLayout};
use crate::components::widgets::leave_search;
use crate::libs::tdlib::{self, call};
use crate::modules::store::{self, SharedStore};

const DIALOG_WIDTH: i32 = 360;
const DIALOG_HEIGHT: i32 = 480;
/// More chats than this are found by no one in a list.
const LISTED_MAX: i32 = 1000;

pub struct Request {
    pub title: String,
    pub picked: Vec<i64>,
    /// The chats to choose from; `None` is all of them.
    pub among: Option<Vec<i64>>,
    pub limit: usize,
}

struct Row {
    id: i64,
    tile: ChatTileData,
    picked: Rc<RefCell<Vec<i64>>>,
    has_check: bool,
    /// While the row is on screen.
    check: Option<gtk::CheckButton>,
}

struct RowWidgets {
    tile: ChatTile,
    check: gtk::CheckButton,
}

impl RelmListItem for Row {
    type Root = gtk::Box;
    type Widgets = RowWidgets;

    fn setup(_item: &gtk::ListItem) -> (gtk::Box, RowWidgets) {
        let tile = ChatTile::new(TileLayout {
            avatar_size: 32,
            row_spacing: 0,
            has_subtitle: false,
            is_heading: false,
            has_online_dot: false,
        });
        tile.root.set_hexpand(true);
        // The row takes the click.
        let check = gtk::CheckButton::builder()
            .can_target(false)
            .can_focus(false)
            .build();
        let root = gtk::Box::builder().spacing(8).build();
        root.append(&tile.root);
        root.append(&check);
        (root, RowWidgets { tile, check })
    }

    fn bind(&mut self, widgets: &mut RowWidgets, _root: &mut gtk::Box) {
        widgets.tile.bind(&self.tile);
        widgets.check.set_visible(self.has_check);
        widgets
            .check
            .set_active(self.picked.borrow().contains(&self.id));
        self.check = Some(widgets.check.clone());
    }

    fn unbind(&mut self, _widgets: &mut RowWidgets, _root: &mut gtk::Box) {
        self.check = None;
    }
}

pub fn present(
    parent: &impl IsA<gtk::Widget>,
    store: &SharedStore,
    request: Request,
    on_done: impl Fn(Vec<i64>) + 'static,
) {
    let query = Rc::new(RefCell::new(String::new()));
    let mut list = TypedListView::<Row, gtk::NoSelection>::new();
    let filter_query = query.clone();
    list.add_filter(move |row| {
        let title = row.tile.title.to_lowercase();
        title.contains(filter_query.borrow().as_str())
    });
    list.view.add_css_class("navigation-sidebar");
    list.view.add_css_class("compact-tiles");
    list.view.set_single_click_activate(true);
    let view = list.view.clone();
    let list = Rc::new(RefCell::new(list));

    let search = gtk::SearchEntry::builder()
        .placeholder_text(gettext("Search chats"))
        .margin_start(8)
        .margin_end(8)
        .build();
    let filtered = Rc::downgrade(&list);
    search.connect_stop_search(leave_search);
    search.connect_search_changed(move |search| {
        *query.borrow_mut() = search.text().trim().to_lowercase();
        if let Some(list) = filtered.upgrade() {
            list.borrow().notify_filter_changed(0);
        }
    });

    let stack = gtk::Stack::new();
    stack.add_named(&adw::Spinner::new(), Some("loading"));
    stack.add_named(
        &gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&view)
            .build(),
        Some("list"),
    );
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&stack));

    let done = gtk::Button::builder()
        .label(gettext("Done"))
        .css_classes(["suggested-action"])
        .visible(request.limit > 1)
        .build();
    let header = adw::HeaderBar::new();
    header.pack_end(&done);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.add_top_bar(&search);
    toolbar.set_content(Some(&toasts));
    let dialog = adw::Dialog::builder()
        .title(&request.title)
        .content_width(DIALOG_WIDTH)
        .content_height(DIALOG_HEIGHT)
        .child(&toolbar)
        .build();
    dialog.set_focus(Some(&search));

    let picked = Rc::new(RefCell::new(request.picked));
    let (closing, chosen) = (dialog.downgrade(), picked.clone());
    let finish = Rc::new(move || {
        if let Some(dialog) = closing.upgrade() {
            dialog.close();
        }
        on_done(chosen.borrow().clone());
    });
    let finish_many = finish.clone();
    done.connect_clicked(move |_| finish_many());

    let (clicked, chosen, limit) = (Rc::downgrade(&list), picked.clone(), request.limit);
    view.connect_activate(move |_, position| {
        let row = clicked
            .upgrade()
            .and_then(|list| list.borrow().get_visible(position));
        let Some(row) = row else {
            return;
        };
        let row = row.borrow();
        if limit == 1 {
            chosen.replace(vec![row.id]);
            finish();
            return;
        }
        let mut chosen = chosen.borrow_mut();
        let was_picked = chosen.contains(&row.id);
        if was_picked {
            chosen.retain(|id| *id != row.id);
        } else if chosen.len() >= limit {
            let text = gettext("Sorry, you can only add up to {count} chats.");
            let text = text.replace("{count}", &limit.to_string());
            toasts.add_toast(adw::Toast::new(&text));
            return;
        } else {
            chosen.push(row.id);
        }
        if let Some(check) = &row.check {
            check.set_active(!was_picked);
        }
    });

    // The list lives as long as the dialog; the handlers above hold it weakly.
    dialog.connect_closed(glib::clone!(
        #[strong]
        list,
        move |_| {
            let _ = &list;
        }
    ));
    dialog.present(Some(parent));

    let (store, list) = (store.clone(), Rc::downgrade(&list));
    relm4::spawn_local(async move {
        let chat_ids = match request.among {
            Some(chat_ids) => chat_ids,
            None => all_chats(&store).await,
        };
        let first = picked.borrow().clone();
        let others = chat_ids.into_iter().filter(|id| !first.contains(id));
        let chat_ids: Vec<i64> = first.iter().copied().chain(others).collect();
        ensure_chats(&store, &chat_ids).await;

        let Some(list) = list.upgrade() else {
            return;
        };
        let store = store.borrow();
        let chats = chat_ids.iter().filter_map(|id| store.chats.get(id));
        list.borrow_mut().extend_from_iter(chats.map(|chat| Row {
            id: chat.id,
            tile: ChatTileData::from_chat(&store, chat, false),
            picked: picked.clone(),
            has_check: request.limit > 1,
            check: None,
        }));
        stack.set_visible_child_name("list");
    });
}

/// The main list, then the archive. The chat list loads only as far as it was scrolled, so
/// TDLib is asked for the rest.
async fn all_chats(store: &SharedStore) -> Vec<i64> {
    let mut chat_ids = Vec::new();
    for list in [ChatList::Main, ChatList::Archive] {
        let request = functions::get_chats(Some(list.clone()), LISTED_MAX, tdlib::client_id());
        match call(request).await {
            Ok(Chats::Chats(chats)) => chat_ids.extend(chats.chat_ids),
            Err(_) => chat_ids.extend(known_chats(store, &list)),
        }
    }
    chat_ids
}

fn known_chats(store: &SharedStore, list: &ChatList) -> Vec<i64> {
    let store = store.borrow();
    let mut chats: Vec<(i64, i64)> = store
        .chats
        .values()
        .map(|chat| (store::list_order(chat, list), chat.id))
        .filter(|(order, _)| *order != 0)
        .collect();
    chats.sort_by_key(|chat| Reverse(*chat));
    chats.into_iter().map(|(_, id)| id).collect()
}
