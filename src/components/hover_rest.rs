//! Rows don't light up under the pointer while their list moves fast. Each one that did would
//! be styled anew, and that took longer than all the rest of the frame.

use std::cell::Cell;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

/// Pixels per second. Slower than this a click on something is meant for it.
const FAST: f64 = 400.0;
/// Microseconds of fast movement before the rows rest, and without it before they are back.
/// A sideways swipe is told from a scroll sooner.
const PATIENCE: i64 = 80_000;
/// Pixels the pointer moves before it counts: GTK also reports it when only the rows moved.
const NUDGE: f64 = 1.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Pace {
    fast_since: Option<i64>,
    last_fast: i64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Rows {
    AsTheyAre,
    Rest,
    React,
}

impl Pace {
    fn step(&mut self, now: i64, speed: f64) -> Rows {
        if speed >= FAST {
            self.last_fast = now;
            let since = *self.fast_since.get_or_insert(now);
            return if now - since >= PATIENCE {
                Rows::Rest
            } else {
                Rows::AsTheyAre
            };
        }
        if now - self.last_fast > PATIENCE {
            Rows::React
        } else {
            Rows::AsTheyAre
        }
    }
}

#[derive(Clone)]
pub struct HoverRest {
    scroller: glib::WeakRef<gtk::ScrolledWindow>,
    tick: Rc<Cell<Option<gtk::TickCallbackId>>>,
    /// Where the pointer was when it last moved.
    pointer: Rc<Cell<Option<(f64, f64)>>>,
}

impl HoverRest {
    pub fn install(scroller: &gtk::ScrolledWindow) -> Self {
        let rest = Self {
            scroller: scroller.downgrade(),
            tick: Rc::default(),
            pointer: Rc::default(),
        };
        let motion = gtk::EventControllerMotion::new();
        motion.set_propagation_phase(gtk::PropagationPhase::Capture);
        let this = rest.clone();
        motion.connect_motion(move |_, x, y| {
            let has_moved = this
                .pointer
                .get()
                .is_some_and(|(left, top)| (x - left).hypot(y - top) >= NUDGE);
            if has_moved {
                this.end();
            }
            if has_moved || this.pointer.get().is_none() {
                this.pointer.set(Some((x, y)));
            }
        });
        scroller.add_controller(motion);
        rest
    }

    /// The user began to move the list, or still does.
    pub fn moved(&self) {
        // A popover wouldn't look under the pointer again.
        let Some(scroller) = self
            .scroller
            .upgrade()
            .filter(|it| it.native().is_some_and(|native| native.is::<gtk::Window>()))
        else {
            return;
        };
        let running = self.tick.take();
        if running.is_some() {
            self.tick.set(running);
            return;
        }
        let this = self.clone();
        let pace = Cell::new(Pace::default());
        let before: Cell<Option<(i64, f64)>> = Cell::new(None);
        let id = scroller.add_tick_callback(move |scroller, clock| {
            let (now, value) = (clock.frame_time(), scroller.vadjustment().value());
            let Some((then, from)) = before.replace(Some((now, value))) else {
                pace.set(Pace {
                    last_fast: now,
                    ..Pace::default()
                });
                return glib::ControlFlow::Continue;
            };
            let seconds = (now - then).max(1) as f64 / 1e6;
            let mut current = pace.get();
            let rows = current.step(now, (value - from).abs() / seconds);
            pace.set(current);
            match rows {
                Rows::AsTheyAre => {}
                Rows::Rest => set_reacting(scroller, false),
                Rows::React => {
                    set_reacting(scroller, true);
                    this.tick.take();
                    return glib::ControlFlow::Break;
                }
            }
            glib::ControlFlow::Continue
        });
        self.tick.set(Some(id));
    }

    pub fn end(&self) {
        if let Some(tick) = self.tick.take() {
            tick.remove();
        }
        if let Some(scroller) = self.scroller.upgrade() {
            set_reacting(&scroller, true);
        }
    }
}

/// The list itself keeps getting the scrolling.
fn set_reacting(scroller: &gtk::ScrolledWindow, reacts: bool) {
    if let Some(content) = scroller.child().filter(|it| it.can_target() != reacts) {
        content.set_can_target(reacts);
        // Only a window that lays itself out looks again at what is under a resting pointer.
        // Without it the next click would miss the row.
        if let Some(window) = scroller.root() {
            window.queue_allocate();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: i64 = 16_667;

    fn last(speeds: &[f64]) -> Rows {
        let mut pace = Pace::default();
        speeds
            .iter()
            .zip(1..)
            .map(|(&speed, at)| pace.step(at * FRAME, speed))
            .last()
            .unwrap_or(Rows::AsTheyAre)
    }

    #[test]
    fn rows_rest_only_once_the_list_keeps_moving_fast() {
        assert_eq!(last(&[2000.0; 3]), Rows::AsTheyAre);
        assert_eq!(last(&[2000.0; 7]), Rows::Rest);
    }

    #[test]
    fn a_frame_without_movement_changes_nothing() {
        let mut speeds = [2000.0; 9];
        speeds[7] = 0.0;
        assert_eq!(last(&speeds[..8]), Rows::AsTheyAre);
        assert_eq!(last(&speeds), Rows::Rest);
    }

    #[test]
    fn rows_react_again_at_the_slow_end() {
        let mut speeds = vec![2000.0; 9];
        speeds.extend([100.0; 6]);
        assert_eq!(last(&speeds), Rows::React);
    }
}
