//! Sideways swipes with two fingers on a touchpad or one on a touchscreen.

mod back;
mod folding;
mod slide;
mod sliding;

use std::cell::Cell;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::{gdk, glib, graphene};

use crate::components::touchpad;

pub use back::{install as install_back, show_mark};
pub use slide::Slide;
pub use sliding::Sliding;

/// What GTK multiplies the way of the fingers by when it scrolls.
const TOUCHPAD_FACTOR: f64 = 2.5;
/// Pixels before it is clear where a swipe goes.
const UNDECIDED: f64 = 12.0;
/// How much more sideways than up or down it has to be.
const SLANT: f64 = 1.3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    /// The fingers and the content move to the left.
    Left,
    Right,
}

/// What a swipe moves.
pub trait Swiped {
    /// Whether a swipe that begins at a point of the widget does something here.
    fn begin(&self, way: Way, x: f64, y: f64) -> bool;
    /// How far the fingers are from where they began, negative to the left.
    fn moved(&self, offset: f64);
    fn end(&self);
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Track {
    Idle,
    Undecided {
        x: f64,
        y: f64,
    },
    Swiping(f64),
    /// Up and down, or a way that does nothing.
    Ignored,
}

#[derive(Debug, PartialEq)]
enum Step {
    Wait,
    Decide(Way, f64),
    Move(f64),
    Ignore,
}

impl Track {
    fn step(self, dx: f64, dy: f64) -> (Self, Step) {
        match self {
            Self::Ignored => (self, Step::Ignore),
            Self::Swiping(offset) => {
                let offset = offset + dx;
                (Self::Swiping(offset), Step::Move(offset))
            }
            Self::Idle => Self::Undecided { x: 0.0, y: 0.0 }.step(dx, dy),
            Self::Undecided { x, y } => {
                let (x, y) = (x + dx, y + dy);
                if x.hypot(y) < UNDECIDED {
                    (Self::Undecided { x, y }, Step::Wait)
                } else if x.abs() > y.abs() * SLANT {
                    let way = if x < 0.0 { Way::Left } else { Way::Right };
                    // From here on, or the content would jump.
                    let offset = x.signum() * (x.abs() - UNDECIDED).max(0.0);
                    (Self::Swiping(offset), Step::Decide(way, offset))
                } else {
                    (Self::Ignored, Step::Ignore)
                }
            }
        }
    }
}

struct Swipe<S> {
    track: Cell<Track>,
    target: S,
}

impl<S: Swiped> Swipe<S> {
    /// Whether the swipe is this one's.
    fn go(&self, delta: (f64, f64), start: impl FnOnce() -> Option<(f64, f64)>) -> bool {
        let (track, step) = self.track.get().step(delta.0, delta.1);
        self.track.set(track);
        match step {
            Step::Wait | Step::Ignore => false,
            Step::Move(offset) => {
                self.target.moved(offset);
                true
            }
            Step::Decide(way, offset) => {
                if start().is_some_and(|(x, y)| self.target.begin(way, x, y)) {
                    self.target.moved(offset);
                    true
                } else {
                    self.track.set(Track::Ignored);
                    false
                }
            }
        }
    }

    fn finish(&self) {
        if let Track::Swiping(_) = self.track.replace(Track::Idle) {
            self.target.end();
        }
    }
}

pub fn install(area: &impl IsA<gtk::Widget>, target: impl Swiped + 'static) {
    let swipe = Rc::new(Swipe {
        track: Cell::new(Track::Idle),
        target,
    });

    // Before the list, which would scroll up and down meanwhile.
    let scroll = gtk::EventControllerScroll::builder()
        .flags(gtk::EventControllerScrollFlags::BOTH_AXES)
        .propagation_phase(gtk::PropagationPhase::Capture)
        .build();
    let this = swipe.clone();
    scroll.connect_scroll_begin(move |_| this.finish());
    let this = swipe.clone();
    scroll.connect_scroll(move |scroll, dx, dy| {
        if scroll.unit() != gdk::ScrollUnit::Surface {
            return glib::Propagation::Proceed;
        }
        let delta = (-dx * TOUCHPAD_FACTOR, -dy * TOUCHPAD_FACTOR);
        if this.go(delta, || pointer_in(scroll)) {
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });
    let this = swipe.clone();
    scroll.connect_scroll_end(move |_| this.finish());
    area.add_controller(scroll);

    let drag = gtk::GestureDrag::builder()
        .touch_only(true)
        .propagation_phase(gtk::PropagationPhase::Capture)
        .build();
    let last = Rc::new(Cell::new((0.0, 0.0)));
    let (this, from) = (swipe.clone(), last.clone());
    drag.connect_drag_begin(move |_, _, _| {
        this.finish();
        from.set((0.0, 0.0));
    });
    let this = swipe.clone();
    drag.connect_drag_update(move |drag, x, y| {
        let from = last.replace((x, y));
        if this.go((x - from.0, y - from.1), || drag.start_point()) {
            drag.set_state(gtk::EventSequenceState::Claimed);
        }
    });
    drag.connect_drag_end(move |_, _, _| swipe.finish());
    area.add_controller(drag);
}

fn pointer_in(controller: &gtk::EventControllerScroll) -> Option<(f64, f64)> {
    let area = controller.widget()?;
    let (native, x, y) = touchpad::pointer_of(controller)?;
    let point = graphene::Point::new(x as f32, y as f32);
    let place = native.compute_point(&area, &point)?;
    Some((f64::from(place.x()), f64::from(place.y())))
}

/// Whether something under the point scrolls sideways itself.
pub fn is_over_wide_content(area: &gtk::Widget, x: f64, y: f64) -> bool {
    let picked = area.pick(x, y, gtk::PickFlags::DEFAULT);
    std::iter::successors(picked, |widget| widget.parent())
        .take_while(|widget| widget != area)
        .filter_map(|widget| widget.downcast::<gtk::ScrolledWindow>().ok())
        .any(|scroller| {
            let across = scroller.hadjustment();
            scroller.hscrollbar_policy() != gtk::PolicyType::Never
                && across.upper() - across.lower() > across.page_size() + 1.0
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps(deltas: &[(f64, f64)]) -> Vec<Step> {
        let mut track = Track::Idle;
        deltas
            .iter()
            .map(|&(dx, dy)| {
                let (next, step) = track.step(dx, dy);
                track = next;
                step
            })
            .collect()
    }

    #[test]
    fn decides_once_it_is_clear() {
        assert_eq!(
            steps(&[(-6.0, 1.0), (-10.0, 0.0), (-4.0, 30.0)]),
            [Step::Wait, Step::Decide(Way::Left, -4.0), Step::Move(-8.0)]
        );
    }

    #[test]
    fn leaves_scrolling_alone() {
        assert_eq!(
            steps(&[(2.0, 11.0), (1.0, 9.0), (80.0, 0.0)]),
            [Step::Wait, Step::Ignore, Step::Ignore]
        );
        assert_eq!(steps(&[(10.0, 9.0)]), [Step::Ignore]);
    }
}
