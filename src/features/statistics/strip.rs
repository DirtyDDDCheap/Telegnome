//! The whole graph in small, with a frame around the part that shows above it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gettextrs::gettext;
use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::{cairo, gdk, glib};

use super::graph::Graph;
use super::paint::Scene;
use super::scale::{Axis, Grip, Window};

const HEIGHT: i32 = 40;
const HANDLE: f64 = 10.0;
/// How near the pointer has to be to a handle.
const REACH: f64 = 8.0;
const LINE: f64 = 1.5;
const RADIUS: f64 = 6.0;
const KEY_STEP: f64 = 0.02;

pub struct Strip {
    pub root: gtk::DrawingArea,
    shown: RefCell<Option<Shown>>,
    window: Cell<Window>,
    drag: Cell<Option<(Grip, Window)>>,
    on_change: Box<dyn Fn(Window)>,
}

struct Shown {
    graph: Rc<Graph>,
    is_shown: Vec<bool>,
    axes: Vec<Axis>,
}

impl Strip {
    pub fn new(on_change: impl Fn(Window) + 'static) -> Rc<Self> {
        let root = gtk::DrawingArea::builder()
            .content_height(HEIGHT)
            .hexpand(true)
            .focusable(true)
            .css_classes(["chart-strip"])
            .build();
        root.update_property(&[gtk::accessible::Property::Label(&gettext("Shown Period"))]);
        let strip = Rc::new(Self {
            root,
            shown: RefCell::default(),
            window: Cell::new(Window::WHOLE),
            drag: Cell::default(),
            on_change: Box::new(on_change),
        });
        let weak = Rc::downgrade(&strip);
        strip.root.set_draw_func(move |area, cr, width, height| {
            if let Some(strip) = weak.upgrade() {
                strip.draw(area, cr, f64::from(width), f64::from(height));
            }
        });
        strip.connect_pointer();
        strip.connect_keys();
        strip
    }

    pub fn show(&self, graph: &Rc<Graph>, is_shown: &[bool], window: Window) {
        self.shown.replace(Some(Shown {
            graph: graph.clone(),
            is_shown: is_shown.to_vec(),
            axes: graph.axes(Window::WHOLE, is_shown),
        }));
        self.window.set(window);
        self.root.queue_draw();
    }

    fn change(&self, window: Window) {
        if self.window.replace(window) != window {
            self.root.queue_draw();
            (self.on_change)(window);
        }
    }

    fn width(&self) -> f64 {
        f64::from(self.root.width()).max(1.0)
    }

    fn grip_at(&self, x: f64) -> Option<Grip> {
        let (window, width) = (self.window.get(), self.width());
        let (start, end) = (window.start * width, window.end * width);
        let inside = ((end - start) / 3.0).min(HANDLE + REACH);
        if (start - REACH..start + inside).contains(&x) {
            Some(Grip::Start)
        } else if (end - inside..end + REACH).contains(&x) {
            Some(Grip::End)
        } else {
            (start..end).contains(&x).then_some(Grip::Whole)
        }
    }

    fn connect_pointer(self: &Rc<Self>) {
        let motion = gtk::EventControllerMotion::new();
        let weak = Rc::downgrade(self);
        motion.connect_motion(move |_, x, _| {
            if let Some(strip) = weak.upgrade()
                && strip.drag.get().is_none()
            {
                let cursor = strip.grip_at(x).map(|grip| match grip {
                    Grip::Start | Grip::End => "ew-resize",
                    Grip::Whole => "grab",
                });
                strip.root.set_cursor_from_name(cursor);
            }
        });
        self.root.add_controller(motion);

        let drag = gtk::GestureDrag::new();
        let weak = Rc::downgrade(self);
        drag.connect_drag_begin(move |gesture, x, _| {
            let Some(strip) = weak.upgrade() else {
                return;
            };
            gesture.set_state(gtk::EventSequenceState::Claimed);
            let grip = strip.grip_at(x).unwrap_or(Grip::Whole);
            if !(strip.window.get().start..strip.window.get().end).contains(&(x / strip.width()))
                && grip == Grip::Whole
            {
                let window = strip.window.get();
                let middle = window.start + window.length() / 2.0;
                strip.change(window.dragged(Grip::Whole, x / strip.width() - middle));
            }
            strip.drag.set(Some((grip, strip.window.get())));
        });
        let weak = Rc::downgrade(self);
        drag.connect_drag_update(move |_, by, _| {
            if let Some(strip) = weak.upgrade()
                && let Some((grip, from)) = strip.drag.get()
            {
                strip.change(from.dragged(grip, by / strip.width()));
            }
        });
        let weak = Rc::downgrade(self);
        drag.connect_end(move |_, _| {
            if let Some(strip) = weak.upgrade() {
                strip.drag.set(None);
            }
        });
        self.root.add_controller(drag);
    }

