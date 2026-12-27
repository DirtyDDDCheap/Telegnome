//! The messages picked in selection mode. Rows read it when they are bound and on
//! [`PICK_ACTION`]: replacing them would cost the list its place.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk;

use crate::components::widgets::animations_enabled;

/// Shows whether the message is picked now.
pub const PICK_ACTION: &str = "row.pick";
/// What the circle needs at the right edge.
const SPACE: i32 = 36;
const SLIDE_MS: u32 = 200;

thread_local! {
    /// `None` outside selection mode. One chat at a time has a selection.
    static PICKED: RefCell<Option<HashSet<i64>>> = const { RefCell::new(None) };
}

/// What a press picks: a message, with its whole album, or one picture of the album.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    pub message_id: i64,
    pub is_picture: bool,
}

pub fn set(picked: Option<HashSet<i64>>) {
    PICKED.set(picked);
}

pub fn is_on() -> bool {
    PICKED.with_borrow(Option::is_some)
}

pub fn is_picked(message_id: i64) -> bool {
    PICKED.with_borrow(|picked| picked.as_ref().is_some_and(|ids| ids.contains(&message_id)))
}

/// The circle at the right edge of a row, for which the message makes room.
#[derive(Clone)]
pub struct PickMark {
    line: gtk::Overlay,
    row: gtk::Box,
    /// Made for the first selection.
    check: Rc<OnceCell<gtk::Image>>,
    /// The row's message, or all of its album.
    message_ids: Rc<RefCell<Vec<i64>>>,
    /// The row's end margin outside selection mode.
    margin: Rc<Cell<i32>>,
    /// A message with enough free space beside it stays where it is.
    has_space: Rc<Cell<bool>>,
    /// From 0, hidden, to 1.
    shown: Rc<Cell<f64>>,
    slide: Rc<RefCell<Option<adw::TimedAnimation>>>,
}

impl PickMark {
    pub fn new(line: &gtk::Overlay, row: &gtk::Box) -> Self {
        Self {
            line: line.clone(),
            row: row.clone(),
            check: Rc::default(),
            message_ids: Rc::default(),
            margin: Rc::default(),
            has_space: Rc::default(),
            shown: Rc::default(),
            slide: Rc::default(),
        }
    }

    pub fn bind(&self, message_ids: Vec<i64>, margin: i32) {
        self.message_ids.replace(message_ids);
        self.margin.set(margin);
        self.has_space.set(margin >= SPACE);
        self.slide.take();
        self.mark();
        // Not in general: a sent message springs in by its margin.
        if is_on() || self.shown.get() > 0.0 {
            self.show(f64::from(u8::from(is_on())));
        }
    }

    pub fn update(&self) {
        self.mark();
        let target = f64::from(u8::from(is_on()));
        if self.shown.get() == target {
            return;
        }
        if !animations_enabled() {
            return self.show(target);
        }

        let (row, mark) = (self.row.downgrade(), self.clone_without_slide());
        let slide = adw::TimedAnimation::builder()
            .widget(&self.row)
            .value_from(self.shown.get())
            .value_to(target)
            .duration(SLIDE_MS)
            .target(&adw::CallbackAnimationTarget::new(move |shown| {
                if row.upgrade().is_some() {
                    mark.show(shown);
                }
            }))
            .build();
        slide.play();
        if let Some(previous) = self.slide.replace(Some(slide)) {
            previous.pause();
        }
    }

    /// The animation must not hold itself.
    fn clone_without_slide(&self) -> Self {
        Self {
            slide: Rc::default(),
            ..self.clone()
        }
    }

    fn check(&self) -> &gtk::Image {
        self.check.get_or_init(|| {
            let check = gtk::Image::builder()
                .icon_name("ggram-check-symbolic")
                .pixel_size(14)
                .css_classes(["selection-check"])
                .halign(gtk::Align::End)
                .valign(gtk::Align::Center)
                .can_target(false)
                .visible(false)
                .build();
            self.line.add_overlay(&check);
            check
        })
    }

    fn mark(&self) {
        let is_picked = self.message_ids.borrow().iter().all(|id| is_picked(*id));
        if is_on() {
            self.check();
        }
        let line: &gtk::Widget = self.line.upcast_ref();
        let check = self.check.get().map(Cast::upcast_ref::<gtk::Widget>);
        for widget in std::iter::once(line).chain(check) {
            if is_picked {
                widget.add_css_class("picked");
            } else {
                widget.remove_css_class("picked");
            }
        }
    }

    fn show(&self, shown: f64) {
        self.shown.set(shown);
        self.check().set_visible(shown > 0.0);
        self.check().set_opacity(shown);
        let space = if self.has_space.get() { 0 } else { SPACE };
        let extra = (f64::from(space) * shown).round() as i32;
        self.row.set_margin_end(self.margin.get() + extra);
    }
}
