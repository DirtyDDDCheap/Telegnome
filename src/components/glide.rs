//! Inertia for a list that grows while it moves. GTK's own glides to fixed positions, so once
//! older messages load above the view it jumps back over all of them.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use relm4::gtk::prelude::*;
use relm4::gtk::{gdk, glib};
use relm4::{adw, gtk};

use crate::components::hover_rest::HoverRest;
use crate::components::touchpad;
use crate::libs::frame_log;

/// The next two match GtkScrolledWindow, and the first also Telegram Desktop.
const FRICTION: f64 = 4.0;
const WHEEL_EXPONENT: f64 = 2.0 / 3.0;
/// Pixels per second.
const MIN_VELOCITY: f64 = 1.0;
/// Microseconds. New rows get their final height, and the composer shrinks, within this.
const FOLLOW_TIME: i64 = 400_000;

/// How far a key moves the list, at most; a page leaves a few lines to go on from.
const LINE: f64 = 40.0;
const PAGE_OVERLAP: f64 = 130.0;
/// The share of the way left that a second would take off, as a power of e.
const STEP_SPEED: f64 = 16.0;

/// What a key does to the list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    LineUp,
    LineDown,
    PageUp,
    PageDown,
}

impl Step {
    pub fn of(key: gdk::Key) -> Option<Self> {
        Some(match key {
            gdk::Key::Up | gdk::Key::KP_Up => Step::LineUp,
            gdk::Key::Down | gdk::Key::KP_Down => Step::LineDown,
            gdk::Key::Page_Up | gdk::Key::KP_Page_Up => Step::PageUp,
            gdk::Key::Page_Down | gdk::Key::KP_Page_Down => Step::PageDown,
            _ => return None,
        })
    }
}

/// What ends this close to the edge counts as seen to its end.
pub const NEAR_END: f64 = 48.0;

#[derive(Clone)]
pub struct Glide {
    scroller: gtk::ScrolledWindow,
    /// The running glide or, with `is_following`, the wait at the bottom.
    tick: Rc<RefCell<Option<gtk::TickCallbackId>>>,
    is_following: Rc<Cell<bool>>,
    /// What is left of the way of a key's step; zero while something else moves the list.
    way: Rc<Cell<f64>>,
}

struct Motion {
    velocity: Cell<f64>,
    /// The exact position, and the value it was set to: the list may round that or move it.
    position: Cell<f64>,
    shown: Cell<f64>,
    time: Cell<Option<i64>>,
}

impl Glide {
    pub fn install(scroller: &gtk::ScrolledWindow) -> Self {
        let glide = Self {
            scroller: scroller.clone(),
            tick: Rc::default(),
            is_following: Rc::default(),
            way: Rc::default(),
        };
        // Before GTK's own controller, which still does the rest.
        let (controller, fingers) = touchpad::quicken(scroller);
        let tick = glide.tick.clone();
        controller.connect_scroll_begin(move |_| stop(&tick));
        let tick = glide.tick.clone();
        let rest = HoverRest::install(scroller);
        let resting = rest.clone();
        controller.connect_scroll(move |controller, _, _| {
            stop(&tick);
            // Not while text is being selected.
            if !controller
                .current_event_state()
                .contains(gdk::ModifierType::BUTTON1_MASK)
            {
                resting.moved();
            }
            glib::Propagation::Proceed
        });
        let (weak, tick) = (scroller.downgrade(), glide.tick.clone());
        let is_following = glide.is_following.clone();
        let way = glide.way.clone();
        controller.connect_decelerate(move |controller, _, velocity| {
            let Some(released) = fingers.release(controller.current_event_time()) else {
                return;
            };
            let velocity = match controller.unit() {
                gdk::ScrollUnit::Surface => released,
                _ => velocity,
            };
            is_following.set(false);
            way.set(0.0);
            if let Some(scroller) = weak.upgrade() {
                start(&scroller, &tick, velocity, controller.unit());
            }
        });

        let press = gtk::GestureClick::builder()
            .button(0)
            .propagation_phase(gtk::PropagationPhase::Capture)
            .build();
        let tick = glide.tick.clone();
        press.connect_pressed(move |_, _, _, _| {
            stop(&tick);
            rest.end();
        });
        scroller.add_controller(press);
        glide
    }

