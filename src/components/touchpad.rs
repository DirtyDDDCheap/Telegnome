//! Touchpad scrolling at the speed of Telegram Desktop, in every list of every window.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::{gdk, gio, glib};

use crate::components::glide::Glide;
use crate::libs::frame_log;

/// Pixels per unit of finger movement. Measured on Telegram Desktop 7.5 (Wayland).
pub const SPEED: f64 = 6.0;
/// What GtkScrolledWindow moves by itself (`MAGIC_SCROLL_FACTOR`).
const GTK_SPEED: f64 = 2.5;

/// Milliseconds before the fingers leave that the glide's speed is measured over, as in Telegram
/// Desktop.
const RELEASE: u32 = 150;

const CONTROLLER: &str = "quick-touchpad";

/// The fingers on one list.
#[derive(Default)]
pub struct Fingers {
    /// Whether they are over this list and not over one inside it.
    is_here: Cell<bool>,
    /// When they moved and by how much.
    moves: RefCell<Vec<(u32, f64)>>,
}

impl Fingers {
    /// Units per second as they leave. None when the glide isn't this list's.
    pub fn release(&self, time: u32) -> Option<f64> {
        let moves = self.moves.take();
        self.is_here.get().then(|| speed_of(&moves, time))
    }

    fn moved(&self, time: u32, way: f64) {
        let mut moves = self.moves.borrow_mut();
        moves.retain(|(at, _)| time.wrapping_sub(*at) <= RELEASE);
        moves.push((time, way));
    }
}

/// The first move only tells when the measured time begins.
fn speed_of(moves: &[(u32, f64)], now: u32) -> f64 {
    let recent = moves
        .iter()
        .position(|(at, _)| now.wrapping_sub(*at) <= RELEASE)
        .map_or(&[][..], |first| &moves[first..]);
    let Some((first, rest)) = recent.split_first() else {
        return 0.0;
    };
    let time = now.wrapping_sub(first.0);
    if time == 0 {
        return 0.0;
    }
    let way: f64 = match rest {
        [] => first.1,
        _ => rest.iter().map(|(_, way)| way).sum(),
    };
    way * 1000.0 / f64::from(time)
}

/// Lists get their speed and glide when the fingers first scroll over them.
pub fn quicken_all_windows() {
    let windows = gtk::Window::toplevels();
    for window in windows.iter::<gtk::Widget>().flatten() {
        quicken_lists_in(&window);
    }
    windows.connect_items_changed(|windows, position, _, added| {
        for window in added_items(windows, position, added) {
            quicken_lists_in(&window);
        }
    });
}

fn added_items(
    windows: &gio::ListModel,
    position: u32,
    added: u32,
) -> impl Iterator<Item = gtk::Widget> {
    (position..position + added).filter_map(|at| windows.item(at).and_downcast())
}

fn quicken_lists_in(window: &gtk::Widget) {
    let scroll = capturing_scroll(gtk::EventControllerScrollFlags::VERTICAL);
    scroll.connect_scroll_begin(|scroll| {
        if let Some(list) = list_under(scroll)
            && !is_quick(&list)
        {
            Glide::install(&list);
        }
    });
    window.add_controller(scroll);
}

fn capturing_scroll(flags: gtk::EventControllerScrollFlags) -> gtk::EventControllerScroll {
    gtk::EventControllerScroll::builder()
        .flags(flags)
        .propagation_phase(gtk::PropagationPhase::Capture)
        .build()
}

fn is_quick(list: &gtk::ScrolledWindow) -> bool {
    list.observe_controllers()
        .iter::<glib::Object>()
        .flatten()
        .filter_map(|controller| controller.downcast::<gtk::EventController>().ok())
        .any(|controller| controller.name().as_deref() == Some(CONTROLLER))
}

