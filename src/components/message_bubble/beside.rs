//! Clicks on a message's row, also outside the column of messages: beside the message a double
//! click replies to it and a right click opens its menu. A click on the time picks the message,
//! and so does one anywhere once others are picked; dragging on picks all messages on the way.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::{gdk, glib, graphene};

use super::picking::{self, Spot};
use super::{album, id_and_day};
use crate::features::message_effect::EFFECT_CLASS;

/// The actions of a message's row. The menu's takes the click's place in the row.
pub const REPLY: &str = "row.reply";
pub const MENU: &str = "row.menu";
/// The time beside or below a message.
pub const TIME_CLASS: &str = "message-meta";
/// A shorter way with the button down is still a click.
const DRAG_THRESHOLD: f64 = 10.0;
/// A drag this close to the ends of the view scrolls it. The header lies over the top.
const TOP_EDGE: f64 = 100.0;
const BOTTOM_EDGE: f64 = 40.0;
/// Of the way past the edge, per frame.
const SCROLL_SPEED: f64 = 0.2;

#[derive(Clone, Copy, Debug)]
pub enum Press {
    /// Pressed here; with Shift all from the last one pressed.
    Start {
        spot: Spot,
        is_range: bool,
    },
    /// Dragged to here.
    To(Spot),
    End,
}

pub fn install(
    area: &gtk::ScrolledWindow,
    list: &gtk::ListView,
    on_pick: impl Fn(Press) + 'static,
) {
    let double_click = gtk::GestureClick::builder()
        .button(gdk::BUTTON_PRIMARY)
        .build();
    let weak = list.downgrade();
    double_click.connect_pressed(move |gesture, presses, x, y| {
        let (Some(area), Some(list)) = (gesture.widget(), weak.upgrade()) else {
            return;
        };
        if presses == 2
            && !is_on(&area, x, y, is_part_of_message)
            && let Some((row, _)) = row_at(&list, &area, x, y)
        {
            let _ = row.activate_action(REPLY, None);
        }
    });
    area.add_controller(double_click);

    let right_click = gtk::GestureClick::builder()
        .button(gdk::BUTTON_SECONDARY)
        .build();
    let weak = list.downgrade();
    right_click.connect_pressed(move |gesture, _, x, y| {
        let (Some(area), Some(list)) = (gesture.widget(), weak.upgrade()) else {
            return;
        };
        // The bubble opens its menu itself.
        if !is_on(&area, x, y, is_bubble)
            && let Some((row, place)) = row_at(&list, &area, x, y)
        {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            let place = (f64::from(place.x()), f64::from(place.y()));
            let _ = row.activate_action(MENU, Some(&place.to_variant()));
        }
    });
    area.add_controller(right_click);
    install_picking(area, list, on_pick);
}

/// What a press with the main button may become.
struct Picking {
    area: glib::WeakRef<gtk::ScrolledWindow>,
    list: glib::WeakRef<gtk::ListView>,
    on_pick: Box<dyn Fn(Press)>,
    is_active: Cell<bool>,
    /// Pressed beside a message: picks once dragged on.
    waiting: Cell<Option<Spot>>,
    /// Where the drag is.
    last: Cell<Option<Spot>>,
    pointer: Cell<(f64, f64)>,
    scrolling: RefCell<Option<gtk::TickCallbackId>>,
}

/// Capture phase: in selection mode links, pictures and buttons don't take the click.
fn install_picking(
    area: &gtk::ScrolledWindow,
    list: &gtk::ListView,
    on_pick: impl Fn(Press) + 'static,
) {
    let picking = Rc::new(Picking {
        area: area.downgrade(),
        list: list.downgrade(),
        on_pick: Box::new(on_pick),
        is_active: Cell::default(),
        waiting: Cell::default(),
        last: Cell::default(),
        pointer: Cell::default(),
        scrolling: RefCell::default(),
    });
    let drag = gtk::GestureDrag::builder()
        .button(gdk::BUTTON_PRIMARY)
        .propagation_phase(gtk::PropagationPhase::Capture)
        .build();

    let this = picking.clone();
    drag.connect_drag_begin(move |drag, x, y| this.press(drag, x, y));
    let this = picking.clone();
    drag.connect_drag_update(move |drag, x, y| this.drag(drag, x, y));
    // Also comes when another gesture takes the click.
    drag.connect_end(move |_, _| picking.release());
    area.add_controller(drag);
}

impl Picking {
    fn message_at(&self, x: f64, y: f64) -> Option<Spot> {
        let (area, list) = (self.area.upgrade()?, self.list.upgrade()?);
        let y = y.clamp(0.0, f64::from(area.height()) - 1.0);
        let (row, _) = row_at(&list, area.upcast_ref(), x, y)?;
        id_and_day(&row).map(|(message_id, _)| Spot {
            message_id,
            is_picture: false,
        })
    }

    /// In selection mode the pictures of an album are picked one by one.
    fn spot_at(&self, x: f64, y: f64) -> Option<Spot> {
        let area = self.area.upgrade()?;
        let picked = area.pick(x, y, gtk::PickFlags::DEFAULT);
        std::iter::successors(picked, |widget| widget.parent())
            .take_while(|widget| widget != area.upcast_ref::<gtk::Widget>())
            .find_map(|widget| album::tile_message(&widget))
            .map(|message_id| Spot {
                message_id,
                is_picture: true,
            })
            .or_else(|| self.message_at(x, y))
    }

