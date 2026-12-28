//! With `GGRAM_FRAME_LOG` set, says what late frames were spent on while a chat scrolls:
//! times and names of our own steps, nothing of what is in the messages. It also says how
//! long the start took.

use std::cell::{Cell, RefCell};
use std::fmt::Display;
use std::rc::Rc;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use relm4::gtk::{self, glib, prelude::*};

static IS_ON: LazyLock<bool> = LazyLock::new(|| std::env::var_os("GGRAM_FRAME_LOG").is_some());

static START: LazyLock<Instant> = LazyLock::new(Instant::now);
static REACHED: Mutex<Vec<&str>> = Mutex::new(Vec::new());

/// Longer than one frame of a 60 Hz screen, with some room.
const LATE: Duration = Duration::from_millis(25);
/// A scroll that paused for longer than this has ended.
const PAUSE: Duration = Duration::from_millis(60);

thread_local! {
    static STEPS: RefCell<Vec<(&'static str, u32, Duration)>> = const { RefCell::new(Vec::new()) };
    static SCROLLED: Cell<Option<Instant>> = const { Cell::new(None) };
    static HELD: Cell<(Duration, Duration)> = const { Cell::new((Duration::ZERO, Duration::ZERO)) };
}

/// The app starts now.
pub fn start() {
    LazyLock::force(&START);
}

/// The start got as far as `name`. Only the first time counts.
pub fn milestone(name: &'static str, detail: impl Display) {
    if !*IS_ON {
        return;
    }
    let mut reached = REACHED.lock().unwrap_or_else(PoisonError::into_inner);
    if !reached.contains(&name) {
        reached.push(name);
        eprintln!(
            "start: {name} after {} ms{detail}",
            START.elapsed().as_millis()
        );
    }
}

/// Counts the time until it is dropped as spent on `name`.
pub struct Step(Option<(&'static str, Instant)>);

pub fn step(name: &'static str) -> Step {
    Step(IS_ON.then(|| (name, Instant::now())))
}

impl Drop for Step {
    fn drop(&mut self) {
        let Some((name, start)) = self.0 else {
            return;
        };
        let spent = start.elapsed();
        STEPS.with_borrow_mut(|steps| {
            if let Some((_, count, sum)) = steps.iter_mut().find(|(it, ..)| *it == name) {
                *count += 1;
                *sum += spent;
            } else {
                steps.push((name, 1, spent));
            }
        });
    }
}

pub fn scrolled() {
    if *IS_ON {
        SCROLLED.set(Some(Instant::now()));
    }
}

/// A scroll wants to go on, but the list has nothing more there yet: up or down.
pub fn held(is_up: bool, time: Duration) {
    if !*IS_ON {
        return;
    }
    let (up, down) = HELD.get();
    if up.is_zero() && down.is_zero() {
        glib::timeout_add_local_once(Duration::from_secs(1), || {
            let (up, down) = HELD.take();
            let (up, down) = (up.as_millis(), down.as_millis());
            eprintln!("frames: held up for {up} ms at the top, {down} ms at the bottom");
        });
    }
    HELD.set(if is_up {
        (up + time, down)
    } else {
        (up, down + time)
    });
}

/// How long this thread has run, and how long it was ready but had to wait for a processor.
#[derive(Clone, Copy, Default)]
struct Processor {
    ran: Duration,
    waited: Duration,
}

impl Processor {
    fn now() -> Self {
        let text = std::fs::read_to_string("/proc/thread-self/schedstat").unwrap_or_default();
        let mut times = text
            .split_whitespace()
            .map(|time| Duration::from_nanos(time.parse().unwrap_or(0)));
        Self {
            ran: times.next().unwrap_or_default(),
            waited: times.next().unwrap_or_default(),
        }
    }
}

/// The middle and the longest but one in twenty.
fn spread(times: &mut [Duration]) -> String {
    times.sort_unstable();
    let at = |share: f64| {
        let index = (times.len() as f64 * share) as usize;
        times
            .get(index)
            .map_or(0.0, |time| time.as_secs_f64() * 1e3)
    };
    format!("{:.1}/{:.1}", at(0.5), at(0.95))
}

fn count_mapped(widget: &gtk::Widget) -> usize {
    let children = std::iter::successors(widget.first_child(), WidgetExt::next_sibling);
    1 + children
        .filter(WidgetExt::is_mapped)
        .map(|child| count_mapped(&child))
        .sum::<usize>()
}

/// All frames of one scroll.
#[derive(Default)]
struct Scroll {
    late: u32,
    updates: Vec<Duration>,
    layouts: Vec<Duration>,
    paints: Vec<Duration>,
}

#[derive(Clone, Copy)]
struct Frame {
    start: Instant,
    updated: Instant,
    laid_out: Instant,
    end: Instant,
}

pub fn follow(window: &impl IsA<gtk::Widget>) {
    if !*IS_ON {
        return;
    }
    window.connect_realize(|window| {
        let Some(clock) = WidgetExt::frame_clock(window) else {
            return;
        };
        let now = Instant::now();
        let last = Cell::new(Frame {
            start: now,
            updated: now,
            laid_out: now,
            end: now,
        });
        let current = Rc::new(Cell::new(last.get()));
        let scroll = RefCell::new(Scroll::default());
        let processor = Cell::new(Processor::default());
        let window = window.downgrade();
        clock.connect_before_paint({
            let current = current.clone();
            move |_| {
                let now = Instant::now();
                current.set(Frame {
                    start: now,
                    updated: now,
                    laid_out: now,
                    end: now,
                });
            }
        });
        // After the handlers of all animations, which are connected later than this one.
        clock.connect_local("update", true, {
            let current = current.clone();
            move |_| {
                current.set(Frame {
                    updated: Instant::now(),
                    ..current.get()
                });
                None
            }
        });
        clock.connect_layout({
            let current = current.clone();
            move |_| {
                current.set(Frame {
                    laid_out: Instant::now(),
                    ..current.get()
                })
            }
        });
        clock.connect_after_paint(move |_| {
            milestone(
                "window",
                format_args!(" | {}", names(&STEPS.with_borrow(Vec::clone))),
            );
            let frame = Frame {
                end: Instant::now(),
                ..current.get()
            };
            let previous = last.replace(frame);
            let steps = STEPS.take();
            let is_scrolling = SCROLLED
                .get()
                .is_some_and(|at| at >= previous.start && frame.end - at < PAUSE);
            if !is_scrolling {
                let ended = scroll.take();
                if ended.layouts.len() > 30 {
                    let widgets = window
                        .upgrade()
                        .map_or(0, |it| count_mapped(it.upcast_ref()));
                    summarize(ended, widgets);
                }
                return;
            }
            let now = Processor::now();
            let before = processor.replace(now);
            let mut scroll = scroll.borrow_mut();
            let gap = frame.end - previous.end;
            let is_late = gap > LATE && !scroll.layouts.is_empty();
            scroll.late += u32::from(is_late);
            scroll.updates.push(frame.updated - frame.start);
            scroll.layouts.push(frame.laid_out - frame.updated);
            scroll.paints.push(frame.end - frame.laid_out);
            if is_late {
                let spent = Processor {
                    ran: now.ran.saturating_sub(before.ran),
                    waited: now.waited.saturating_sub(before.waited),
                };
                report(gap, frame, spent, &steps);
            }
        });
    });
}

fn summarize(mut scroll: Scroll, widgets: usize) {
    eprintln!(
        "frames: scrolled for {}, {} late | update {}, layout {}, paint {} | {widgets} widgets",
        scroll.layouts.len(),
        scroll.late,
        spread(&mut scroll.updates),
        spread(&mut scroll.layouts),
        spread(&mut scroll.paints),
    );
}

fn report(gap: Duration, frame: Frame, spent: Processor, steps: &[(&'static str, u32, Duration)]) {
    let ms = |time: Duration| time.as_secs_f64() * 1e3;
    eprintln!(
        "frames: {:.0} ms, update {:.1}, layout {:.1}, paint {:.1}, ran {:.1}, waited {:.1} | {}",
        ms(gap),
        ms(frame.updated - frame.start),
        ms(frame.laid_out - frame.updated),
        ms(frame.end - frame.laid_out),
        ms(spent.ran),
        ms(spent.waited),
        names(steps)
    );
}

fn names(steps: &[(&'static str, u32, Duration)]) -> String {
    let steps: Vec<String> = steps
        .iter()
        .map(|(name, count, time)| format!("{name} ×{count} {:.1}", time.as_secs_f64() * 1e3))
        .collect();
    steps.join(", ")
}