/// Adds to what GTK moves the list. The controller also tells when a glide begins.
pub fn quicken(list: &gtk::ScrolledWindow) -> (gtk::EventControllerScroll, Rc<Fingers>) {
    let scroll = capturing_scroll(
        gtk::EventControllerScrollFlags::VERTICAL | gtk::EventControllerScrollFlags::KINETIC,
    );
    scroll.set_name(Some(CONTROLLER));
    let fingers = Rc::new(Fingers::default());
    let here = fingers.clone();
    scroll.connect_scroll_begin(move |scroll| {
        let list = list_under(scroll).map(|list| list.upcast());
        here.is_here.set(list == scroll.widget());
        here.moves.take();
    });
    let here = fingers.clone();
    scroll.connect_scroll(move |scroll, _, dy| {
        // GTK scrolls sideways with Shift, and Ctrl is for zooming.
        if scroll
            .current_event_state()
            .intersects(gdk::ModifierType::SHIFT_MASK | gdk::ModifierType::CONTROL_MASK)
        {
            here.is_here.set(false);
        }
        if here.is_here.get()
            && scroll.unit() == gdk::ScrollUnit::Surface
            && let Some(list) = scroll.widget().and_downcast::<gtk::ScrolledWindow>()
        {
            frame_log::scrolled();
            here.moved(scroll.current_event_time(), dy);
            let adjustment = list.vadjustment();
            adjustment.set_value(adjustment.value() + dy * (SPEED - GTK_SPEED));
        }
        glib::Propagation::Proceed
    });
    list.add_controller(scroll.clone());
    (scroll, fingers)
}

/// The innermost list under the pointer that scrolls up and down. None over what uses the
/// scrolling itself.
fn list_under(scroll: &gtk::EventControllerScroll) -> Option<gtk::ScrolledWindow> {
    let (native, x, y) = pointer_of(scroll)?;
    let picked = native.pick(x, y, gtk::PickFlags::DEFAULT);
    for widget in std::iter::successors(picked, |widget| widget.parent()) {
        if widget.is::<gtk::Range>() || widget.is::<libshumate::Map>() {
            return None;
        }
        if let Ok(list) = widget.downcast::<gtk::ScrolledWindow>()
            && scrolls_down(&list)
        {
            return Some(list);
        }
    }
    None
}

/// Where the pointer is in its window or popover. Scroll events have no position of their own.
pub fn pointer_of(scroll: &gtk::EventControllerScroll) -> Option<(gtk::Native, f64, f64)> {
    let event = scroll.current_event()?;
    let surface = event.surface()?;
    // Not the event's own device: GTK crashes when it is asked where a touchpad is.
    let pointer = event.device()?.seat().pointer()?;
    let (x, y, _) = surface.device_position(&pointer)?;
    let native = gtk::Native::for_surface(&surface)?;
    let (left, top) = native.surface_transform();
    Some((native, x - left, y - top))
}

fn scrolls_down(list: &gtk::ScrolledWindow) -> bool {
    let adjustment = list.vadjustment();
    list.vscrollbar_policy() != gtk::PolicyType::Never
        && adjustment.upper() - adjustment.lower() > adjustment.page_size()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_steady_swipe_leaves_at_its_speed() {
        let moves: Vec<_> = (0..10).map(|at| (at * 10, 2.0)).collect();
        assert_eq!(speed_of(&moves, 90), 200.0);
    }

    #[test]
    fn resting_before_the_fingers_leave_slows_the_glide() {
        let moves: Vec<_> = (0..10).map(|at| (at * 10, 2.0)).collect();
        assert!(speed_of(&moves, 140) < 150.0);
        assert_eq!(speed_of(&moves, 400), 0.0);
    }

    #[test]
    fn only_the_end_of_a_long_swipe_counts() {
        let slow = (0..50).map(|at| (at * 10, 1.0));
        let fast = (50..70).map(|at| (at * 10, 5.0));
        let moves: Vec<_> = slow.chain(fast).collect();
        assert_eq!(speed_of(&moves, 690), 500.0);
    }

    #[test]
    fn a_single_move_counts_itself() {
        assert_eq!(speed_of(&[(0, 3.0)], 10), 300.0);
        assert_eq!(speed_of(&[(5, 3.0)], 5), 0.0);
        assert_eq!(speed_of(&[], 5), 0.0);
    }
}