    pub fn stop(&self) {
        stop(&self.tick);
    }

    /// Keeps the end in view while the list settles. Any scrolling by the user stops it.
    pub fn follow_bottom(&self) {
        self.stop();
        self.way.set(0.0);
        self.is_following.set(true);
        let (running, is_following) = (self.tick.clone(), self.is_following.clone());
        let started: Cell<Option<i64>> = Cell::new(None);
        let id = self.scroller.add_tick_callback(move |scroller, clock| {
            let now = clock.frame_time();
            let adjustment = scroller.vadjustment();
            adjustment.set_value(adjustment.upper() - adjustment.page_size());
            let start = started.get().unwrap_or(now);
            started.set(Some(start));
            if now - start < FOLLOW_TIME {
                return glib::ControlFlow::Continue;
            }
            is_following.set(false);
            running.take();
            glib::ControlFlow::Break
        });
        self.tick.replace(Some(id));
    }

    /// The height changes with what is around the list, such as a reply bar. A list that was at
    /// its end stays there; GTK keeps some row in its place instead. Not while `is_moved`.
    pub fn keep_end(&self, is_moved: impl Fn() -> bool + 'static) {
        let adjustment = self.scroller.vadjustment();
        let (scroller, tick) = (self.scroller.downgrade(), self.tick.clone());
        let (is_following, way) = (self.is_following.clone(), self.way.clone());
        let (page, was_at_end) = (Cell::new(adjustment.page_size()), Cell::new(true));
        let check = Rc::new(move |adjustment: &gtk::Adjustment| {
            let now = adjustment.page_size();
            let is_at_end = adjustment.value() + now >= adjustment.upper() - NEAR_END;
            let has_new_height = page.replace(now) != now;
            if has_new_height
                && was_at_end.get()
                && let Some(scroller) = scroller.upgrade()
            {
                let glide = Self {
                    scroller,
                    tick: tick.clone(),
                    is_following: is_following.clone(),
                    way: way.clone(),
                };
                if !is_moved() && !glide.is_moving() {
                    glide.follow_bottom();
                    return;
                }
            }
            was_at_end.set(is_at_end);
        });
        let checking = check.clone();
        adjustment.connect_changed(move |adjustment| checking(adjustment));
        adjustment.connect_value_changed(move |adjustment| check(adjustment));
    }

    /// Steps add up while a key is held.
    pub fn step(&self, step: Step) {
        let adjustment = self.scroller.vadjustment();
        let page = (adjustment.page_size() - PAGE_OVERLAP).max(LINE);
        let way = match step {
            Step::LineUp => -LINE,
            Step::LineDown => LINE,
            Step::PageUp => -page,
            Step::PageDown => page,
        };
        self.is_following.set(false);
        if !adw::is_animations_enabled(&self.scroller) {
            self.stop();
            adjustment.set_value(adjustment.value() + way);
            return;
        }
        let is_stepping = self.tick.borrow().is_some();
        let left = if is_stepping { self.way.get() } else { 0.0 };
        // Turning around doesn't wait for the rest of the way.
        self.way
            .set(if left * way < 0.0 { way } else { left + way });
        if is_stepping && left != 0.0 {
            return;
        }
        self.stop();
        cancel_gtk_inertia(&self.scroller);
        let (running, way) = (self.tick.clone(), self.way.clone());
        let time: Cell<Option<i64>> = Cell::new(None);
        let id = self.scroller.add_tick_callback(move |scroller, clock| {
            let now = clock.frame_time();
            let Some(before) = time.replace(Some(now)) else {
                return glib::ControlFlow::Continue;
            };
            let left = way.get();
            let seconds = (now - before) as f64 / 1e6;
            let share = 1.0 - (-STEP_SPEED * seconds).exp();
            // Whole pixels: the list rounds what it is set to.
            let moved = (left * share).abs().max(1.0).min(left.abs()).round() * left.signum();
            let adjustment = scroller.vadjustment();
            let value = adjustment.value();
            adjustment.set_value(value + moved);
            way.set(left - moved);
            if (left - moved).abs() >= 1.0 && adjustment.value() != value {
                return glib::ControlFlow::Continue;
            }
            way.set(0.0);
            running.take();
            glib::ControlFlow::Break
        });
        self.tick.replace(Some(id));
    }