    /// The arrows move the frame, with Shift only its start.
    fn connect_keys(self: &Rc<Self>) {
        let keys = gtk::EventControllerKey::new();
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, state| {
            let Some(strip) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let by = match key {
                gdk::Key::Left => -KEY_STEP,
                gdk::Key::Right => KEY_STEP,
                _ => return glib::Propagation::Proceed,
            };
            let grip = if state.contains(gdk::ModifierType::SHIFT_MASK) {
                Grip::Start
            } else {
                Grip::Whole
            };
            strip.change(strip.window.get().dragged(grip, by));
            glib::Propagation::Stop
        });
        self.root.add_controller(keys);
    }

    fn draw(&self, area: &gtk::DrawingArea, cr: &cairo::Context, width: f64, height: f64) {
        let shown = self.shown.borrow();
        let Some(shown) = &*shown else {
            return;
        };
        rounded(cr, 0.0, 0.0, width, height);
        cr.clip();
        let scene = Scene {
            graph: &shown.graph,
            is_shown: &shown.is_shown,
            window: Window::WHOLE,
            axes: &shown.axes,
            width,
            top: 3.0,
            height: height - 6.0,
            line_width: LINE,
        };
        scene.paint(cr);

        let window = self.window.get();
        let (start, end) = (window.start * width, window.end * width);
        // What doesn't show above fades.
        cr.set_operator(cairo::Operator::DestOut);
        cr.set_source_rgba(0.0, 0.0, 0.0, 0.6);
        cr.rectangle(0.0, 0.0, start, height);
        cr.rectangle(end, 0.0, width - end, height);
        let _ = cr.fill();
        cr.set_operator(cairo::Operator::Over);

        // The style sheet gives it the accent color.
        let color = area.color();
        let (red, green, blue) = (color.red(), color.green(), color.blue());
        cr.set_source_rgb(red.into(), green.into(), blue.into());
        rounded(cr, start, 0.0, end - start, height);
        cr.rectangle(
            end - HANDLE,
            1.5,
            -(end - start - 2.0 * HANDLE),
            height - 3.0,
        );
        cr.set_fill_rule(cairo::FillRule::EvenOdd);
        let _ = cr.fill();
        cr.set_source_rgb(1.0, 1.0, 1.0);
        for x in [start + HANDLE / 2.0, end - HANDLE / 2.0] {
            cr.rectangle(x - 1.0, height / 2.0 - 6.0, 2.0, 12.0);
        }
        let _ = cr.fill();
    }
}

fn rounded(cr: &cairo::Context, x: f64, y: f64, width: f64, height: f64) {
    use std::f64::consts::{FRAC_PI_2, PI};
    cr.new_sub_path();
    cr.arc(x + width - RADIUS, y + RADIUS, RADIUS, -FRAC_PI_2, 0.0);
    cr.arc(
        x + width - RADIUS,
        y + height - RADIUS,
        RADIUS,
        0.0,
        FRAC_PI_2,
    );
    cr.arc(x + RADIUS, y + height - RADIUS, RADIUS, FRAC_PI_2, PI);
    cr.arc(x + RADIUS, y + RADIUS, RADIUS, PI, 1.5 * PI);
    cr.close_path();
}
