//! The icons above a board that jump to its sections. The emoji categories share an oval,
//! open while one of them is shown and otherwise as small as one icon.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::adw::prelude::*;
use relm4::gtk::glib;
use relm4::{adw, gtk};

use super::board::{Icon, Section};
use crate::features::media::animation::after_layout;

pub const ICON: i32 = 24;
const TAB: i32 = 32;
const OPENING_MS: u32 = 200;

pub struct Strip {
    pub root: gtk::ScrolledWindow,
    tabs: gtk::Box,
    buttons: RefCell<Vec<gtk::Button>>,
    categories: RefCell<Option<Categories>>,
    active: Cell<Option<usize>>,
}

struct Categories {
    root: gtk::ScrolledWindow,
    tabs: gtk::Box,
    opening: adw::TimedAnimation,
    is_open: Cell<bool>,
}

impl Strip {
    pub fn new() -> Rc<Self> {
        let tabs = gtk::Box::builder().spacing(2).build();
        let root = scroller(&tabs);
        root.set_visible(false);
        scroll_by_wheel(&root);
        Rc::new(Self {
            root,
            tabs,
            buttons: RefCell::default(),
            categories: RefCell::default(),
            active: Cell::default(),
        })
    }

    pub fn active(&self) -> Option<usize> {
        self.active.get()
    }

    pub fn fill(self: &Rc<Self>, sections: &[Section], on_click: impl Fn(usize) + 'static) {
        while let Some(child) = self.tabs.first_child() {
            self.tabs.remove(&child);
        }
        self.buttons.take();
        self.categories.take();
        self.active.take();
        self.root.set_visible(sections.len() > 1);
        if sections.len() < 2 {
            return;
        }

        let on_click = Rc::new(on_click);
        for (index, section) in sections.iter().enumerate() {
            let button = gtk::Button::builder()
                .css_classes(["flat", "picker-tab"])
                .tooltip_text(&section.title)
                .child(&section.icon.widget())
                .build();
            button.update_property(&[gtk::accessible::Property::Label(&section.title)]);
            let on_click = on_click.clone();
            button.connect_clicked(move |_| on_click(index));
            if matches!(section.icon, Icon::Category(_)) {
                self.add_category(&button);
            } else {
                self.tabs.append(&button);
            }
            self.buttons.borrow_mut().push(button);
        }
    }

    fn add_category(self: &Rc<Self>, button: &gtk::Button) {
        let mut categories = self.categories.borrow_mut();
        let is_first = categories.is_none();
        let categories = categories.get_or_insert_with(|| {
            let categories = Categories::new();
            self.tabs.append(&categories.root);
            // The tabs behind the oval have moved.
            let this = Rc::downgrade(self);
            categories.opening.connect_done(move |_| {
                if let Some(this) = this.upgrade() {
                    this.reveal();
                }
            });
            categories
        });
        button.set_visible(is_first);
        categories.tabs.append(button);
    }

    pub fn set_active(self: &Rc<Self>, index: usize) {
        if self.active.replace(Some(index)) == Some(index) {
            return;
        }
        for (other, button) in self.buttons.borrow().iter().enumerate() {
            if other == index {
                button.add_css_class("selected");
            } else {
                button.remove_css_class("selected");
            }
        }
        if let Some(categories) = &*self.categories.borrow()
            && let Some(button) = self.buttons.borrow().get(index)
        {
            categories.set_open(categories.has(button));
        }
        let this = self.clone();
        glib::spawn_future_local(async move {
            after_layout().await;
            this.reveal();
        });
    }

    fn reveal(&self) {
        let buttons = self.buttons.borrow();
        let Some(button) = self.active.get().and_then(|index| buttons.get(index)) else {
            return;
        };
        match &*self.categories.borrow() {
            Some(categories) if categories.has(button) => {
                scroll_to(&self.root, &self.tabs, categories.root.upcast_ref());
            }
            _ => scroll_to(&self.root, &self.tabs, button.upcast_ref()),
        }
    }
}

impl Categories {
    fn new() -> Self {
        let tabs = gtk::Box::default();
        let root = scroller(&tabs);
        root.add_css_class("picker-categories");
        root.set_overflow(gtk::Overflow::Hidden);
        root.set_width_request(TAB);
        let target = adw::PropertyAnimationTarget::new(&root, "width-request");
        let opening = adw::TimedAnimation::builder()
            .widget(&root)
            .duration(OPENING_MS)
            .target(&target)
            .build();
        Self {
            root,
            tabs,
            opening,
            is_open: Cell::default(),
        }
    }

    fn has(&self, button: &gtk::Button) -> bool {
        button.parent().as_ref() == Some(self.tabs.upcast_ref())
    }

    fn set_open(&self, is_open: bool) {
        if self.is_open.replace(is_open) == is_open {
            return;
        }
        // Hidden, not only cut off: the keyboard would still reach them.
        let mut width = TAB;
        let mut button = self
            .tabs
            .first_child()
            .and_then(|first| first.next_sibling());
        while let Some(other) = button {
            other.set_visible(is_open);
            width += if is_open { TAB } else { 0 };
            button = other.next_sibling();
        }
        self.opening
            .set_value_from(f64::from(self.root.width_request()));
        self.opening.set_value_to(f64::from(width));
        self.opening.play();
    }
}

fn scroll_to(scroller: &gtk::ScrolledWindow, tabs: &gtk::Box, tab: &gtk::Widget) {
    if let Some(bounds) = tab.compute_bounds(tabs) {
        let (start, end) = (bounds.x(), bounds.x() + bounds.width());
        scroller
            .hadjustment()
            .clamp_page(f64::from(start), f64::from(end));
    }
}

fn scroller(tabs: &gtk::Box) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::External)
        .vscrollbar_policy(gtk::PolicyType::Never)
        .child(tabs)
        .build()
}

/// The icons have no scrollbar.
pub fn scroll_by_wheel(scroller: &gtk::ScrolledWindow) {
    let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    // Before the oval, which doesn't scroll itself.
    wheel.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = scroller.downgrade();
    wheel.connect_scroll(move |_, _, dy| {
        let Some(scroller) = weak.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let adjustment = scroller.hadjustment();
        adjustment.set_value(adjustment.value() + dy * f64::from(ICON) * 2.0);
        glib::Propagation::Stop
    });
    scroller.add_controller(wheel);
}
