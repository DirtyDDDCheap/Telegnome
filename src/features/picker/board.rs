//! A scrolling grid of emoji, stickers or GIFs in titled sections, with a strip of icons that
//! jump to them. Only the rows in view have widgets, and only sets in view are loaded.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::{gdk, glib};
use relm4::typed_view::list::{RelmListItem, TypedListView};
use tdlib_rs::types::{Animation, Sticker};

use super::load;
use crate::components::custom_emoji;
use crate::components::sticker_view::StickerView;
use crate::features::media;
use crate::features::media::animation::after_layout;
use crate::libs::animation::Format;
use crate::libs::emoji::Emoji;

const STRIP_ICON: i32 = 24;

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
    Named(&'static str),
    Text(&'static str),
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
}

#[derive(Clone, Copy)]
pub struct Shape {
    pub columns: usize,
    /// The side of an item's button and of the picture in it.
    pub cell: i32,
    pub picture: i32,
}

type OnItem = Box<dyn Fn(&Item, &gtk::Widget)>;

pub struct Board {
    pub root: gtk::Box,
    strip: gtk::Box,
    list: RefCell<TypedListView<Row, gtk::NoSelection>>,
    /// Shown in place of an empty grid.
    stack: gtk::Stack,
    inner: Rc<Inner>,
}

struct Inner {
    shape: Shape,
    sections: RefCell<Vec<Section>>,
    loading: RefCell<HashSet<i64>>,
    /// The rows of the titles that have widgets, by section.
    titles: RefCell<HashMap<usize, gtk::Box>>,
    /// The rows in view that show pictures.
    in_view: RefCell<Vec<(Place, RowWidgets)>>,
    on_pick: OnItem,
    on_menu: OnItem,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    Title(usize),
    /// The section and the row in it.
    Items(usize, usize),
}

impl Board {
    pub fn new(
        shape: Shape,
        empty: &str,
        on_pick: impl Fn(&Item, &gtk::Widget) + 'static,
        on_menu: impl Fn(&Item, &gtk::Widget) + 'static,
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

        let strip = gtk::Box::builder().spacing(2).build();
        let strip_scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::External)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .child(&strip)
            .css_classes(["picker-strip"])
            .build();
        scroll_sideways(&strip_scroller);
        strip
            .bind_property("visible", &strip_scroller, "visible")
            .sync_create()
            .build();

        let root = gtk::Box::new(gtk::Orientation::Vertical, 4);
        root.append(&strip_scroller);
        root.append(&stack);
        Rc::new(Self {
            root,
            strip,
            list: RefCell::new(list),
            stack,
            inner: Rc::new(Inner {
                shape,
                sections: RefCell::default(),
                loading: RefCell::default(),
                titles: RefCell::default(),
                in_view: RefCell::default(),
                on_pick: Box::new(on_pick),
                on_menu: Box::new(on_menu),
            }),
        })
    }

    /// Keeps the scroll position when nothing changed.
    pub fn set(self: &Rc<Self>, sections: Vec<Section>) {
        let is_same = {
            let old = self.inner.sections.borrow();
            old.len() == sections.len() && old.iter().zip(&sections).all(|(a, b)| a.is_like(b))
        };
        let has_items = sections.iter().any(|section| section.count > 0);
        self.stack
            .set_visible_child_name(if has_items { "list" } else { "empty" });
        if is_same {
            return;
        }

        let mut rows = Vec::new();
        let mut starts = Vec::new();
        for (index, section) in sections.iter().enumerate() {
            starts.push(rows.len() as u32);
            if !section.title.is_empty() {
                rows.push(Place::Title(index));
            }
            let count = section.count.div_ceil(self.inner.shape.columns);
            rows.extend((0..count).map(|row| Place::Items(index, row)));
        }
        self.fill_strip(&sections, &starts);

        let mut list = self.list.borrow_mut();
        list.clear();
        self.inner.sections.replace(sections);
        list.extend_from_iter(rows.into_iter().map(|place| Row {
            place,
            board: self.inner.clone(),
        }));
    }

    fn fill_strip(self: &Rc<Self>, sections: &[Section], starts: &[u32]) {
        while let Some(child) = self.strip.first_child() {
            self.strip.remove(&child);
        }
        self.strip.set_visible(sections.len() > 1);
        if sections.len() < 2 {
            return;
        }
        for (index, (section, &start)) in sections.iter().zip(starts).enumerate() {
            let button = gtk::Button::builder()
                .css_classes(["flat", "picker-tab"])
                .tooltip_text(&section.title)
                .child(&section.icon.widget())
                .build();
            button.update_property(&[gtk::accessible::Property::Label(&section.title)]);
            let board = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(board) = board.upgrade() {
                    board.jump_to(index, start);
                }
            });
            self.strip.append(&button);
        }
    }

    /// The list only brings a row into view, so the rest of the way to the top is scrolled by
    /// hand once the row has its place.
    fn jump_to(&self, section: usize, row: u32) {
        let view = self.list.borrow().view.clone();
        view.scroll_to(row, gtk::ListScrollFlags::NONE, None);
        let inner = self.inner.clone();
        glib::spawn_future_local(async move {
            after_layout().await;
            let title = inner.titles.borrow().get(&section).cloned();
            if let Some(bounds) = title.and_then(|title| title.compute_bounds(&view))
                && let Some(adjustment) = view.vadjustment()
            {
                adjustment.set_value(adjustment.value() + f64::from(bounds.y()));
            }
        });
    }
}

