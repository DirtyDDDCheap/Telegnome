//! Ctrl+K: opens a chat by a few letters of its name, without leaving the keyboard.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::{gdk, glib};
use relm4::{RelmWidgetExt, adw, gtk};
use tdlib_rs::enums::{self, ChatList, TopChatCategory};
use tdlib_rs::functions;

use super::global_search::collect::{self, Answers, Entries, Found, Kind, Section};
use super::global_search::{open_found, row};
use crate::bench;
use crate::components::chat_tile::{ChatTile, ChatTileData, TileLayout};
use crate::libs::tdlib;
use crate::modules::store::{SharedStore, main_list_order};

const WIDTH: i32 = 360;
const HEIGHT: i32 = 460;
const RECENT_COUNT: usize = 3;
const POPULAR_COUNT: i32 = 20;
/// The server is asked only once the typing pauses.
const SERVER_DELAY: Duration = Duration::from_millis(200);

type OnOpen = Rc<dyn Fn(Result<i64, String>)>;

struct Switcher {
    store: SharedStore,
    /// It is open already, so it isn't offered.
    open_chat: Option<i64>,
    dialog: glib::WeakRef<adw::Dialog>,
    list: gtk::ListBox,
    viewport: gtk::Viewport,
    empty: gtk::Image,
    entries: Entries,
    answers: RefCell<Answers>,
    query: RefCell<String>,
    /// Goes up with every change of the query: older answers are dropped.
    run: Cell<u64>,
    on_open: OnOpen,
}

pub fn present(
    parent: &impl IsA<gtk::Widget>,
    store: SharedStore,
    open_chat: Option<i64>,
    on_open: impl Fn(Result<i64, String>) + 'static,
) {
    let entry = gtk::SearchEntry::builder()
        .placeholder_text(gettext("Search"))
        .search_delay(0)
        .build();
    entry.set_margin_all(12);
    entry.set_margin_bottom(6);

    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Browse)
        .css_classes(["navigation-sidebar", "compact-tiles"])
        .build();
    let viewport = gtk::Viewport::builder()
        .scroll_to_focus(false)
        .child(&list)
        .build();
    let scrolled = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&viewport)
        .build();
    let empty = gtk::Image::builder()
        .icon_name("ggram-search-symbolic")
        .pixel_size(48)
        .css_classes(["dim-label"])
        .visible(false)
        .build();
    let results = gtk::Overlay::builder().child(&scrolled).build();
    results.add_overlay(&empty);

    let hint = gtk::Label::builder()
        .label(gettext(
            "<b>Tab</b> or <b>↑ ↓</b> to navigate, <b>⏎</b> to select, <b>Esc</b> to dismiss",
        ))
        .use_markup(true)
        .wrap(true)
        .justify(gtk::Justification::Center)
        .css_classes(["caption", "dim-label"])
        .build();
    hint.set_margin_all(12);

    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.append(&entry);
    content.append(&results);
    content.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    content.append(&hint);
    let dialog = adw::Dialog::builder()
        .title(gettext("Quick Search"))
        .content_width(WIDTH)
        .content_height(HEIGHT)
        .child(&content)
        .build();
    dialog.set_focus(Some(&entry));

    let switcher = Rc::new(Switcher {
        store,
        open_chat,
        dialog: dialog.downgrade(),
        list,
        viewport,
        empty,
        entries: Entries::default(),
        answers: RefCell::default(),
        query: RefCell::default(),
        run: Cell::new(0),
        on_open: Rc::new(on_open),
    });
    switcher.connect(&entry);
    switcher.search(String::new());
    // The handlers hold it weakly: it lives as long as the dialog.
    dialog.connect_closed(move |_| {
        let _ = &switcher;
    });
    dialog.present(Some(parent));
}

