//! Whose turn it is to load: what is on the screen first, then what is closest to it.
//! A list keeps about 200 rows, and TDLib downloads what was asked for last first, which is
//! the row farthest from the screen.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::future::Future;
use std::iter::successors;
use std::rc::Rc;
use std::time::Duration;

use relm4::gtk::{self, glib, prelude::*};
use relm4::tokio::sync::oneshot;

use super::frame_log;

/// Right after a frame is drawn (120), before everything that waits for the app to be idle
/// (200): while something moves it hardly ever is.
const AFTER_FRAME: i32 = 130;
/// Rows farther than this from the screen wait until the user comes closer.
const REACH: usize = 20;
/// Between two looks at the rows while a list scrolls.
const SCROLL_PAUSE: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Load {
    /// Of a picture that is on this computer.
    Decode,
    Picture,
    /// A video, a voice message or any other file, for later.
    File,
}

impl Load {
    pub const ALL: [Self; 3] = [Self::Decode, Self::Picture, Self::File];

    /// How many run at once. Without a connection downloads don't end, so each kind has
    /// places of its own.
    const fn places(self) -> usize {
        match self {
            Self::Decode => 4,
            Self::Picture => 8,
            Self::File => 3,
        }
    }
}

/// One of the places. The next load starts once it is dropped.
pub struct Turn(Load);

impl Drop for Turn {
    fn drop(&mut self) {
        RUNNING.with_borrow_mut(|running| running[self.0 as usize] -= 1);
        if self.0 == Load::Decode {
            frame_log::milestone("first picture", "");
        }
        look_soon();
    }
}

/// A widget that waits. Told from others by its address: hundreds wait, and asking each weak
/// reference for its widget took longer than all the rest of a new row.
struct Place {
    address: usize,
    widget: glib::WeakRef<gtk::Widget>,
}

impl Place {
    fn new(widget: &gtk::Widget) -> Self {
        Self {
            address: address_of(widget),
            widget: widget.downgrade(),
        }
    }
}

fn address_of(widget: &gtk::Widget) -> usize {
    widget.as_ptr() as usize
}

struct Waiting {
    load: Load,
    file_id: i32,
    /// Empty for something outside of lists that has to come at once.
    widgets: Vec<Place>,
    is_urgent: bool,
    starts: Vec<oneshot::Sender<Rc<Turn>>>,
}

impl Waiting {
    fn forget(&mut self, widget: &gtk::Widget) {
        let address = address_of(widget);
        self.widgets.retain(|place| place.address != address);
    }

    fn forget_gone(&mut self) {
        self.widgets
            .retain(|place| place.widget.upgrade().is_some());
    }

    fn is_wanted(&self) -> bool {
        self.is_urgent || !self.widgets.is_empty()
    }
}

thread_local! {
    static WAITING: RefCell<Vec<Waiting>> = const { RefCell::new(Vec::new()) };
    static RUNNING: RefCell<[usize; Load::ALL.len()]> = RefCell::default();
    static LISTS: RefCell<Vec<glib::WeakRef<gtk::ListBase>>> = const { RefCell::new(Vec::new()) };
    /// How many of each kind began since the app started.
    static BEGUN: RefCell<[usize; Load::ALL.len()]> = RefCell::default();
    static LOOKS_SOON: Cell<bool> = const { Cell::new(false) };
    static LOOKS_LATER: Cell<bool> = const { Cell::new(false) };
}

/// Waits until it is the turn of `file_id`, which `widget` shows. `None` when the widget
/// went on to something else before that.
pub fn wait(
    load: Load,
    file_id: i32,
    widget: Option<&gtk::Widget>,
) -> impl Future<Output = Option<Rc<Turn>>> + use<> {
    let (start, started) = oneshot::channel();
    WAITING.with_borrow_mut(|waiting| {
        let is_same = |it: &&mut Waiting| it.load == load && it.file_id == file_id;
        let place = match waiting.iter_mut().find(is_same) {
            Some(place) => place,
            None => waiting.push_mut(Waiting {
                load,
                file_id,
                widgets: Vec::new(),
                is_urgent: false,
                starts: Vec::new(),
            }),
        };
        match widget {
            Some(widget) => {
                place.forget(widget);
                place.widgets.push(Place::new(widget));
            }
            None => place.is_urgent = true,
        }
        place.starts.push(start);
    });
    look_soon();
    async move { started.await.ok() }
}

/// `widget` shows something else from now on: what only it waited for isn't loaded.
pub fn leave(widget: &gtk::Widget, loads: &[Load]) {
    WAITING.with_borrow_mut(|waiting| {
        for place in waiting.iter_mut().filter(|it| loads.contains(&it.load)) {
            place.forget(widget);
        }
        waiting.retain(Waiting::is_wanted);
    });
}

/// Once the lists have their layout: until then all new rows count as shown.
fn look_soon() {
    if !LOOKS_SOON.replace(true) {
        glib::idle_add_local_full(AFTER_FRAME.into(), || {
            LOOKS_SOON.set(false);
            start_next();
            glib::ControlFlow::Break
        });
    }
}

fn look_later() {
    if !LOOKS_LATER.replace(true) {
        glib::timeout_add_local_once(SCROLL_PAUSE, || {
            LOOKS_LATER.set(false);
            look_soon();
        });
    }
}

