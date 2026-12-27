//! What members and administrators did in a group or channel in the last 48 hours.

mod event;
mod filters;

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::{glib, pango};
use relm4::typed_view::list::{RelmListItem, TypedListView};
use relm4::{RelmWidgetExt, adw, gtk};
use tdlib_rs::enums::ChatEvents;
use tdlib_rs::functions;

use crate::components::chat_tile::{ChatTileData, bind_avatar, skeleton_rows};
use crate::components::thumbnail::Thumbnail;
use crate::components::widgets::{icon_button, leave_search};
use crate::features::media::{Media, MediaKind, viewer};
use crate::features::members::{Frame, id_of, know_person, tile};
use crate::libs::format;
use crate::libs::tdlib::{call, client_id};
use crate::modules::rich_text;
use event::{Entry, Quote};
use filters::Choice;

const PAGE_SIZE: i32 = 50;
const AVATAR: i32 = 36;
/// A deleted message can be a whole article.
const QUOTE_LINES: usize = 8;
const QUOTE_CHARS: usize = 60;
const PICTURE: i32 = 56;

struct Log {
    frame: Frame,
    stack: gtk::Stack,
    empty: adw::StatusPage,
    filter: gtk::Button,
    query: RefCell<String>,
    choice: RefCell<Choice>,
    rows: RefCell<TypedListView<Row, gtk::NoSelection>>,
    /// Bumped by every new search: late answers are dropped.
    epoch: Cell<u32>,
    /// The oldest event shown; `None` once there are no older ones.
    from: Cell<Option<i64>>,
    is_loading: Cell<bool>,
}

pub fn open(frame: &Frame) {
    let mut rows = TypedListView::<Row, gtk::NoSelection>::new();
    rows.view.add_css_class("navigation-sidebar");
    rows.view.add_css_class("member-list");
    rows.view.set_single_click_activate(true);
    rows.clear();
    let scrolled = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&rows.view)
        .build();
    let empty = adw::StatusPage::builder()
        .icon_name("ggram-clock-symbolic")
        .build();
    let stack = gtk::Stack::builder().vexpand(true).build();
    stack.add_named(&skeleton_rows(), Some("loading"));
    stack.add_named(&scrolled, Some("list"));
    stack.add_named(&empty, Some("empty"));

    let search = gtk::SearchEntry::builder()
        .placeholder_text(gettext("Search"))
        .margin_start(12)
        .margin_end(12)
        .margin_bottom(6)
        .build();
    search.connect_stop_search(leave_search);
    let filter = icon_button("ggram-settings-symbolic", &gettext("Filter"));

    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.append(&search);
    content.append(&stack);
    let header = adw::HeaderBar::new();
    header.pack_end(&filter);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&content));

    let log = Rc::new(Log {
        frame: frame.clone(),
        stack,
        empty,
        filter,
        query: RefCell::default(),
        choice: RefCell::default(),
        rows: RefCell::new(rows),
        epoch: Cell::default(),
        from: Cell::new(Some(0)),
        is_loading: Cell::default(),
    });
    connect(&log, &search, &scrolled);
    log.restart();

    let page = adw::NavigationPage::new(&view, &gettext("Recent Actions"));
    // The page is what keeps the log alive.
    let owned = RefCell::new(Some(log));
    page.connect_destroy(move |_| drop(owned.take()));
    frame.push(&page);
}

fn connect(log: &Rc<Log>, search: &gtk::SearchEntry, scrolled: &gtk::ScrolledWindow) {
    let weak = Rc::downgrade(log);
    search.connect_search_changed(with(&weak, |log, search: &gtk::SearchEntry| {
        let query = search.text().trim().to_owned();
        if log.query.replace(query.clone()) != query {
            log.restart();
        }
    }));
    scrolled.connect_edge_reached({
        let weak = weak.clone();
        move |_, edge| {
            if let (Some(log), gtk::PositionType::Bottom) = (weak.upgrade(), edge) {
                log.load();
            }
        }
    });
    log.filter.connect_clicked(with(&weak, |log, _| {
        let weak = Rc::downgrade(log);
        let choice = log.choice.borrow().clone();
        filters::open(&log.frame, &choice, move |choice| {
            if let Some(log) = weak.upgrade() {
                log.choose(choice);
            }
        });
    }));
    log.rows.borrow().view.connect_activate(move |_, position| {
        let Some(log) = weak.upgrade() else { return };
        let row = log.rows.borrow().get(position);
        if let Some(row) = row {
            let id = row.borrow().by;
            log.frame.open_person(id);
        }
    });
}

