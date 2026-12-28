//! A scrolling grid of emoji, stickers or GIFs in titled sections, with a strip of icons that
//! jump to them. Only the rows in view have widgets, and only sets in view are loaded.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::time::Duration;

use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::{gdk, glib};
use relm4::tokio::sync::oneshot;
use relm4::typed_view::list::{RelmListItem, TypedListView};
use tdlib_rs::types::{Animation, Sticker};

use super::load;
use super::strip::{self, Strip};
use crate::components::custom_emoji;
use crate::components::sticker_view::StickerView;
use crate::features::media;
use crate::features::media::animation::after_layout;
use crate::libs::animation::Format;
use crate::libs::emoji::{Emoji, as_picture};
use crate::libs::turns;

/// More than any panel shows.
const FIRST_ROWS: usize = 24;
/// Rows without their buttons are cheap, but there are hundreds.
const ROWS_PER_FRAME: usize = 32;
/// Rows beyond the edges of the screen that get their buttons before they are seen.
const ROWS_AHEAD: usize = 8;
const WIDTH_SETTLES: Duration = Duration::from_millis(150);

#[derive(Clone, Debug)]
pub enum Item {
    /// The text and the place in the list of all emoji.
    Emoji(String, Option<usize>),
    Sticker(Rc<Sticker>),
    /// A custom emoji known by its id only.
    Custom(i64),
    Gif(Rc<Animation>),
}

impl Item {
    pub fn emoji(index: usize, emoji: &Emoji) -> Self {
        Self::Emoji(emoji.text(), Some(index))
    }

    pub fn sticker(sticker: Sticker) -> Self {
        Self::Sticker(Rc::new(sticker))
    }

    pub fn gif(gif: Animation) -> Self {
        Self::Gif(Rc::new(gif))
    }

    fn key(&self) -> (i64, &str) {
        match self {
            Self::Emoji(text, _) => (0, text),
            Self::Sticker(sticker) => (sticker.sticker.id.into(), ""),
            Self::Custom(id) => (*id, "custom"),
            Self::Gif(gif) => (gif.animation.id.into(), ""),
        }
    }
}