impl Inner {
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
        let first = row * self.shape.columns;
        for (column, slot) in widgets.slots.borrow().iter().enumerate() {
            slot.show(items.get(first + column), self.shape.picture);
        }
    }
}

impl Inner {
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
    fn widget(&self) -> gtk::Widget {
        match self {
            Self::Named(name) => gtk::Image::builder()
                .icon_name(*name)
                .pixel_size(18)
                .build()
                .upcast(),
            Self::Text(text) => gtk::Label::new(Some(text)).upcast(),
            Self::Sticker(sticker) => {
                let mut media = media::sticker_media(sticker, STRIP_ICON);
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
        let items = gtk::Box::default();
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.append(&title);
        root.append(&items);
        let widgets = RowWidgets {
            title,
            items,
            slots: Rc::default(),
            shown: Rc::default(),
        };
        let row = widgets.clone();
        root.connect_map(move |root| enter_later(root, &row));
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
                self.board.titles.borrow_mut().insert(index, root.clone());
            }
            Place::Items(..) => {
                if widgets.slots.borrow().is_empty() {
                    let shape = self.board.shape;
                    let slots = (0..shape.columns).map(|_| Slot::new(shape.cell, &self.board));
                    widgets.slots.replace(slots.collect());
                    for slot in widgets.slots.borrow().iter() {
                        widgets.items.append(&slot.button);
                    }
                }
                if !self.board.has_pictures(self.place) {
                    self.board.show_items(self.place, widgets);
                }
            }
        }
        widgets
            .shown
            .replace(Some((self.place, self.board.clone())));
        if root.is_mapped() {
            enter_later(root, widgets);
        }
    }

    fn unbind(&mut self, widgets: &mut RowWidgets, root: &mut gtk::Box) {
        self.board.titles.borrow_mut().retain(|_, row| row != root);
        self.board.leave(widgets);
        widgets.shown.take();
    }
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
        let (shown, weak) = (item.clone(), Rc::downgrade(board));
        menu.connect_pressed(move |gesture, _, _, _| {
            let item = shown.borrow().clone();
            if let (Some(item), Some(board), Some(button)) =
                (item, weak.upgrade(), gesture.widget())
            {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                (board.on_menu)(&item, &button);
            }
        });
        button.add_controller(menu);

        Self {
            button,
            label,
            view: StickerView::new(),
            item,
            is_picture: Cell::default(),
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
                self.view.root.upcast_ref()
            } else {
                self.label.upcast_ref()
            };
            self.button.set_child(Some(child));
        }
        let name = match item {
            None => return,
            Some(Item::Emoji(text, _)) => {
                self.label.set_label(text);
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

/// The wheel moves the strip, which has no scrollbar.
fn scroll_sideways(scroller: &gtk::ScrolledWindow) {
    let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    wheel.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = scroller.downgrade();
    wheel.connect_scroll(move |_, _, dy| {
        let Some(scroller) = weak.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let adjustment = scroller.hadjustment();
        adjustment.set_value(adjustment.value() + dy * f64::from(STRIP_ICON) * 2.0);
        glib::Propagation::Stop
    });
    scroller.add_controller(wheel);
}