impl Switcher {
    fn connect(self: &Rc<Self>, entry: &gtk::SearchEntry) {
        row::set_headers(&self.list, &self.entries, |section| {
            let title = match section {
                Section::Recent => gettext("Recent"),
                Section::Popular => gettext("Popular"),
                Section::Chats | Section::Global | Section::Messages => return None,
            };
            Some(row::section_title(&title).upcast())
        });

        let this = Rc::downgrade(self);
        self.list.connect_row_activated(move |_, row| {
            if let Some(this) = this.upgrade() {
                this.open(row.index());
            }
        });
        let this = Rc::downgrade(self);
        entry.connect_search_changed(move |entry| {
            if let Some(this) = this.upgrade() {
                this.search(entry.text().trim().to_owned());
            }
        });
        let this = Rc::downgrade(self);
        entry.connect_activate(move |_| {
            let Some(this) = this.upgrade() else {
                return;
            };
            if let Some(row) = this.list.selected_row() {
                this.open(row.index());
            }
        });
        let dialog = self.dialog.clone();
        entry.connect_stop_search(move |_| {
            if let Some(dialog) = dialog.upgrade() {
                dialog.close();
            }
        });

        let keys = gtk::EventControllerKey::new();
        // The entry would move its focus on Tab.
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let this = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| {
            let step = match key {
                gdk::Key::Down | gdk::Key::KP_Down | gdk::Key::Tab => 1,
                gdk::Key::Up | gdk::Key::KP_Up | gdk::Key::ISO_Left_Tab => -1,
                _ => return glib::Propagation::Proceed,
            };
            if let Some(this) = this.upgrade() {
                this.step(step);
            }
            glib::Propagation::Stop
        });
        entry.add_controller(keys);
    }

    /// Moves the selection, around the ends too.
    fn step(&self, step: i32) {
        let count = self.entries.borrow().len() as i32;
        if count == 0 {
            return;
        }
        let selected = self.list.selected_row().map_or(-1, |row| row.index());
        let next = if selected < 0 && step < 0 {
            count - 1
        } else {
            (selected + step).rem_euclid(count)
        };
        if let Some(row) = self.list.row_at_index(next) {
            self.list.select_row(Some(&row));
            self.viewport.scroll_to(&row, None);
        }
        // Its header would stay hidden above the first row.
        if next == 0
            && let Some(adjustment) = self.viewport.vadjustment()
        {
            adjustment.set_value(0.0);
        }
    }

    fn open(&self, index: i32) {
        let found = usize::try_from(index)
            .ok()
            .and_then(|index| self.entries.borrow().get(index).copied());
        let Some(Found { id, is_user, .. }) = found else {
            return;
        };
        if let Some(dialog) = self.dialog.upgrade() {
            dialog.close();
        }
        let on_open = self.on_open.clone();
        relm4::spawn_local(async move { on_open(open_found(id, is_user).await) });
    }

    fn search(self: &Rc<Self>, query: String) {
        let run = self.run.get() + 1;
        self.run.set(run);
        self.query.replace(query.clone());
        self.answers.replace(Answers::default());
        if query.is_empty() {
            self.suggest(run);
            return;
        }

        // What was picked belonged to the previous query.
        self.entries.borrow_mut().clear();
        self.show_answers();
        for kind in Kind::ALL {
            let (this, query) = (Rc::downgrade(self), query.clone());
            relm4::spawn_local(async move {
                if !matches!(kind, Kind::Known) {
                    glib::timeout_future(SERVER_DELAY).await;
                }
                let is_current = || this.upgrade().filter(|this| this.run.get() == run);
                if is_current().is_none() {
                    return;
                }
                let ids = collect::request(kind, query).await;
                if let Some(this) = is_current() {
                    this.answers.borrow_mut().put(kind, ids);
                    this.show_answers();
                }
            });
        }
    }

    fn show_answers(&self) {
        let found = {
            let store = self.store.borrow();
            let lists = [ChatList::Main, ChatList::Archive];
            let mut answers = self.answers.borrow_mut();
            answers.local = collect::local_matches(&store, &lists, &self.query.borrow());
            answers.collect(&store)
        };
        self.show(found);
    }

    /// Nothing typed: the chats opened last, then the people written to most.
    fn suggest(self: &Rc<Self>, run: u64) {
        let this = Rc::downgrade(self);
        relm4::spawn_local(async move {
            let (recent, popular) = if bench::is_enabled() {
                Default::default()
            } else {
                // One more: the open chat is among them.
                (
                    opened_last(RECENT_COUNT as i32 + 1).await,
                    written_most().await,
                )
            };
            if let Some(this) = this.upgrade().filter(|this| this.run.get() == run) {
                this.show_suggestions(recent, popular);
            }
        });
    }

    fn show_suggestions(&self, mut recent: Vec<i64>, mut popular: Vec<i64>) {
        {
            let store = self.store.borrow();
            let is_offered = |id: &i64| Some(*id) != self.open_chat && store.chats.contains_key(id);
            let mut listed: Vec<_> = store
                .chats
                .values()
                .filter(|chat| main_list_order(chat) != 0)
                .collect();
            listed.sort_by_key(|chat| std::cmp::Reverse(main_list_order(chat)));
            let listed: Vec<_> = listed.iter().map(|chat| chat.id).collect();
            // A new account has neither, and top chats can be switched off.
            for ids in [&mut recent, &mut popular] {
                if ids.is_empty() {
                    ids.clone_from(&listed);
                }
                ids.retain(is_offered);
            }
        }
        recent.truncate(RECENT_COUNT);
        popular.retain(|id| !recent.contains(id));
        popular.truncate(POPULAR_COUNT as usize);

        let section = |ids: Vec<i64>, section| {
            ids.into_iter().map(move |id| Found {
                id,
                is_user: false,
                section,
            })
        };
        let recent = section(recent, Section::Recent);
        self.show(recent.chain(section(popular, Section::Popular)).collect());
    }

    fn show(&self, found: Vec<Found>) {
        let rows: Vec<_> = {
            let store = self.store.borrow();
            let row = |found| Some((found, chat_row(&row::tile_data(&store, found)?)));
            found.into_iter().filter_map(row).collect()
        };
        // More answers to the same query keep what was picked with the arrows.
        let picked = self.list.selected_row().filter(|row| row.index() > 0);
        let picked =
            picked.and_then(|row| Some(self.entries.borrow().get(row.index() as usize)?.id));
        let position = rows.iter().position(|(found, _)| Some(found.id) == picked);

        // Emptied first: the header function runs for each row that is added.
        self.list.remove_all();
        self.entries
            .replace(rows.iter().map(|(found, _)| *found).collect());
        for (_, row) in &rows {
            self.list.append(row);
        }
        self.empty.set_visible(rows.is_empty());
        let row = self.list.row_at_index(position.unwrap_or_default() as i32);
        self.list.select_row(row.as_ref());
        if position.is_none()
            && let Some(adjustment) = self.viewport.vadjustment()
        {
            adjustment.set_value(0.0);
        }
    }
}

fn chat_row(data: &ChatTileData) -> gtk::ListBoxRow {
    let tile = ChatTile::new(TileLayout {
        avatar_size: 32,
        row_spacing: 0,
        has_subtitle: false,
        is_heading: false,
        has_online_dot: false,
    });
    tile.bind(data);
    gtk::ListBoxRow::builder().child(&tile.root).build()
}

pub async fn opened_last(limit: i32) -> Vec<i64> {
    ids(functions::get_recently_opened_chats(limit, tdlib::client_id()).await)
}

pub async fn written_most() -> Vec<i64> {
    let category = TopChatCategory::Users;
    ids(functions::get_top_chats(category, POPULAR_COUNT, tdlib::client_id()).await)
}

fn ids<E>(chats: Result<enums::Chats, E>) -> Vec<i64> {
    chats.map_or_else(|_| Vec::new(), |enums::Chats::Chats(chats)| chats.chat_ids)
}
