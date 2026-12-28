//! Plays animated stickers. Widgets that show the same file at the same size share one
//! player, which rests while none of them is on screen.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::subclass::prelude::*;
use relm4::gtk::{gdk, glib};
use tdlib_rs::types::File;

use super::downloads::{Watch, download_now, latest, watch};
use crate::components::widgets::animations_enabled;
use crate::libs::animation::{Decoder, Format, Frame};
use crate::modules::power::{self, Motion};

/// Animations that fit are kept whole after the first round instead of decoded again.
const KEEP_BYTES: usize = 6 * 1024 * 1024;
/// Smaller ones (in pictures of this many logical pixels) are drawn at half the rate.
const SMALL: i32 = 100;
const SMALL_INTERVAL: Duration = Duration::from_millis(33);
const FULL_INTERVAL: Duration = Duration::from_millis(16);
/// Opening a video costs too much for one that only passes by while a list scrolls. A list
/// also shows its new rows for a moment before it hides those out of view.
const STAY: Duration = Duration::from_millis(150);
/// How often to look whether a window that nobody sees is back.
const HIDDEN_WAIT: Duration = Duration::from_millis(500);

type Key = (i32, (i32, i32), i32);

thread_local! {
    static PLAYERS: RefCell<HashMap<Key, Weak<Player>>> = RefCell::default();
}

/// A picture's share in a player; dropping it ends the picture's part.
pub struct Playback {
    player: Rc<Player>,
    picture: gtk::Picture,
    on_map: Option<glib::SignalHandlerId>,
    _watch: Watch,
}

struct Player {
    key: Key,
    file: File,
    format: Format,
    motion: Motion,
    frames: Frames,
    viewers: RefCell<Vec<gtk::Picture>>,
    is_running: Cell<bool>,
    decoder: RefCell<Option<Decoder>>,
    /// The frames so far, while they may still fit; complete once `is_kept`.
    kept: RefCell<Option<Vec<Frame>>>,
    is_kept: Cell<bool>,
    position: Cell<usize>,
}

/// Downloads and plays `file` in `picture`, which keeps what it shows until the first frame.
pub fn play(
    picture: &gtk::Picture,
    file: &File,
    format: Format,
    size: (i32, i32),
    motion: Motion,
) -> Playback {
    let key = (file.id, size, picture.scale_factor());
    let player = PLAYERS.with_borrow_mut(|players| {
        players.retain(|_, player| player.strong_count() > 0);
        if let Some(player) = players.get(&key).and_then(Weak::upgrade) {
            return player;
        }
        let player = Rc::new(Player {
            key,
            file: file.clone(),
            format,
            motion,
            frames: Frames::new(size),
            viewers: RefCell::default(),
            is_running: Cell::default(),
            decoder: RefCell::default(),
            kept: RefCell::new(Some(Vec::new())),
            is_kept: Cell::default(),
            position: Cell::default(),
        });
        players.insert(key, Rc::downgrade(&player));
        player
    });

    player.viewers.borrow_mut().push(picture.clone());
    if player.frames.has_texture() {
        picture.set_paintable(Some(&player.frames));
    }
    let on_map = picture.connect_map({
        let player = Rc::downgrade(&player);
        move |_| {
            if let Some(player) = player.upgrade() {
                player.start();
            }
        }
    });
    player.start();
    Playback {
        player,
        picture: picture.clone(),
        on_map: Some(on_map),
        _watch: watch(file, |_| {}),
    }
}

/// Plays `file` in `picture` from its start to its end, after a download where needed.
pub async fn play_once(picture: &gtk::Picture, file: &File, format: Format, size: (i32, i32)) {
    let local = latest(file).local;
    let path = if local.is_downloading_completed {
        Some(local.path)
    } else {
        download_now(file.id).await
    };
    let Some(path) = path else { return };
    let scale = picture.scale_factor();
    let pixels = (size.0 * scale, size.1 * scale);
    let mut decoder = Decoder::open(path, format, pixels, FULL_INTERVAL).await;
    // On a HiDPI screen the frames have more pixels than the picture has room for.
    let frames = Frames::new(size);
    let mut due = Instant::now();
    while let Some(ready) = decoder.take() {
        let Some((next, frame)) = ready.next().await else {
            return;
        };
        glib::timeout_future(due.saturating_duration_since(Instant::now())).await;
        frames.set_texture(&frame.texture);
        picture.set_paintable(Some(&frames));
        due = (due + frame.duration).max(Instant::now());
        if frame.is_last {
            next.close();
        } else {
            decoder = Some(next);
        }
    }
}

/// Whether the picture shows an animation, and not what stood there before.
pub fn is_playing(picture: &gtk::Picture) -> bool {
    picture
        .paintable()
        .is_some_and(|shown| shown.is::<Frames>())
}

impl Drop for Playback {
    fn drop(&mut self) {
        let mut viewers = self.player.viewers.borrow_mut();
        if let Some(index) = viewers.iter().position(|viewer| *viewer == self.picture) {
            viewers.swap_remove(index);
        }
        if let Some(on_map) = self.on_map.take() {
            self.picture.disconnect(on_map);
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        if let Some(decoder) = self.decoder.take() {
            decoder.close();
        }
    }
}

enum Audience {
    Nobody,
    /// In a window that is covered or minimized.
    Hidden,
    Watching,
}

/// On a widget whose animations stop after their first frame.
const RESTING_CLASS: &str = "resting";

fn is_resting(viewer: &gtk::Picture) -> bool {
    let parents = std::iter::successors(viewer.parent(), gtk::Widget::parent);
    parents
        .into_iter()
        .any(|parent| parent.has_css_class(RESTING_CLASS))
}

pub fn set_resting(widget: &impl IsA<gtk::Widget>, is_resting: bool) {
    if is_resting {
        widget.add_css_class(RESTING_CLASS);
        return;
    }
    widget.remove_css_class(RESTING_CLASS);
    start_all();
}

/// After something let them rest.
pub fn start_all() {
    let players: Vec<_> = PLAYERS.with_borrow(|players| players.values().cloned().collect());
    for player in players.iter().filter_map(Weak::upgrade) {
        player.start();
    }
}

impl Player {
    fn start(self: &Rc<Self>) {
        if matches!(self.audience(), Audience::Nobody) || self.is_running.replace(true) {
            return;
        }
        glib::spawn_future_local(run(Rc::downgrade(self)));
    }