pub enum Icon {
    /// The clock of the recent ones.
    Recent,
    Named(&'static str),
    /// One of the emoji categories, which share a place in the strip.
    Category(&'static str),
    Sticker(Box<Sticker>),
}

pub struct Section {
    /// The sticker set to load the items from while there are none.
    pub id: i64,
    pub title: String,
    pub icon: Icon,
    pub count: usize,
    pub items: Vec<Item>,
}

impl Section {
    fn is_like(&self, other: &Self) -> bool {
        self.id == other.id
            && self.title == other.title
            && self.count == other.count
            // An unloaded set is the same as itself loaded.
            && (self.id != 0 || self.items.iter().map(Item::key).eq(other.items.iter().map(Item::key)))
    }

    /// Takes the same place as `other`. Untitled ones are search results: new ones start over.
    fn has_rows_of(&self, other: &Self, columns: usize) -> bool {
        !self.title.is_empty()
            && self.id == other.id
            && self.title == other.title
            && self.count.div_ceil(columns) == other.count.div_ceil(columns)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Shape {
    pub columns: usize,
    /// The side of an item's button and of the picture in it.
    pub cell: i32,
    pub picture: i32,
    /// The pictures take the room that a wider cell gives them.
    pub grows: bool,
}

impl Shape {
    fn width(self) -> i32 {
        self.columns as i32 * self.cell
    }

    /// As many columns as fit in `width`.
    fn with_columns(self, width: i32) -> Self {
        let columns = (width / self.cell).max(1);
        Self {
            columns: columns as usize,
            ..self
        }
    }

    /// Shares out the rest of `width`.
    fn stretched(self, width: i32) -> Self {
        let cell = (width / self.columns as i32).max(self.cell);
        let picture = if self.grows {
            self.picture + cell - self.cell
        } else {
            self.picture
        };
        Self {
            cell,
            picture,
            ..self
        }
    }
}

type OnItem = Box<dyn Fn(&Item, &gtk::Widget)>;
/// Whether the item is among the recent ones comes with it.
type OnMenu = Box<dyn Fn(&Item, bool, &gtk::Widget)>;

pub struct Board {
    pub root: gtk::Box,
    strip: Rc<Strip>,
    list: RefCell<TypedListView<Row, gtk::NoSelection>>,
    /// Shown in place of an empty grid.
    stack: gtk::Stack,
    inner: Rc<Inner>,
    /// The shape at its smallest width.
    shape: Shape,
    /// The list row that each section starts at.
    starts: RefCell<Vec<u32>>,
    /// Rows that the list gets with the next frames.
    waiting: RefCell<VecDeque<Place>>,
    is_filling: Cell<bool>,
    width_turn: Cell<u32>,
    /// A look at the section in view is on its way.
    is_following: Cell<bool>,
    /// The strip already shows where the list is going.
    is_jumping: Cell<bool>,
}

struct Inner {
    shape: Cell<Shape>,
    sections: RefCell<Vec<Section>>,
    loading: RefCell<HashSet<i64>>,
    /// The rows that have widgets.
    rows: RefCell<HashMap<Place, (gtk::Box, RowWidgets)>>,
    /// The rows in view that show pictures.
    in_view: RefCell<Vec<(Place, RowWidgets)>>,
    /// Rows get their buttons with the next frames.
    is_building: Cell<bool>,
    on_pick: OnItem,
    on_menu: OnMenu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Place {
    Title(usize),
    /// The section and the row in it.
    Items(usize, usize),
}

impl Place {
    fn section(self) -> usize {
        match self {
            Self::Title(section) | Self::Items(section, _) => section,
        }
    }
}

impl Board {
    pub fn new(
        shape: Shape,
        empty: &str,
        on_pick: impl Fn(&Item, &gtk::Widget) + 'static,
        on_menu: impl Fn(&Item, bool, &gtk::Widget) + 'static,
    ) -> Rc<Self> {
        let list = TypedListView::<Row, gtk::NoSelection>::new();
        list.view.add_css_class("picker-list");
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&list.view)
            .build();
        let empty = gtk::Label::builder()
            .label(empty)
            .css_classes(["dim-label"])
            .wrap(true)
            .justify(gtk::Justification::Center)
            .build();
        let stack = gtk::Stack::new();
        stack.add_named(&scroller, Some("list"));
        stack.add_named(&empty, Some("empty"));
        stack.add_named(&gtk::Box::default(), Some("blank"));
        stack.set_visible_child_name("blank");

        let strip = Strip::new();
        let root = gtk::Box::new(gtk::Orientation::Vertical, 4);
        root.append(&strip.root);
        root.append(&stack);
        let this = Rc::new(Self {
            root,
            strip,
            list: RefCell::new(list),
            stack,
            inner: Rc::new(Inner {
                shape: Cell::new(shape),
                sections: RefCell::default(),
                loading: RefCell::default(),
                rows: RefCell::default(),
                in_view: RefCell::default(),
                is_building: Cell::default(),
                on_pick: Box::new(on_pick),
                on_menu: Box::new(on_menu),
            }),
            shape,
            starts: RefCell::default(),
            waiting: RefCell::default(),
            is_filling: Cell::default(),
            width_turn: Cell::default(),
            is_following: Cell::default(),
            is_jumping: Cell::default(),
        });
        let board = Rc::downgrade(&this);
        scroller.vadjustment().connect_value_changed(move |_| {
            if let Some(board) = board.upgrade() {
                board.follow_scroll();
            }
        });
        this
    }

    /// For a board with a few sections that all show at once.
    pub fn hide_strip(&self) {
        self.strip.root.set_visible(false);
    }

    /// Keeps the scroll position unless the rows change.
    pub fn set(self: &Rc<Self>, sections: Vec<Section>) {
        let has_items = sections.iter().any(|section| section.count > 0);
        self.stack
            .set_visible_child_name(if has_items { "list" } else { "empty" });
        let columns = self.inner.shape.get().columns;
        let has_same_rows = {
            let old = self.inner.sections.borrow();
            let mut pairs = old.iter().zip(&sections);
            old.len() == sections.len()
                && pairs.all(|(old, new)| old.is_like(new) || old.has_rows_of(new, columns))
        };
        if has_same_rows {
            for (index, section) in sections.into_iter().enumerate() {
                self.inner.renew(index, section);
            }
            return;
        }

        let board = Rc::downgrade(self);
        self.strip.fill(&sections, move |index| {
            if let Some(board) = board.upgrade() {
                board.jump_to(index);
            }
        });
        // The old rows go before the sections that they show.
        self.list.borrow_mut().clear();
        self.inner.sections.replace(sections);
        self.fill();
        self.follow_scroll();
    }

    fn fill(self: &Rc<Self>) {
        let mut rows = VecDeque::new();
        let mut starts = Vec::new();
        for (index, section) in self.inner.sections.borrow().iter().enumerate() {
            starts.push(rows.len() as u32);
            if !section.title.is_empty() {
                rows.push_back(Place::Title(index));
            }
            let count = section.count.div_ceil(self.inner.shape.get().columns);
            rows.extend((0..count).map(|row| Place::Items(index, row)));
        }
        self.starts.replace(starts);
        self.waiting.replace(rows);
        self.append(FIRST_ROWS);
        if self.waiting.borrow().is_empty() || self.is_filling.replace(true) {
            return;
        }

        let board = Rc::downgrade(self);
        let view = self.list.borrow().view.clone();
        view.add_tick_callback(move |_, _| {
            let Some(board) = board.upgrade() else {
                return glib::ControlFlow::Break;
            };
            board.append(ROWS_PER_FRAME);
            let is_done = board.waiting.borrow().is_empty();
            board.is_filling.set(!is_done);
            if is_done {
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            }
        });
    }

    fn append(&self, count: usize) {
        let next: Vec<Place> = {
            let mut waiting = self.waiting.borrow_mut();
            let count = count.min(waiting.len());
            waiting.drain(..count).collect()
        };
        let rows = next.into_iter().map(|place| Row {
            place,
            board: self.inner.clone(),
        });
        self.list.borrow_mut().extend_from_iter(rows);
    }

    /// Fits the columns at once and the size of the items, which are drawn anew for it, when
    /// the width stays.
    pub fn set_width(self: &Rc<Self>, width: i32) {
        let shape = self.shape.with_columns(width);
        let old = self.inner.shape.get();
        let is_too_wide = old.width() > shape.width().max(width);
        if old.columns != shape.columns || is_too_wide {
            self.set_shape(shape);
        }

        let turn = self.width_turn.get().wrapping_add(1);
        self.width_turn.set(turn);
        let this = self.clone();
        glib::timeout_add_local_once(WIDTH_SETTLES, move || {
            if this.width_turn.get() == turn {
                this.set_shape(shape.stretched(width));
            }
        });
    }

    /// The same at once, for a width that is known before anything is drawn.
    pub fn fit(self: &Rc<Self>, width: i32) {
        self.set_shape(self.shape.with_columns(width).stretched(width));
    }

    fn set_shape(self: &Rc<Self>, shape: Shape) {
        if self.inner.shape.replace(shape) == shape {
            return;
        }
        let section = self.strip.active();
        self.list.borrow_mut().clear();
        self.fill();
        if let Some(section) = section.filter(|section| *section > 0) {
            self.jump_to(section);
        }
    }

    pub fn has_sections(&self) -> bool {
        self.inner.sections.borrow().len() > 1
    }

    /// The section at the top of the view.
    pub fn active(&self) -> Option<usize> {
        self.strip.active()
    }

    /// Marks the section in view in the strip, once the rows have their places.
    fn follow_scroll(self: &Rc<Self>) {
        if self.is_following.replace(true) {
            return;
        }
        let this = self.clone();
        let view = self.list.borrow().view.clone();
        glib::spawn_future_local(async move {
            next_frame(&view).await;
            this.is_following.set(false);
            if !this.is_jumping.get()
                && this.has_sections()
                && let Some(section) = this.section_at_top()
            {
                this.strip.set_active(section);
            }
        });
    }

    fn section_at_top(&self) -> Option<usize> {
        let view = self.list.borrow().view.clone();
        let mut widget = view.pick(
            8.0,
            8.0,
            gtk::PickFlags::INSENSITIVE | gtk::PickFlags::NON_TARGETABLE,
        );
        while let Some(root) = widget {
            let rows = self.inner.rows.borrow();
            if let Some(place) = rows
                .iter()
                .find_map(|(place, row)| (row.0 == root).then_some(place))
            {
                return Some(place.section());
            }
            widget = root.parent();
        }
        None
    }

    /// The list only brings a row into view, so the rest of the way to the top is scrolled by
    /// hand once the row has its place.
    fn jump_to(self: &Rc<Self>, section: usize) {
        self.append(usize::MAX);
        let row = self.starts.borrow()[section];
        self.strip.set_active(section);
        self.is_jumping.set(true);
        let view = self.list.borrow().view.clone();
        view.scroll_to(row, gtk::ListScrollFlags::NONE, None);
        let this = self.clone();
        glib::spawn_future_local(async move {
            after_layout().await;
            let title = this
                .inner
                .rows
                .borrow()
                .get(&Place::Title(section))
                .cloned();
            if let Some(bounds) = title.and_then(|(title, _)| title.compute_bounds(&view))
                && let Some(adjustment) = view.vadjustment()
            {
                adjustment.set_value(adjustment.value() + f64::from(bounds.y()));
            }
            next_frame(&view).await;
            this.is_jumping.set(false);
        });
    }
}

impl Inner {
    /// Changes the items of a section whose rows stay.
    fn renew(self: &Rc<Self>, index: usize, section: Section) {
        {
            let mut sections = self.sections.borrow_mut();
            if sections[index].is_like(&section) {
                return;
            }
            sections[index] = section;
        }
        let rows = self.rows.borrow();
        let changed = rows
            .iter()
            .filter(|(place, _)| matches!(place, Place::Items(section, _) if *section == index));
        for (place, (root, widgets)) in changed {
            self.leave(widgets);
            if !self.has_pictures(*place) {
                self.show_items(*place, widgets);
            } else if root.is_mapped() {
                self.enter(*place, widgets);
            }
        }
    }

    /// Loads the items of a set once a row of it comes into view.
    fn load(self: &Rc<Self>, index: usize) {
        let id = {
            let sections = self.sections.borrow();
            let Some(section) = sections.get(index) else {
                return;
            };
            if section.id == 0 || !section.items.is_empty() {
                return;
            }
            section.id
        };
        if !self.loading.borrow_mut().insert(id) {
            return;
        }

        let this = self.clone();
        glib::spawn_future_local(async move {
            let set = load::set(id).await;
            this.loading.borrow_mut().remove(&id);
            let Ok(set) = set else {
                return;
            };
            let index = {
                let mut sections = this.sections.borrow_mut();
                let Some(index) = sections.iter().position(|section| section.id == id) else {
                    return;
                };
                sections[index].items = set.stickers.into_iter().map(Item::sticker).collect();
                index
            };
            for (place, widgets) in this.in_view.borrow().iter() {
                if matches!(place, Place::Items(section, _) if *section == index) {
                    this.show_items(*place, widgets);
                }
            }
        });
    }

    fn show_items(&self, place: Place, widgets: &RowWidgets) {
        let Place::Items(index, row) = place else {
            return;
        };
        let sections = self.sections.borrow();
        let items = sections
            .get(index)
            .map_or(&[][..], |section| &section.items);
        let is_recent = sections
            .get(index)
            .is_some_and(|section| matches!(section.icon, Icon::Recent));
        let first = row * self.shape.get().columns;
        for (column, slot) in widgets.slots.borrow().iter().enumerate() {
            slot.show(items.get(first + column), self.shape.get().picture);
            slot.is_recent.set(is_recent);
        }
    }
}

impl Inner {
    /// A list keeps about 200 rows ready. Buttons for all of them would take seconds, so only
    /// the rows on the screen and close to it get theirs. They keep them once they have them.
    fn build_soon(self: &Rc<Self>, root: &gtk::Box) {
        let list = root.parent().and_then(|row| row.parent());
        let Some(list) = list.filter(|_| !self.is_building.get()) else {
            return;
        };
        self.is_building.set(true);
        let this = self.clone();
        list.add_tick_callback(move |list, _| {
            let has_more = list.is_mapped() && this.build_next(list);
            this.is_building.set(has_more);
            if has_more {
                glib::ControlFlow::Continue
            } else {
                glib::ControlFlow::Break
            }
        });
    }

    /// Everything on the screen at once, the rest a row per frame. Returns whether some are
    /// left.
    fn build_next(self: &Rc<Self>, list: &gtk::Widget) -> bool {
        let distances = turns::rows_from_screen(list);
        let mut bare: Vec<(usize, Place, RowWidgets)> = self
            .rows
            .borrow()
            .iter()
            .filter(|(place, (_, row))| {
                matches!(place, Place::Items(..)) && row.slots.borrow().is_empty()
            })
            .filter_map(|(place, (root, row))| {
                let distance = *distances.get(&root.parent()?)?;
                (distance <= ROWS_AHEAD).then(|| (distance, *place, row.clone()))
            })
            .collect();
        bare.sort_unstable_by_key(|(distance, ..)| *distance);
        let shown = bare.iter().take_while(|(distance, ..)| *distance == 0);
        let count = shown.count().max(1).min(bare.len());
        for (_, place, row) in bare.drain(..count) {
            self.build(place, &row);
        }
        !bare.is_empty()
    }

    fn build(self: &Rc<Self>, place: Place, row: &RowWidgets) {
        let shape = self.shape.get();
        let slots: Vec<Slot> = (0..shape.columns)
            .map(|_| Slot::new(shape.cell, self))
            .collect();
        for slot in &slots {
            row.items.append(&slot.button);
        }
        row.slots.replace(slots);
        let is_in_view = |(_, other): &(Place, RowWidgets)| other.title == row.title;
        if !self.has_pictures(place) || self.in_view.borrow().iter().any(is_in_view) {
            self.show_items(place, row);
        }
    }

    fn has_pictures(&self, place: Place) -> bool {
        let Place::Items(index, _) = place else {
            return false;
        };
        let sections = self.sections.borrow();
        let is_text = |section: &Section| {
            let mut items = section.items.iter();
            !section.items.is_empty() && items.all(|item| matches!(item, Item::Emoji(..)))
        };
        !sections.get(index).is_some_and(is_text)
    }

    /// The list keeps many more rows than it shows: pictures wait until their row is in view.
    fn enter(self: &Rc<Self>, place: Place, widgets: &RowWidgets) {
        let is_known = |(_, row): &(Place, RowWidgets)| row.title == widgets.title;
        if self.in_view.borrow().iter().any(is_known) {
            return;
        }
        self.in_view.borrow_mut().push((place, widgets.clone()));
        self.show_items(place, widgets);
        if let Place::Items(index, _) = place {
            self.load(index);
        }
    }

    fn leave(&self, widgets: &RowWidgets) {
        self.in_view
            .borrow_mut()
            .retain(|(_, row)| row.title != widgets.title);
        for slot in widgets.slots.borrow().iter() {
            slot.show(None, 0);
        }
    }
}

impl Icon {
    pub fn widget(&self) -> gtk::Widget {
        let named = |name: &str| gtk::Image::builder().icon_name(name).pixel_size(18).build();
        match self {
            Self::Recent => named("ggram-clock-symbolic").upcast(),
            Self::Named(name) => named(name).upcast(),
            Self::Category(text) => gtk::Label::new(Some(text)).upcast(),
            Self::Sticker(sticker) => {
                let mut media = media::sticker_media(sticker, strip::ICON);
                // Dozens of them move at once otherwise.
                if media.image.is_some() {
                    media.motion = None;
                }
                let view = StickerView::new();
                view.show(&media, media.size);
                let root = view.root.clone();
                // The view holds the picture's downloads; it goes with the button.
                root.connect_destroy(move |_| view.clear());
                root.upcast()
            }
        }
    }
}

pub struct Row {
    place: Place,
    board: Rc<Inner>,
}

type Shown = (Place, Rc<Inner>);

#[derive(Clone)]
pub struct RowWidgets {
    title: gtk::Label,
    items: gtk::Box,
    slots: Rc<RefCell<Vec<Slot>>>,
    /// What the slots were made for.
    shape: Rc<Cell<Option<Shape>>>,
    shown: Rc<RefCell<Option<Shown>>>,
}

impl RelmListItem for Row {
    type Root = gtk::Box;
    type Widgets = RowWidgets;

    fn setup(item: &gtk::ListItem) -> (gtk::Box, RowWidgets) {
        item.set_activatable(false);
        item.set_focusable(false);
        let title = gtk::Label::builder()
            .css_classes(["picker-title"])
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        // The rest of the row goes to both sides alike. The scrollbar lies over the items.
        let items = gtk::Box::builder().halign(gtk::Align::Center).build();
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.append(&title);
        root.append(&items);
        let widgets = RowWidgets {
            title,
            items,
            slots: Rc::default(),
            shape: Rc::default(),
            shown: Rc::default(),
        };
        let row = widgets.clone();
        root.connect_map(move |root| {
            if let Some((_, board)) = &*row.shown.borrow() {
                board.build_soon(root);
            }
            enter_later(root, &row);
        });
        let row = widgets.clone();
        root.connect_unmap(move |_| {
            if let Some((place, board)) = &*row.shown.borrow()
                && board.has_pictures(*place)
            {
                board.leave(&row);
            }
        });
        (root, widgets)
    }

    fn bind(&mut self, widgets: &mut RowWidgets, root: &mut gtk::Box) {
        let is_title = matches!(self.place, Place::Title(_));
        widgets.title.set_visible(is_title);
        widgets.items.set_visible(!is_title);
        match self.place {
            Place::Title(index) => {
                let sections = self.board.sections.borrow();
                let title = sections.get(index).map_or("", |section| &section.title);
                widgets.title.set_label(title);
            }
            Place::Items(..) => {
                let shape = self.board.shape.get();
                if widgets.shape.replace(Some(shape)) != Some(shape) {
                    for slot in widgets.slots.take() {
                        widgets.items.remove(&slot.button);
                    }
                    // The place of the buttons that come later.
                    widgets.items.set_height_request(shape.cell);
                }
                if !self.board.has_pictures(self.place) {
                    self.board.show_items(self.place, widgets);
                }
            }
        }
        let row = (root.clone(), widgets.clone());
        self.board.rows.borrow_mut().insert(self.place, row);
        widgets
            .shown
            .replace(Some((self.place, self.board.clone())));
        if root.is_mapped() {
            self.board.build_soon(root);
            enter_later(root, widgets);
        }
    }

    fn unbind(&mut self, widgets: &mut RowWidgets, root: &mut gtk::Box) {
        self.board.rows.borrow_mut().retain(|_, row| row.0 != *root);
        self.board.leave(widgets);
        widgets.shown.take();
    }
}

/// Once the rows have the places that a scroll gave them.
async fn next_frame(view: &gtk::ListView) {
    let (sender, receiver) = oneshot::channel();
    let sender = Cell::new(Some(sender));
    view.add_tick_callback(move |_, _| {
        if let Some(sender) = sender.take() {
            let _ = sender.send(());
        }
        glib::ControlFlow::Break
    });
    let _ = receiver.await;
    after_layout().await;
}

fn enter_later(root: &gtk::Box, row: &RowWidgets) {
    let (row, root) = (row.clone(), root.clone());
    glib::spawn_future_local(async move {
        after_layout().await;
        let shown = row.shown.borrow().clone();
        if let Some((place, board)) = shown.filter(|_| root.is_mapped())
            && board.has_pictures(place)
        {
            board.enter(place, &row);
        }
    });
}

struct Slot {
    button: gtk::Button,
    label: gtk::Label,
    view: StickerView,
    item: Rc<RefCell<Option<Item>>>,
    is_picture: Cell<bool>,
    is_recent: Rc<Cell<bool>>,
    /// Keeps the picture from making its button wider than the others.
    frame: gtk::Overlay,
}

impl Slot {
    fn new(side: i32, board: &Rc<Inner>) -> Self {
        let label = gtk::Label::new(None);
        let button = gtk::Button::builder()
            .css_classes(["flat", "picker-item"])
            .width_request(side)
            .height_request(side)
            .child(&label)
            .build();
        let item: Rc<RefCell<Option<Item>>> = Rc::default();

        let (shown, weak) = (item.clone(), Rc::downgrade(board));
        button.connect_clicked(move |button| {
            let item = shown.borrow().clone();
            if let (Some(item), Some(board)) = (item, weak.upgrade()) {
                (board.on_pick)(&item, button.upcast_ref());
            }
        });
        let menu = gtk::GestureClick::builder()
            .button(gdk::BUTTON_SECONDARY)
            .build();
        let is_recent: Rc<Cell<bool>> = Rc::default();
        let (shown, weak, recent) = (item.clone(), Rc::downgrade(board), is_recent.clone());
        menu.connect_pressed(move |gesture, _, _, _| {
            let item = shown.borrow().clone();
            if let (Some(item), Some(board), Some(button)) =
                (item, weak.upgrade(), gesture.widget())
            {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                (board.on_menu)(&item, recent.get(), &button);
            }
        });
        button.add_controller(menu);

        let view = StickerView::new();
        let frame = gtk::Overlay::new();
        frame.add_overlay(&view.root);
        Self {
            button,
            label,
            view,
            item,
            is_picture: Cell::default(),
            is_recent,
            frame,
        }
    }

    fn show(&self, item: Option<&Item>, side: i32) {
        self.item.replace(item.cloned());
        // Not `visible`: the others keep their places.
        self.button
            .set_opacity(if item.is_some() { 1.0 } else { 0.0 });
        self.button.set_sensitive(item.is_some());
        self.view.clear();

        let is_picture = matches!(
            item,
            Some(Item::Sticker(_) | Item::Custom(_) | Item::Gif(_))
        );
        if item.is_some() && is_picture != self.is_picture.replace(is_picture) {
            let child: &gtk::Widget = if is_picture {
                self.frame.upcast_ref()
            } else {
                self.label.upcast_ref()
            };
            self.button.set_child(Some(child));
        }
        let name = match item {
            None => return,
            Some(Item::Emoji(text, _)) => {
                self.label.set_label(&as_picture(text));
                text
            }
            Some(Item::Sticker(sticker)) => {
                self.view.show_sticker(sticker, side, None);
                &sticker.emoji
            }
            Some(Item::Custom(id)) => {
                let (view, shown, id) = (self.view.clone(), self.item.clone(), *id);
                custom_emoji::find(id, move |sticker| {
                    if matches!(&*shown.borrow(), Some(Item::Custom(other)) if *other == id) {
                        view.show_sticker(sticker, side, None);
                    }
                });
                ""
            }
            Some(Item::Gif(gif)) => {
                let mut media = media::animation_media(gif);
                media.motion = Some(Format::Mp4);
                self.view.show(&media, (side, side));
                &gif.file_name
            }
        };
        self.button
            .update_property(&[gtk::accessible::Property::Label(name)]);
    }
}