fn with<W>(log: &Weak<Log>, run: impl Fn(&Rc<Log>, &W) + 'static) -> impl Fn(&W) + 'static {
    let log = log.clone();
    move |widget| {
        if let Some(log) = log.upgrade() {
            run(&log, widget);
        }
    }
}

impl Log {
    fn choose(self: &Rc<Self>, choice: Choice) {
        if *self.choice.borrow() == choice {
            return;
        }
        self.filter
            .set_class_active("accent", !choice.is_everything());
        self.choice.replace(choice);
        self.restart();
    }

    fn restart(self: &Rc<Self>) {
        self.epoch.set(self.epoch.get() + 1);
        self.is_loading.set(false);
        self.rows.borrow_mut().clear();
        let is_nothing = self.choice.borrow().is_nothing();
        self.from.set((!is_nothing).then_some(0));
        self.load();
        self.show_state();
    }

    fn load(self: &Rc<Self>) {
        let Some(from) = self.from.get().filter(|_| !self.is_loading.get()) else {
            return;
        };
        self.is_loading.set(true);
        let epoch = self.epoch.get();
        let request = {
            let choice = self.choice.borrow();
            functions::get_chat_event_log(
                self.frame.group.chat_id,
                self.query.borrow().clone(),
                from,
                PAGE_SIZE,
                choice.filters(),
                choice.admins.clone(),
                client_id(),
            )
        };
        let this = Rc::downgrade(self);
        let frame = self.frame.clone();
        glib::spawn_future_local(async move {
            let events = match call(request).await {
                Ok(ChatEvents::ChatEvents(found)) => found.events,
                Err(error) => {
                    frame.toast(&error.to_string());
                    Vec::new()
                }
            };
            let mut rows = Vec::with_capacity(events.len());
            for event in &events {
                let by = id_of(&event.member_id);
                let known = event::people(&event.action);
                for id in known.into_iter().chain([by]).filter(|id| *id > 0) {
                    know_person(&frame.store, id).await;
                }
                rows.push(Row {
                    by,
                    person: tile(&frame.store, by),
                    time: moment_of(event.date),
                    entry: event::entry_of(&frame, &event.action),
                });
            }
            let Some(log) = this.upgrade().filter(|log| log.epoch.get() == epoch) else {
                return;
            };
            log.is_loading.set(false);
            log.from.set(events.last().map(|event| event.id));
            log.rows.borrow_mut().extend_from_iter(rows);
            log.show_state();
        });
    }

    fn show_state(&self) {
        let is_empty = self.rows.borrow().is_empty();
        let name = match (is_empty, self.is_loading.get()) {
            (true, true) => "loading",
            (true, false) => "empty",
            (false, _) => "list",
        };
        if name == "empty" {
            let is_search =
                !self.query.borrow().is_empty() || !self.choice.borrow().is_everything();
            let (title, text) = if is_search {
                (
                    gettext("No Actions Found"),
                    gettext("No recent actions match your search and filters."),
                )
            } else {
                (
                    gettext("No Recent Actions"),
                    gettext("Nothing notable happened here in the last 48 hours."),
                )
            };
            self.empty.set_title(&title);
            self.empty.set_description(Some(&text));
        }
        self.stack.set_visible_child_name(name);
    }
}

/// The log goes back two days, so the time alone is enough for today.
fn moment_of(unix_time: i32) -> String {
    if format::is_today(unix_time) {
        format::format_time(unix_time)
    } else {
        event::moment(unix_time)
    }
}

struct Row {
    by: i64,
    person: Option<ChatTileData>,
    time: String,
    entry: Entry,
}

struct QuoteBox {
    root: gtk::Box,
    thumbnail: Thumbnail,
    media: Rc<RefCell<Option<Media>>>,
    title: gtk::Label,
    text: gtk::Label,
}

struct RowWidgets {
    avatar: adw::Avatar,
    avatar_file: Rc<Cell<i32>>,
    name: gtk::Label,
    time: gtk::Label,
    text: gtk::Label,
    /// The new text and the old one.
    quotes: [QuoteBox; 2],
}

fn wrapping_label() -> gtk::Label {
    gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .natural_wrap_mode(gtk::NaturalWrapMode::None)
        .build()
}

fn can_open(media: &Media) -> bool {
    media.kind != MediaKind::Sticker
}

impl QuoteBox {
    fn new() -> Self {
        let root = gtk::Box::builder()
            .spacing(8)
            .css_classes(["action-quote"])
            .build();
        let column = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .valign(gtk::Align::Center)
            .hexpand(true)
            .build();
        let thumbnail = Thumbnail::sized(PICTURE);
        thumbnail.root.set_valign(gtk::Align::Start);
        thumbnail.root.set_can_target(true);
        let media: Rc<RefCell<Option<Media>>> = Rc::default();
        let click = gtk::GestureClick::new();
        let shown = media.clone();
        click.connect_released(move |gesture, _, _, _| {
            // Else the row opens the profile of who did it.
            gesture.set_state(gtk::EventSequenceState::Claimed);
            let media = shown.borrow().clone().filter(can_open);
            if let (Some(widget), Some(media)) = (gesture.widget(), media) {
                viewer::present_page(&widget, vec![media], 0);
            }
        });
        thumbnail.root.add_controller(click);
        let title = gtk::Label::builder()
            .xalign(0.0)
            .css_classes(["caption", "dim-label"])
            .build();
        let text = wrapping_label();
        column.append(&title);
        column.append(&text);
        root.append(&thumbnail.root);
        root.append(&column);
        Self {
            root,
            thumbnail,
            media,
            title,
            text,
        }
    }

    fn show(&self, quote: Option<&Quote>) {
        self.root.set_visible(quote.is_some());
        let title = quote.and_then(|quote| quote.title.as_deref());
        self.title.set_visible(title.is_some());
        self.title.set_label(title.unwrap_or_default());
        let text = quote.map_or("", |quote| quote.text.as_str());
        self.text.set_visible(!text.is_empty());
        let text = rich_text::first_lines(&rich_text::plain(text), QUOTE_LINES, QUOTE_CHARS);
        self.text.set_label(&text.text);

        let media = quote.and_then(|quote| quote.media.clone());
        self.thumbnail.set_round(
            media
                .as_ref()
                .is_some_and(|it| it.kind == MediaKind::VideoNote),
        );
        self.thumbnail
            .show(media.as_ref().and_then(|media| media.image.as_ref()));
        let cursor = media.as_ref().filter(|media| can_open(media));
        self.thumbnail
            .root
            .set_cursor_from_name(cursor.map(|_| "pointer"));
        self.media.replace(media);
    }
}

impl RelmListItem for Row {
    type Root = gtk::Box;
    type Widgets = RowWidgets;

    fn setup(_item: &gtk::ListItem) -> (gtk::Box, RowWidgets) {
        let avatar = adw::Avatar::builder()
            .size(AVATAR)
            .show_initials(true)
            .valign(gtk::Align::Start)
            .build();
        let name = gtk::Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(pango::EllipsizeMode::End)
            .css_classes(["heading"])
            .build();
        let time = gtk::Label::builder()
            .css_classes(["caption", "dim-label", "numeric"])
            .build();
        let head = gtk::Box::builder().spacing(12).build();
        head.append(&name);
        head.append(&time);
        let text = wrapping_label();
        let quotes = [QuoteBox::new(), QuoteBox::new()];
        let column = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .hexpand(true)
            .build();
        column.append(&head);
        column.append(&text);
        for quote in &quotes {
            column.append(&quote.root);
        }
        let root = gtk::Box::builder()
            .spacing(12)
            .margin_top(4)
            .margin_bottom(4)
            .build();
        root.append(&avatar);
        root.append(&column);
        let widgets = RowWidgets {
            avatar,
            avatar_file: Rc::default(),
            name,
            time,
            text,
            quotes,
        };
        (root, widgets)
    }

    fn bind(&mut self, widgets: &mut RowWidgets, _root: &mut gtk::Box) {
        let person = self.person.as_ref();
        let name = person.map_or("", |person| person.title.as_str());
        bind_avatar(
            &widgets.avatar,
            &widgets.avatar_file,
            name,
            person.and_then(|person| person.photo.as_ref()),
            person.and_then(|person| person.special),
        );
        widgets.name.set_label(name);
        widgets.time.set_label(&self.time);
        widgets.text.set_label(&self.entry.text);
        for (place, quote) in widgets.quotes.iter().enumerate() {
            quote.show(self.entry.quotes.get(place));
        }
    }
}
