//! The handle at the edge of a side pane. Only dragging it changes the pane's width: resizing
//! the window never re-allocates what is in the pane.

use std::cell::Cell;
use std::rc::Rc;

use relm4::adw::prelude::*;
use relm4::gtk::{gdk, glib};
use relm4::{adw, gtk};

const HANDLE_WIDTH: i32 = 6;
const KEY_STEP: i32 = 10;
/// The narrowest chat beside a pane; with less room the pane goes. Even the widest messages
/// need less.
pub const MIN_CHAT_WIDTH: i32 = 400;
const MIN_WIDTH: i32 = 312;
const MAX_WIDTH: i32 = 640;
/// Dragged this close to the default width, the pane takes it.
const SNAP: i32 = 12;

pub struct PaneResize {
    pub split: adw::OverlaySplitView,
    /// What the handle is called for a screen reader.
    pub label: String,
    pub default: i32,
    /// Moves the point at which the pane collapses.
    pub on_width: Box<dyn Fn(i32)>,
    pub save: fn(i32),
}

struct Resizer {
    pane: PaneResize,
    handle: gtk::Box,
    width: Cell<i32>,
}

impl PaneResize {
    /// `overlay` covers the pane or the content; the handle lies at its start edge.
    pub fn install(self, overlay: &gtk::Overlay, width: i32) {
        let handle = gtk::Box::builder()
            .css_classes(["sidebar-handle"])
            .halign(gtk::Align::Start)
            .width_request(HANDLE_WIDTH)
            .focusable(true)
            .accessible_role(gtk::AccessibleRole::Separator)
            .build();
        handle.set_cursor_from_name(Some("col-resize"));
        handle.update_property(&[gtk::accessible::Property::Label(&self.label)]);
        overlay.add_overlay(&handle);
        let shown = handle.clone();
        let update = move |split: &adw::OverlaySplitView| {
            shown.set_visible(split.shows_sidebar() && !split.is_collapsed());
        };
        self.split.connect_show_sidebar_notify(update.clone());
        self.split.connect_collapsed_notify(update);

        let resizer = Rc::new(Resizer {
            handle,
            width: Cell::new(self.default),
            pane: self,
        });
        resizer.apply(width.clamp(MIN_WIDTH, MAX_WIDTH));

        // Uncollapsing restores the width from before the last drag.
        let this = resizer.clone();
        resizer.pane.split.connect_collapsed_notify(move |split| {
            if !split.is_collapsed() {
                let this = this.clone();
                glib::idle_add_local_once(move || this.apply(this.width.get()));
            }
        });
        resizer.add_drag();
        resizer.add_keys();
    }
}

impl Resizer {
    fn apply(&self, width: i32) {
        self.width.set(width);
        (self.pane.on_width)(width);
        let split = &self.pane.split;
        if split.is_collapsed() {
            return;
        }
        let width = f64::from(width);
        // The minimum may never pass the maximum, not even between the two calls.
        if width > split.max_sidebar_width() {
            split.set_max_sidebar_width(width);
            split.set_min_sidebar_width(width);
        } else {
            split.set_min_sidebar_width(width);
            split.set_max_sidebar_width(width);
        }
    }

    /// Stops short of the width at which the pane would collapse.
    fn resize(&self, width: i32) {
        let split = &self.pane.split;
        let room = split.width() - MIN_CHAT_WIDTH - 1;
        let width = width.min(room).clamp(MIN_WIDTH, MAX_WIDTH);
        if width != self.width.get() {
            self.apply(width);
        }
    }

    /// Whether the pane grows as the handle moves to the right.
    fn grows_rightwards(&self) -> bool {
        let split = &self.pane.split;
        let is_rtl = split.direction() == gtk::TextDirection::Rtl;
        (split.sidebar_position() == gtk::PackType::Start) != is_rtl
    }

    /// The gesture sits on the split view, which stays put while the handle moves under it.
    fn add_drag(self: &Rc<Self>) {
        let drag = gtk::GestureDrag::builder()
            .propagation_phase(gtk::PropagationPhase::Capture)
            .build();
        let start_width = Rc::new(Cell::new(self.pane.default));

        let (this, start) = (self.clone(), start_width.clone());
        drag.connect_drag_begin(move |drag, x, y| {
            let is_on_handle = this.handle.is_visible()
                && this
                    .pane
                    .split
                    .pick(x, y, gtk::PickFlags::DEFAULT)
                    .is_some_and(|widget| widget == this.handle);
            if !is_on_handle {
                drag.set_state(gtk::EventSequenceState::Denied);
                return;
            }
            drag.set_state(gtk::EventSequenceState::Claimed);
            this.handle.add_css_class("dragging");
            start.set(this.width.get());
        });
        let this = self.clone();
        drag.connect_drag_update(move |_, offset, _| {
            if !this.handle.has_css_class("dragging") {
                return;
            }
            let offset = if this.grows_rightwards() {
                offset
            } else {
                -offset
            };
            let width = start_width.get() + offset.round() as i32;
            let is_near = (width - this.pane.default).abs() <= SNAP;
            this.resize(if is_near { this.pane.default } else { width });
        });
        let this = self.clone();
        drag.connect_drag_end(move |_, _, _| {
            if this.handle.has_css_class("dragging") {
                this.handle.remove_css_class("dragging");
                (this.pane.save)(this.width.get());
            }
        });
        self.pane.split.add_controller(drag);
    }

    fn add_keys(self: &Rc<Self>) {
        let keys = gtk::EventControllerKey::new();
        let this = self.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            let step = if this.grows_rightwards() {
                KEY_STEP
            } else {
                -KEY_STEP
            };
            let width = match key {
                gdk::Key::Left => this.width.get() - step,
                gdk::Key::Right => this.width.get() + step,
                gdk::Key::Home => this.pane.default,
                _ => return glib::Propagation::Proceed,
            };
            this.resize(width);
            (this.pane.save)(this.width.get());
            glib::Propagation::Stop
        });
        self.handle.add_controller(keys);
    }
}
