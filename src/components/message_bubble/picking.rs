//! The messages picked in selection mode. Rows read it when they are bound and on
//! [`PICK_ACTION`]: replacing them would cost the list its place.

use std::cell::{Cell, RefCell};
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

pub fn set(picked: Option<HashSet<i64>>) {
    PICKED.set(picked);
}

pub fn is_on() -> bool {
    PICKED.with_borrow(Option::is_some)
}

fn is_picked(message_id: i64) -> bool {
    PICKED.with_borrow(|picked| picked.as_ref().is_some_and(|ids| ids.contains(&message_id)))
}

/// The circle at the right edge of a row, for which the message makes room.
#[derive(Clone)]
pub struct PickMark {
    line: gtk::Overlay,
    row: gtk::Box,
    check: gtk::Image,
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
        let check = gtk::Image::builder()
            .icon_name("ggram-check-symbolic")
            .pixel_size(14)
            .css_classes(["selection-check"])
            .halign(gtk::Align::End)
            .valign(gtk::Align::Center)
            .can_target(false)
            .visible(false)
            .build();
        line.add_overlay(&check);
        Self {
            line: line.clone(),
            row: row.clone(),
            check,
            margin: Rc::default(),
            has_space: Rc::default(),
            shown: Rc::default(),
            slide: Rc::default(),
        }
    }

    pub fn bind(&self, message_id: i64, margin: i32) {
        self.margin.set(margin);
        self.has_space.set(margin >= SPACE);
        self.slide.take();
        self.mark(message_id);
        // Not in general: a sent message springs in by its margin.
        if is_on() || self.shown.get() > 0.0 {
            self.show(f64::from(u8::from(is_on())));
        }
    }

    pub fn update(&self, message_id: i64) {
        self.mark(message_id);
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

    fn mark(&self, message_id: i64) {
        let is_picked = is_picked(message_id);
        for widget in [
            self.line.upcast_ref::<gtk::Widget>(),
            self.check.upcast_ref(),
        ] {
            if is_picked {
                widget.add_css_class("picked");
            } else {
                widget.remove_css_class("picked");
            }
        }
    }

    fn show(&self, shown: f64) {
        self.shown.set(shown);
        self.check.set_visible(shown > 0.0);
        self.check.set_opacity(shown);
        let space = if self.has_space.get() { 0 } else { SPACE };
        let extra = (f64::from(space) * shown).round() as i32;
        self.row.set_margin_end(self.margin.get() + extra);
    }
}
