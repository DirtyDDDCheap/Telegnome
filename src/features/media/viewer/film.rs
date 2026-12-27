//! A video that plays. It outlives the page that shows it: a small window can take it over.

use std::cell::{Cell, OnceCell, RefCell};
use std::path::Path;
use std::rc::{Rc, Weak};
use std::time::Duration;

use gettextrs::gettext;
use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::{gdk, glib};

use crate::components::sound_controls::RATES;
use crate::features::player;
use crate::libs::sound::{Event, Pictures, Sound, screen_sink};
use crate::modules::preferences;

/// How often the time and the slider move on.
const TICK: Duration = Duration::from_millis(100);

type Watcher = Box<dyn Fn() -> bool>;

pub struct Film {
    pub file_id: i32,
    pub paintable: gdk::Paintable,
    /// A GIF: it has no sound either.
    pub is_looped: bool,
    sound: Sound,
    is_playing: Cell<bool>,
    is_ticking: Cell<bool>,
    is_over: Cell<bool>,
    /// The player answers one jump after the other; only the last of the others counts.
    is_jumping: Cell<bool>,
    target: Cell<Option<Duration>>,
    watchers: RefCell<Vec<Watcher>>,
    /// Keeps the screen on.
    inhibitor: Cell<Option<u32>>,
}

impl Film {
    /// `on_failed` runs when GStreamer can't play the file (a missing codec).
    pub fn open(
        file_id: i32,
        path: &str,
        is_looped: bool,
        start: Option<Duration>,
        on_failed: impl Fn() + 'static,
    ) -> Option<Rc<Self>> {
        let rate = if is_looped { 1.0 } else { rate() };
        Self::open_at(rate, file_id, path, is_looped, start, on_failed)
    }

    /// At normal speed, and of no file that Telegram knows.
    pub fn open_to_cut(path: &str, start: Option<Duration>) -> Option<Rc<Self>> {
        Self::open_at(1.0, 0, path, false, start, || {})
    }

    fn open_at(
        rate: f64,
        file_id: i32,
        path: &str,
        is_looped: bool,
        start: Option<Duration>,
        on_failed: impl Fn() + 'static,
    ) -> Option<Rc<Self>> {
        let (sink, paintable) = screen_sink()?;
        let this: Rc<OnceCell<Weak<Self>>> = Rc::default();
        let film = this.clone();
        let sound = Sound::open(
            Path::new(path),
            rate,
            Pictures::To(sink),
            move |event| match film.get().and_then(Weak::upgrade) {
                Some(_) if event == Event::Failed => on_failed(),
                Some(film) => film.on_event(event, start),
                None => {}
            },
        )?;
        sound.set_volume(player::volume());
        let film = Rc::new(Self {
            file_id,
            paintable,
            is_looped,
            sound,
            is_playing: Cell::default(),
            is_ticking: Cell::default(),
            is_over: Cell::default(),
            is_jumping: Cell::default(),
            target: Cell::default(),
            watchers: RefCell::default(),
            inhibitor: Cell::default(),
        });
        let _ = this.set(Rc::downgrade(&film));
        Some(film)
    }

    fn on_event(self: &Rc<Self>, event: Event, start: Option<Duration>) {
        match event {
            Event::Ready => {
                if let Some(start) = start {
                    self.seek(start);
                }
            }
            Event::Moved => {
                self.is_jumping.set(false);
                if let Some(target) = self.target.take() {
                    self.seek(target);
                }
            }
            Event::Ended if self.is_looped => self.seek(Duration::ZERO),
            Event::Ended => {
                self.is_over.set(true);
                self.set_playing(false);
            }
            Event::Failed => {}
        }
        self.notify();
    }

    /// `on_change` runs on each change, and while the video plays also as time goes by, until it
    /// returns false.
    pub fn watch(&self, on_change: impl Fn() -> bool + 'static) {
        self.watchers.borrow_mut().push(Box::new(on_change));
    }

    fn notify(&self) {
        // One of them may add another.
        let watchers = self.watchers.take();
        let mut kept: Vec<Watcher> = watchers.into_iter().filter(|watcher| watcher()).collect();
        kept.append(&mut self.watchers.borrow_mut());
        self.watchers.replace(kept);
    }

    pub fn is_playing(&self) -> bool {
        self.is_playing.get()
    }

    pub fn toggle(self: &Rc<Self>) {
        self.set_playing(!self.is_playing.get());
    }

    pub fn set_playing(self: &Rc<Self>, is_playing: bool) {
        if self.is_playing.replace(is_playing) == is_playing {
            return;
        }
        if is_playing && self.is_over.take() {
            self.seek(Duration::ZERO);
        }
        if is_playing && !self.is_looped {
            player::pause();
        }
        self.sound.set_playing(is_playing);
        self.keep_screen_on(is_playing && !self.is_looped);
        self.tick();
        self.notify();
    }

    fn tick(self: &Rc<Self>) {
        if !self.is_playing.get() || self.is_ticking.replace(true) {
            return;
        }
        let film = Rc::downgrade(self);
        glib::timeout_add_local(TICK, move || {
            let Some(film) = film.upgrade() else {
                return glib::ControlFlow::Break;
            };
            film.notify();
            if film.is_playing.get() {
                return glib::ControlFlow::Continue;
            }
            film.is_ticking.set(false);
            glib::ControlFlow::Break
        });
    }

    fn keep_screen_on(&self, is_on: bool) {
        let app = relm4::main_application();
        if let Some(cookie) = self.inhibitor.take() {
            app.uninhibit(cookie);
        }
        if is_on {
            let window = app.active_window();
            let reason = gettext("Playing a video");
            let flags = gtk::ApplicationInhibitFlags::IDLE;
            let cookie = app.inhibit(window.as_ref(), flags, Some(&reason));
            self.inhibitor.set((cookie != 0).then_some(cookie));
        }
    }

    pub fn position(&self) -> Duration {
        self.target.get().unwrap_or_else(|| self.sound.position())
    }

    pub fn duration(&self) -> Duration {
        self.sound.duration().unwrap_or_default()
    }

    pub fn seek(&self, position: Duration) {
        self.is_over.set(false);
        if self.is_jumping.replace(true) {
            self.target.set(Some(position));
        } else if !self.sound.seek(position) {
            self.is_jumping.set(false);
        }
    }

    pub fn set_silent(&self, is_silent: bool) {
        self.sound
            .set_volume(if is_silent { 0.0 } else { player::volume() });
    }

    pub fn update_volume(&self) {
        self.sound.set_volume(player::volume());
    }

    pub fn update_rate(&self) {
        self.sound.set_rate(rate());
        self.notify();
    }
}

impl Drop for Film {
    fn drop(&mut self) {
        self.keep_screen_on(false);
    }
}

/// Videos have a speed of their own, apart from songs and voice messages.
pub fn rate() -> f64 {
    let percent = preferences::load().video_rate;
    (f64::from(percent) / 100.0).clamp(RATES.0, RATES.1)
}

pub fn store_rate(rate: f64) {
    let percent = (rate.clamp(RATES.0, RATES.1) * 100.0).round() as i32;
    preferences::update(|preferences| preferences.video_rate = percent);
}