    pub fn is_following(&self) -> bool {
        self.is_following.get() && self.tick.borrow().is_some()
    }

    /// Whether an inertia or a key moves the list now.
    pub fn is_moving(&self) -> bool {
        !self.is_following.get() && self.tick.borrow().is_some()
    }

    /// Call before rows are added above: GTK may be bouncing off the edge they move away.
    pub fn leave_top(&self) {
        let adjustment = self.scroller.vadjustment();
        if adjustment.value() <= adjustment.lower() {
            cancel_gtk_inertia(&self.scroller);
        }
    }
}

fn stop(tick: &RefCell<Option<gtk::TickCallbackId>>) {
    if let Some(tick) = tick.take() {
        tick.remove();
    }
}

/// Turning kinetic scrolling off is the only way to stop a running one.
fn cancel_gtk_inertia(scroller: &gtk::ScrolledWindow) {
    scroller.set_kinetic_scrolling(false);
    scroller.set_kinetic_scrolling(true);
}

fn start(
    scroller: &gtk::ScrolledWindow,
    tick: &Rc<RefCell<Option<gtk::TickCallbackId>>>,
    velocity: f64,
    unit: gdk::ScrollUnit,
) {
    stop(tick);
    let adjustment = scroller.vadjustment();
    let value = adjustment.value();
    let is_at_edge = if velocity < 0.0 {
        value <= adjustment.lower()
    } else {
        value >= adjustment.upper() - adjustment.page_size()
    };
    // GTK draws the bounce.
    if is_at_edge {
        return;
    }

    let factor = match unit {
        gdk::ScrollUnit::Wheel => adjustment.page_size().powf(WHEEL_EXPONENT),
        _ => touchpad::SPEED,
    };
    let motion = Motion {
        velocity: Cell::new(velocity * factor),
        position: Cell::new(value),
        shown: Cell::new(value),
        time: Cell::new(None),
    };
    let running = tick.clone();
    let id = scroller.add_tick_callback(move |scroller, clock| {
        let now = clock.frame_time();
        match motion.time.replace(Some(now)) {
            None => cancel_gtk_inertia(scroller),
            Some(before) => motion.advance(&scroller.vadjustment(), (now - before) as f64 / 1e6),
        }
        if motion.velocity.get().abs() > MIN_VELOCITY {
            return glib::ControlFlow::Continue;
        }
        running.take();
        glib::ControlFlow::Break
    });
    tick.replace(Some(id));
}

impl Motion {
    fn advance(&self, adjustment: &gtk::Adjustment, seconds: f64) {
        frame_log::scrolled();
        let moved = adjustment.value() - self.shown.get();
        if moved.abs() >= 1.0 {
            self.position.set(self.position.get() + moved);
        }

        let velocity = self.velocity.get();
        let slowed = velocity * (-FRICTION * seconds).exp();
        let bottom = (adjustment.upper() - adjustment.page_size()).max(adjustment.lower());
        // At an edge the glide waits for more messages until it runs out.
        let wanted = self.position.get() + (velocity - slowed) / FRICTION;
        let position = wanted.clamp(adjustment.lower(), bottom);
        // Slower than this nobody notices.
        if position != wanted && slowed.abs() > 200.0 {
            frame_log::held(velocity < 0.0, Duration::from_secs_f64(seconds));
        }
        self.velocity.set(slowed);
        self.position.set(position);
        adjustment.set_value(position);
        self.shown.set(adjustment.value());
    }
}