    fn start(&self, gesture: &gtk::GestureDrag, spot: Spot, is_range: bool) {
        gesture.set_state(gtk::EventSequenceState::Claimed);
        self.is_active.set(true);
        self.last.set(Some(spot));
        (self.on_pick)(Press::Start { spot, is_range });
    }

    fn press(&self, gesture: &gtk::GestureDrag, x: f64, y: f64) {
        let Some(area) = self.area.upgrade() else {
            return;
        };
        let area = area.upcast_ref();
        self.waiting.set(None);
        if is_on(area, x, y, |widget| widget.is::<gtk::Scrollbar>()) {
            return;
        }
        let spot = if picking::is_on() {
            self.spot_at(x, y)
        } else {
            self.message_at(x, y)
        };
        let Some(spot) = spot else {
            return;
        };

        self.pointer.set((x, y));
        if picking::is_on() || is_on_time(area, x, y) {
            let state = gesture.current_event_state();
            let is_range = state.contains(gdk::ModifierType::SHIFT_MASK);
            self.start(gesture, spot, is_range);
        } else if !is_touch(gesture) && !is_on(area, x, y, is_part_of_message) {
            self.waiting.set(Some(spot));
        }
    }

    fn drag(self: &Rc<Self>, gesture: &gtk::GestureDrag, dx: f64, dy: f64) {
        let Some((x, y)) = gesture.start_point().filter(|_| dy.abs() > DRAG_THRESHOLD) else {
            return;
        };
        self.pointer.set((x + dx, y + dy));
        if let Some(spot) = self.waiting.take() {
            self.start(gesture, spot, false);
        }
        if self.is_active.get() {
            self.follow();
            self.scroll_at_edges();
        }
    }

    fn follow(&self) {
        let (x, y) = self.pointer.get();
        let spot = self.spot_at(x, y);
        if spot.is_some() && self.last.replace(spot) != spot {
            spot.map(Press::To).into_iter().for_each(&self.on_pick);
        }
    }

    fn scroll_at_edges(self: &Rc<Self>) {
        let Some(area) = self.area.upgrade() else {
            return;
        };
        if self.scrolling.borrow().is_some() || self.speed(&area) == 0.0 {
            return;
        }

        let this = self.clone();
        let tick = area.add_tick_callback(move |area, _| {
            let speed = this.speed(area);
            if speed == 0.0 {
                this.scrolling.take();
                return glib::ControlFlow::Break;
            }
            let adjustment = area.vadjustment();
            adjustment.set_value(adjustment.value() + speed);
            this.follow();
            glib::ControlFlow::Continue
        });
        self.scrolling.replace(Some(tick));
    }

    fn speed(&self, area: &gtk::ScrolledWindow) -> f64 {
        let (_, y) = self.pointer.get();
        let bottom = f64::from(area.height()) - BOTTOM_EDGE;
        if y < TOP_EDGE {
            (y - TOP_EDGE) * SCROLL_SPEED
        } else {
            (y - bottom).max(0.0) * SCROLL_SPEED
        }
    }

    fn release(&self) {
        self.waiting.set(None);
        if let Some(tick) = self.scrolling.take() {
            tick.remove();
        }
        if self.is_active.replace(false) {
            (self.on_pick)(Press::End);
        }
    }
}

/// A finger that moves scrolls.
fn is_touch(gesture: &gtk::GestureDrag) -> bool {
    gesture
        .current_event_device()
        .is_some_and(|device| device.source() == gdk::InputSource::Touchscreen)
}

fn is_bubble(widget: &gtk::Widget) -> bool {
    widget.has_css_class("bubble") || widget.is::<gtk::Scrollbar>()
}

fn is_part_of_message(widget: &gtk::Widget) -> bool {
    // A listed message is as wide as the page: only what it shows counts.
    let is_listed = widget.has_css_class("listed");
    (is_bubble(widget) && !is_listed)
        || widget.has_css_class("reply-quote")
        || widget.is::<gtk::Picture>()
        || widget.is::<gtk::DrawingArea>()
        || widget.is::<gtk::Label>()
        || widget.is::<gtk::Button>()
        || widget.is::<relm4::adw::Avatar>()
}

/// The mark of an effect stands beside the time, but has a click of its own.
fn is_on_time(area: &gtk::Widget, x: f64, y: f64) -> bool {
    is_on(area, x, y, |widget| widget.has_css_class(TIME_CLASS))
        && !is_on(area, x, y, |widget| widget.has_css_class(EFFECT_CLASS))
}

fn is_on(area: &gtk::Widget, x: f64, y: f64, test: fn(&gtk::Widget) -> bool) -> bool {
    let picked = area.pick(x, y, gtk::PickFlags::DEFAULT);
    std::iter::successors(picked, |widget| widget.parent())
        .take_while(|widget| widget != area)
        .any(|widget| test(&widget))
}

/// The row at this height, and the point's place in it.
pub fn row_at(
    list: &gtk::ListView,
    area: &gtk::Widget,
    x: f64,
    y: f64,
) -> Option<(gtk::Widget, graphene::Point)> {
    let point = graphene::Point::new(x as f32, y as f32);
    std::iter::successors(list.first_child(), |item| item.next_sibling())
        .filter(|item| item.is_mapped())
        .find_map(|item| {
            let row = item.first_child()?;
            let place = area.compute_point(&row, &point)?;
            (0.0..row.height() as f32)
                .contains(&place.y())
                .then_some((row, place))
        })
}
