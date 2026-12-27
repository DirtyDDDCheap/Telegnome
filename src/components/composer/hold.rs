//! Holding the button of the empty message box down: letting go ends the recording, sliding up
//! keeps it going without the hand, letting go elsewhere drops it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

/// A shorter press is a click.
const HOLD_AFTER: Duration = Duration::from_millis(200);
const LOCK_DISTANCE: f64 = 70.0;
/// How far beside the button letting go still counts as on it.
const TOLERANCE: f64 = 40.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hold {
    Start,
    Lock,
    Release,
    Cancel,
}

pub fn install(
    button: &gtk::Button,
    can_start: impl Fn() -> bool + 'static,
    on_hold: impl Fn(Hold) + 'static,
) {
    let on_hold = Rc::new(on_hold);
    let is_held = Rc::new(Cell::new(false));
    let waiting: Rc<RefCell<Option<glib::SourceId>>> = Rc::default();

    // A drag and no long press, which ends as soon as the pointer moves. Before the button's own
    // click, which would switch between voice and video.
    let drag = gtk::GestureDrag::new();
    drag.set_propagation_phase(gtk::PropagationPhase::Capture);

    let (start, held, timer) = (on_hold.clone(), is_held.clone(), waiting.clone());
    drag.connect_drag_begin(move |drag, _, _| {
        if !can_start() {
            return;
        }
        let (drag, start, held) = (drag.downgrade(), start.clone(), held.clone());
        let done = timer.clone();
        let source = glib::timeout_add_local_once(HOLD_AFTER, move || {
            done.take();
            if let Some(drag) = drag.upgrade() {
                held.set(true);
                drag.set_state(gtk::EventSequenceState::Claimed);
                start(Hold::Start);
            }
        });
        timer.replace(Some(source));
    });

    let (lock, held) = (on_hold.clone(), is_held.clone());
    drag.connect_drag_update(move |_, _, y| {
        if y < -LOCK_DISTANCE && held.replace(false) {
            lock(Hold::Lock);
        }
    });

    drag.connect_drag_end(move |drag, x, y| {
        if let Some(source) = waiting.take() {
            source.remove();
        }
        if !is_held.replace(false) {
            return;
        }
        let is_on_button =
            drag.start_point()
                .zip(drag.widget())
                .is_none_or(|((start_x, start_y), button)| {
                    let is_near = |at: f64, size: i32| {
                        (-TOLERANCE..=f64::from(size) + TOLERANCE).contains(&at)
                    };
                    is_near(start_x + x, button.width()) && is_near(start_y + y, button.height())
                });
        on_hold(if is_on_button {
            Hold::Release
        } else {
            Hold::Cancel
        });
    });
    button.add_controller(drag);
}

/// Shows above the held button that sliding up locks the recording.
pub fn lock_hint() -> gtk::Box {
    let hint = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["lock-hint"])
        .spacing(6)
        .halign(gtk::Align::End)
        .valign(gtk::Align::End)
        .margin_end(16)
        .margin_bottom(8)
        .can_target(false)
        .visible(false)
        .build();
    for icon in ["ggram-lock-symbolic", "ggram-up-symbolic"] {
        hint.append(&gtk::Image::builder().icon_name(icon).pixel_size(16).build());
    }
    hint
}