    fn audience(&self) -> Audience {
        let mut audience = Audience::Nobody;
        for viewer in self.viewers.borrow().iter().filter(|v| v.is_mapped()) {
            let window = viewer.root().and_downcast::<gtk::Window>();
            if self.frames.has_texture() && is_resting(viewer) {
                continue;
            }
            if !window.is_some_and(|window| window.is_suspended()) {
                return Audience::Watching;
            }
            audience = Audience::Hidden;
        }
        audience
    }

    async fn next(&self) -> Option<Frame> {
        if self.is_kept.get() {
            let kept = self.kept.borrow();
            let frames = kept.as_ref()?;
            let position = self.position.get();
            self.position.set((position + 1) % frames.len());
            return frames.get(position).cloned();
        }

        let decoder = self.decoder.take();
        let decoder = match decoder {
            Some(decoder) => decoder,
            None => self.open().await?,
        };
        let (decoder, frame) = decoder.next().await?;
        self.keep(&frame);
        if self.is_kept.get() {
            decoder.close();
        } else {
            self.decoder.replace(Some(decoder));
        }
        Some(frame)
    }

    async fn open(&self) -> Option<Decoder> {
        let local = latest(&self.file).local;
        let path = if local.is_downloading_completed {
            local.path
        } else {
            download_now(self.file.id).await?
        };
        let (_, size, scale) = self.key;
        let interval = if size.0.max(size.1) <= SMALL {
            SMALL_INTERVAL
        } else {
            FULL_INTERVAL
        };
        let pixels = (size.0 * scale, size.1 * scale);
        Decoder::open(path, self.format, pixels, interval).await
    }

    fn keep(&self, frame: &Frame) {
        let mut kept = self.kept.borrow_mut();
        let Some(frames) = kept.as_mut() else {
            return;
        };
        frames.push(frame.clone());
        let (_, size, scale) = self.key;
        let bytes = usize::try_from(size.0 * size.1 * scale * scale * 4).unwrap_or(usize::MAX);
        if frames.len().saturating_mul(bytes) > KEEP_BYTES {
            *kept = None;
        } else if frame.is_last {
            self.is_kept.set(true);
        }
    }

    fn show(&self, frame: &Frame) {
        self.frames.set_texture(&frame.texture);
        for viewer in self.viewers.borrow().iter().filter(|v| !is_playing(v)) {
            viewer.set_paintable(Some(&self.frames));
        }
    }
}

async fn run(player: Weak<Player>) {
    glib::timeout_future(STAY).await;
    let mut due = Instant::now();
    loop {
        let Some(this) = player.upgrade() else {
            return;
        };
        match this.audience() {
            Audience::Nobody => {
                this.is_running.set(false);
                return;
            }
            Audience::Hidden => {
                drop(this);
                glib::timeout_future(HIDDEN_WAIT).await;
                continue;
            }
            Audience::Watching => {}
        }

        // A broken file stays as it is: `is_running` prevents another try.
        let Some(frame) = this.next().await else {
            return;
        };
        drop(this);
        let wait = due.saturating_duration_since(Instant::now());
        if !wait.is_zero() {
            glib::timeout_future(wait).await;
        }

        let Some(this) = player.upgrade() else {
            return;
        };
        this.show(&frame);
        if !animations_enabled() || !power::allows(this.motion) {
            this.is_running.set(false);
            return;
        }
        // Late frames move the rest back instead of being skipped.
        due = (due + frame.duration).max(Instant::now());
    }
}

/// The next moment without anything to lay out or draw.
pub async fn after_layout() {
    glib::timeout_future_with_priority(glib::Priority::DEFAULT_IDLE, Duration::ZERO).await;
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Frames {
        pub texture: RefCell<Option<gdk::Texture>>,
        pub size: Cell<(i32, i32)>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Frames {
        const NAME: &'static str = "GgramFrames";
        type Type = super::Frames;
        type Interfaces = (gdk::Paintable,);
    }

    impl ObjectImpl for Frames {}

    impl PaintableImpl for Frames {
        fn intrinsic_width(&self) -> i32 {
            self.size.get().0
        }

        fn intrinsic_height(&self) -> i32 {
            self.size.get().1
        }

        fn snapshot(&self, snapshot: &gdk::Snapshot, width: f64, height: f64) {
            if let Some(texture) = &*self.texture.borrow() {
                texture.snapshot(snapshot, width, height);
            }
        }
    }
}

glib::wrapper! {
    /// The current frame of an animation.
    pub struct Frames(ObjectSubclass<imp::Frames>) @implements gdk::Paintable;
}

impl Frames {
    fn new(size: (i32, i32)) -> Self {
        let this: Self = glib::Object::new();
        this.imp().size.set(size);
        this
    }

    fn has_texture(&self) -> bool {
        self.imp().texture.borrow().is_some()
    }

    fn set_texture(&self, texture: &gdk::Texture) {
        self.imp().texture.replace(Some(texture.clone()));
        self.invalidate_contents();
    }
}