fn start_next() {
    let _step = frame_log::step("turns");
    let next = WAITING.with_borrow_mut(|waiting| {
        waiting.iter_mut().for_each(Waiting::forget_gone);
        waiting.retain(Waiting::is_wanted);
        let mut rows = Rows::default();
        let mut next = Vec::new();
        for load in Load::ALL {
            let free = load.places() - RUNNING.with_borrow(|running| running[load as usize]);
            if free == 0 {
                continue;
            }
            let mut near: Vec<(usize, usize)> = (0..waiting.len())
                .filter(|&index| waiting[index].load == load)
                .filter_map(|index| Some((rows.distance_of(&waiting[index])?, index)))
                .collect();
            near.sort_unstable();
            next.extend(near.into_iter().take(free).map(|(_, index)| index));
        }
        next.sort_unstable();
        let started: Vec<Waiting> = next.iter().rev().map(|&at| waiting.remove(at)).collect();
        started
    });

    if next.is_empty() {
        note_pictures();
    }
    for place in next {
        BEGUN.with_borrow_mut(|begun| begun[place.load as usize] += 1);
        RUNNING.with_borrow_mut(|running| running[place.load as usize] += 1);
        let turn = Rc::new(Turn(place.load));
        for start in place.starts {
            // Whoever stopped waiting drops its share of the turn with this.
            let _ = start.send(turn.clone());
        }
    }
}

/// How many pictures from this computer began to load since the app started.
pub fn decoded() -> usize {
    BEGUN.with_borrow(|begun| begun[Load::Decode as usize])
}

/// Whether one is loading or about to.
pub fn is_decoding() -> bool {
    RUNNING.with_borrow(|running| running[Load::Decode as usize] > 0) || LOOKS_SOON.get()
}

/// Nothing within reach waits any more.
fn note_pictures() {
    let count = |of: &RefCell<[usize; Load::ALL.len()]>| {
        let of = of.borrow();
        (of[Load::Decode as usize], of[Load::Picture as usize])
    };
    let (decoded, downloaded) = BEGUN.with(count);
    if RUNNING.with(count) == (0, 0) && decoded + downloaded > 0 {
        let detail = format_args!(" ({decoded} from disk, {downloaded} asked for)");
        frame_log::milestone("pictures", detail);
    }
}

/// How far the rows of the lists are from the screen, asked once for all that wait.
#[derive(Default)]
struct Rows(HashMap<gtk::ListBase, HashMap<gtk::Widget, usize>>);

impl Rows {
    /// `None` when it is out of reach.
    fn distance_of(&mut self, place: &Waiting) -> Option<usize> {
        if place.is_urgent {
            return Some(0);
        }
        let widgets = place.widgets.iter().filter_map(|it| it.widget.upgrade());
        let nearest = widgets.filter_map(|widget| self.distance(&widget)).min()?;
        (nearest <= REACH).then_some(nearest)
    }

    fn distance(&mut self, widget: &gtk::Widget) -> Option<usize> {
        let parents = successors(Some(widget.clone()), WidgetExt::parent);
        let in_list = parents.into_iter().find_map(|it| {
            let list = it.parent().and_downcast::<gtk::ListBase>()?;
            Some((it, list))
        });
        let Some((row, list)) = in_list else {
            return Some(0);
        };
        // What the user sees first; a folder that isn't shown after all others.
        if !list.is_mapped() {
            return Some(REACH);
        }
        let rows = self.0.entry(list).or_insert_with_key(|list| {
            follow(list);
            rows_from_screen(list.upcast_ref())
        });
        rows.get(&row).copied()
    }
}

/// How many rows each row of a list is away from the screen. A list hides those that are not
/// on it.
pub fn rows_from_screen(list: &gtk::Widget) -> HashMap<gtk::Widget, usize> {
    let rows: Vec<gtk::Widget> = successors(list.first_child(), WidgetExt::next_sibling).collect();
    let shown: Vec<bool> = rows.iter().map(WidgetExt::is_child_visible).collect();
    rows.into_iter().zip(distances(&shown)).collect()
}

fn distances(shown: &[bool]) -> impl Iterator<Item = usize> + use<> {
    let first = shown.iter().position(|it| *it).unwrap_or(0);
    let last = shown.iter().rposition(|it| *it).unwrap_or(shown.len());
    (0..shown.len()).map(move |index| first.saturating_sub(index) + index.saturating_sub(last))
}

/// Looks again when the list moves: rows come into reach.
fn follow(list: &gtk::ListBase) {
    let is_new = LISTS.with_borrow_mut(|lists| {
        lists.retain(|it| it.upgrade().is_some());
        let is_new = lists.iter().all(|it| it.upgrade().as_ref() != Some(list));
        if is_new {
            lists.push(list.downgrade());
        }
        is_new
    });
    let along = match list.orientation() {
        gtk::Orientation::Horizontal => list.hadjustment(),
        _ => list.vadjustment(),
    };
    if let Some(along) = along.filter(|_| is_new) {
        along.connect_value_changed(|_| {
            if WAITING.with_borrow(|waiting| !waiting.is_empty()) {
                look_later();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::distances;

    #[test]
    fn rows_count_from_the_edge_of_the_screen() {
        let shown = [false, false, true, true, false];
        assert_eq!(distances(&shown).collect::<Vec<_>>(), [2, 1, 0, 0, 1]);
        // Before a list has its layout.
        assert_eq!(distances(&[false; 3]).collect::<Vec<_>>(), [0, 0, 0]);
    }
}
