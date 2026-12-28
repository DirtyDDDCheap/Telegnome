//! With `GGRAM_FRAME_LOG` set, says what late frames were spent on while a chat scrolls:
//! times and names of our own steps, nothing of what is in the messages. It also says how
//! long the start took.

use std::cell::{Cell, RefCell};
use std::fmt::Display;
use std::rc::Rc;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use relm4::gtk::{self, prelude::*};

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

#[derive(Clone, Copy)]
struct Frame {
    start: Instant,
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
            laid_out: now,
            end: now,
        });
        let current = Rc::new(Cell::new(last.get()));
        let tally = Cell::new((0_u32, 0_u32));
        clock.connect_before_paint({
            let current = current.clone();
            move |_| {
                let now = Instant::now();
                current.set(Frame {
                    start: now,
                    laid_out: now,
                    end: now,
                });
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
            let (frames, late) = tally.get();
            if !is_scrolling {
                if frames > 30 {
                    eprintln!("frames: scrolled for {frames}, {late} late");
                }
                tally.set((0, 0));
                return;
            }
            let gap = frame.end - previous.end;
            let is_late = gap > LATE && frames > 0;
            tally.set((frames + 1, late + u32::from(is_late)));
            if is_late {
                report(gap, frame, &steps);
            }
        });
    });
}

fn report(gap: Duration, frame: Frame, steps: &[(&'static str, u32, Duration)]) {
    let ms = |time: Duration| time.as_secs_f64() * 1e3;
    eprintln!(
        "frames: {:.0} ms, layout {:.1}, paint {:.1} | {}",
        ms(gap),
        ms(frame.laid_out - frame.start),
        ms(frame.end - frame.laid_out),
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
