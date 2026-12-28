//! The sound that plays: one song or voice message at a time, with the others of its chat as
//! the queue. It goes on while the user looks at other chats, so it belongs to no page; the
//! bars and the desktop's media controls only watch it.

pub mod bar;
pub mod floating;
mod mpris;
mod playlist;
pub mod queue;
pub mod screen;

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use gettextrs::gettext;
use relm4::gtk::{self, glib, prelude::*};
use tdlib_rs::enums::MessageContent;
use tdlib_rs::functions;
use tdlib_rs::types::{File, Message};

use crate::components::sound_controls::RATES;
use crate::features::media::downloads::{self, Watch, latest, touch};
use crate::features::media::{self, Media, MediaKind, playback, song_cover};
use crate::libs::camera::Frame;
use crate::libs::sound::{Event, OnFrame, Pictures, Sound};
use crate::libs::tdlib::{self, fire};
use crate::modules::preferences;
use crate::modules::store::{SharedStore, Store};
pub use queue::{Order, Origin};
use queue::{Queue, Side};

/// How often the seek line moves while something plays.
const TICK: Duration = Duration::from_millis(250);

#[derive(Clone, Debug, Default)]
pub struct Track {
    /// None on an Instant View page or in a link's preview: it plays alone.
    pub origin: Option<Origin>,
    pub file: File,
    pub title: String,
    pub artist: String,
    pub seconds: i32,
    pub is_music: bool,
    /// A round video message: its picture plays in the chat.
    pub is_video: bool,
    pub cover: Option<File>,
}

impl Track {
    fn of_media(media: &Media) -> Self {
        // A card shows both in one line.
        let title = media
            .title
            .strip_prefix(&format!("{} – ", media.artist))
            .unwrap_or(&media.title);
        Self {
            origin: None,
            file: media.file.clone(),
            title: title.to_owned(),
            artist: media.artist.clone(),
            seconds: media.duration,
            is_music: media.kind == MediaKind::Audio,
            is_video: media.kind == MediaKind::VideoNote,
            cover: media.image.clone(),
        }
    }

    fn of_message(message: &Message, store: &Store) -> Option<Self> {
        // A message that destroys itself is only played on its own.
        if message.self_destruct_type.is_some() {
            return None;
        }
        let track = match &message.content {
            MessageContent::MessageAudio(content) => {
                let audio = &content.audio;
                let title = [&audio.title, &audio.file_name]
                    .into_iter()
                    .find(|title| !title.is_empty())
                    .cloned();
                Self {
                    title: title.unwrap_or_else(|| gettext("Untitled")),
                    artist: audio.performer.clone(),
                    ..Self::of_media(&media::audio_media(audio))
                }
            }
            MessageContent::MessageVoiceNote(content) => Self {
                title: store.message_author(message),
                artist: gettext("Voice message"),
                ..Self::of_media(&media::voice_media(&content.voice_note))
            },
            MessageContent::MessageVideoNote(content) => Self {
                title: store.message_author(message),
                artist: gettext("Video message"),
                ..Self::of_media(&media::video_note_media(&content.video_note))
            },
            _ => return None,
        };
        Some(Self {
            origin: Some(Origin {
                chat_id: message.chat_id,
                message_id: message.id,
                topic: None,
            }),
            ..track
        })
    }

    fn message_id(&self) -> Option<i64> {
        self.origin.as_ref().map(|origin| origin.message_id)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Stopped,
    /// The file is downloading, and plays once it is there.
    Loading,
    Playing,
    Paused,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Repeat {
    #[default]
    Never,
    All,
    One,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// Another sound, another state, or more in the queue.
    State,
    /// Time passed.
    Position,
}

type Observer = (glib::WeakRef<gtk::Widget>, Rc<dyn Fn(Change)>);

/// Nothing here stays borrowed while a sound or a widget is told something: they answer at once
/// with questions of their own.
#[derive(Default)]
struct Player {
    store: RefCell<SharedStore>,
    track: RefCell<Option<Track>>,
    status: Cell<Status>,
    sound: RefCell<Option<Sound>>,
    /// Where the sound starts that opens.
    start_at: Cell<Option<Duration>>,
    /// The download of the sound that plays next.
    download: RefCell<Option<Watch>>,
    queue: RefCell<Queue>,
    order: Cell<Order>,
    repeat: Cell<Repeat>,
    /// Counts the sounds: what arrives late for an earlier one is dropped.
    run: Cell<u32>,
    observers: RefCell<Vec<Observer>>,
    ticker: RefCell<Option<glib::SourceId>>,
}

thread_local! {
    static PLAYER: Player = Player::default();
}

pub fn init(store: SharedStore) {
    PLAYER.with(|player| player.store.replace(store));
    mpris::init();
}

/// `on_change` runs as long as the widget lives.
pub fn observe(widget: &impl IsA<gtk::Widget>, on_change: impl Fn(Change) + 'static) {
    let widget = widget.upcast_ref::<gtk::Widget>().downgrade();
    PLAYER.with(|player| {
        let mut observers = player.observers.borrow_mut();
        observers.retain(|(widget, _)| widget.upgrade().is_some());
        observers.push((widget, Rc::new(on_change)));
    });
}

pub fn track() -> Option<Track> {
    PLAYER.with(|player| player.track.borrow().clone())
}

pub fn status() -> Status {
    PLAYER.with(|player| player.status.get())
}

pub fn is_playing(file: &File) -> bool {
    PLAYER.with(|player| {
        let track = player.track.borrow();
        player.status.get() == Status::Playing
            && track.as_ref().is_some_and(|track| track.file.id == file.id)
    })
}

/// Whether it is the one that plays or is paused.
pub fn is_open(file: &File) -> bool {
    PLAYER.with(|player| {
        let track = player.track.borrow();
        matches!(player.status.get(), Status::Playing | Status::Paused)
            && track.as_ref().is_some_and(|track| track.file.id == file.id)
    })
}

/// It plays once its download is complete.
pub fn is_loading(file: &File) -> bool {
    PLAYER.with(|player| {
        let track = player.track.borrow();
        player.status.get() == Status::Loading
            && track.as_ref().is_some_and(|track| track.file.id == file.id)
    })
}

/// The button of a song or voice message: plays it, or pauses it when it is the one playing.
pub fn press(media: &Media, origin: Option<Origin>) {
    PLAYER.with(|player| {
        let is_current = player
            .track
            .borrow()
            .as_ref()
            .is_some_and(|track| track.file.id == media.file.id);
        if is_current {
            if player.status.get() == Status::Loading {
                player.stop();
            } else {
                player.set_playing(player.status.get() != Status::Playing);
            }
            return;
        }
        player.start_with_queue(media, origin);
    });
}

/// Plays a song or voice message from `start` on.
pub fn play_at(media: &Media, origin: Option<Origin>, start: Duration) {
    if is_open(&media.file) {
        seek(start);
        return play();
    }
    PLAYER.with(|player| {
        player.start_with_queue(media, origin);
        player.start_at.set(Some(start));
    });
}

pub fn toggle() {
    PLAYER.with(|player| player.set_playing(player.status.get() != Status::Playing));
}

pub fn play() {
    PLAYER.with(|player| player.set_playing(true));
}

pub fn pause() {
    PLAYER.with(|player| player.set_playing(false));
}

pub fn stop() {
    PLAYER.with(Player::stop);
}

/// Plays a message of the queue.
pub fn play_queued(message_id: i64) {
    PLAYER.with(|player| {
        let track = player.queue.borrow().get(message_id).cloned();
        if let Some(track) = track {
            player.queue.borrow_mut().forget_played();
            player.start(track);
        }
    });
}

pub fn next() {
    PLAYER.with(|player| player.step(true));
}

pub fn previous() {
    PLAYER.with(|player| player.step(false));
}

/// Whether there is something to play on that side. Songs start over at the end.
pub fn can_step(is_next: bool) -> bool {
    PLAYER.with(|player| player.neighbour(is_next).is_some())
}

pub fn queued() -> Vec<Track> {
    PLAYER.with(|player| player.queue.borrow().tracks().cloned().collect())
}

pub fn order() -> Order {
    PLAYER.with(|player| player.order.get())
}

pub fn set_order(order: Order) {
    PLAYER.with(|player| {
        player.order.set(order);
        player.queue.borrow_mut().forget_played();
        player.notify(Change::State);
    });
}

pub fn repeat() -> Repeat {
    PLAYER.with(|player| player.repeat.get())
}

pub fn set_repeat(repeat: Repeat) {
    PLAYER.with(|player| {
        player.repeat.set(repeat);
        player.notify(Change::State);
    });
}

pub fn position() -> Duration {
    PLAYER.with(|player| {
        let sound = player.sound.borrow();
        sound.as_ref().map(Sound::position).unwrap_or_default()
    })
}

/// The file's own length, or what its sender said until it is known.
pub fn duration() -> Duration {
    PLAYER.with(|player| {
        let sound = player.sound.borrow();
        sound.as_ref().and_then(Sound::duration).unwrap_or_else(|| {
            let track = player.track.borrow();
            let seconds = track.as_ref().map_or(0, |track| track.seconds);
            Duration::from_secs(u64::try_from(seconds).unwrap_or_default())
        })
    })
}

pub fn seek(position: Duration) {
    let position = position.min(duration());
    PLAYER.with(|player| {
        if let Some(sound) = player.sound.borrow().as_ref() {
            sound.seek(position);
        }
        player.notify(Change::Position);
    });
    mpris::seeked(position);
}

/// Songs and voice messages each keep their own speed.
pub fn rate() -> f64 {
    let is_music = track().is_some_and(|track| track.is_music);
    rate_of(is_music)
}

fn rate_of(is_music: bool) -> f64 {
    let preferences = preferences::load();
    let percent = if is_music {
        preferences.music_rate
    } else {
        preferences.voice_rate
    };
    (f64::from(percent) / 100.0).clamp(RATES.0, RATES.1)
}

pub fn set_rate(rate: f64) {
    let Some(track) = track() else { return };
    let percent = (rate.clamp(RATES.0, RATES.1) * 100.0).round() as i32;
    preferences::update(|preferences| {
        if track.is_music {
            preferences.music_rate = percent;
        } else {
            preferences.voice_rate = percent;
        }
    });
    PLAYER.with(|player| {
        if let Some(sound) = player.sound.borrow().as_ref() {
            sound.set_rate(f64::from(percent) / 100.0);
        }
        player.notify(Change::State);
    });
}

pub fn volume() -> f64 {
    f64::from(preferences::load().volume.clamp(0, 100)) / 100.0
}

pub fn set_volume(volume: f64) {
    let volume = volume.clamp(0.0, 1.0);
    preferences::update(|preferences| preferences.volume = (volume * 100.0).round() as i32);
    PLAYER.with(|player| {
        if let Some(sound) = player.sound.borrow().as_ref() {
            sound.set_volume(volume);
        }
        player.notify(Change::State);
    });
}

/// Messages that were deleted leave the queue; the one that plays stops.
pub fn forget(chat_id: i64, message_ids: &[i64]) {
    PLAYER.with(|player| {
        let current = player
            .track
            .borrow()
            .as_ref()
            .and_then(|track| track.origin.clone());
        let Some(current) = current.filter(|origin| origin.chat_id == chat_id) else {
            return;
        };
        for id in message_ids {
            player.queue.borrow_mut().remove(*id);
        }
        if message_ids.contains(&current.message_id) {
            player.stop();
        } else {
            player.notify(Change::State);
        }
    });
}

impl Player {
    fn notify(&self, change: Change) {
        let observers: Vec<_> = self
            .observers
            .borrow()
            .iter()
            .filter(|(widget, _)| widget.upgrade().is_some())
            .map(|(_, on_change)| on_change.clone())
            .collect();
        observers.iter().for_each(|on_change| on_change(change));
        if change == Change::State {
            mpris::refresh();
        }
    }

    fn start_with_queue(&self, media: &Media, origin: Option<Origin>) {
        let mut track = Track::of_media(media);
        track.origin = origin;
        self.queue.replace(match track.message_id() {
            Some(id) => Queue::start(track.clone(), id),
            None => Queue::default(),
        });
        self.start(track);
    }

    fn start(&self, track: Track) {
        self.halt();
        let file = latest(&track.file);
        let run = self.run.get();
        self.track.replace(Some(track));
        if file.local.is_downloading_completed {
            self.open(&file);
        } else {
            self.status.set(Status::Loading);
            let was_active = Cell::new(false);
            let watch = downloads::watch(&file, move |file| {
                PLAYER.with(|player| player.file_changed(run, file, &was_active));
            });
            self.download.replace(Some(watch));
            downloads::download(&file);
        }
        touch(&file);
        self.notify(Change::State);
        self.load_cover(run);
        self.extend_queue(run);
    }

    fn file_changed(&self, run: u32, file: &File, was_active: &Cell<bool>) {
        if run != self.run.get() || self.status.get() != Status::Loading {
            return;
        }
        if file.local.is_downloading_completed {
            self.open(file);
            touch(file);
            self.load_cover(run);
            self.notify(Change::State);
        } else if file.local.is_downloading_active {
            was_active.set(true);
        } else if was_active.get() {
            // Cancelled in the chat.
            self.stop();
        }
    }

    fn open(&self, file: &File) {
        let run = self.run.get();
        let (is_music, is_video) = self
            .track
            .borrow()
            .as_ref()
            .map_or((false, false), |track| (track.is_music, track.is_video));
        screen::clear();
        let sound = Sound::open(
            Path::new(&file.local.path),
            rate_of(is_music),
            if is_video {
                Pictures::Frames(frames_to_screen(run, file.id))
            } else {
                Pictures::None
            },
            move |event| {
                PLAYER.with(|player| {
                    if player.run.get() == run {
                        player.sound_event(event);
                    }
                });
            },
        );
        let Some(sound) = sound else {
            return self.fail();
        };
        sound.set_volume(volume());
        sound.set_playing(true);
        self.sound.replace(Some(sound));
        self.set_status(Status::Playing);
        self.mark_listened();
    }

    fn sound_event(&self, event: Event) {
        match event {
            Event::Ready => {
                if let Some(start) = self.start_at.take() {
                    seek(start);
                }
                self.notify(Change::State);
            }
            Event::Moved => {}
            Event::Ended => self.ended(),
            Event::Failed => self.fail(),
        }
    }

    /// GStreamer can't play it (a missing codec): the default application may.
    fn fail(&self) {
        let file = self
            .track
            .borrow()
            .as_ref()
            .map(|track| latest(&track.file));
        self.stop();
        let window = relm4::main_application().active_window();
        if let (Some(file), Some(window)) = (file, window) {
            playback::open_file(&window, &file.local.path);
        }
    }

    /// Lets go of the current sound; its row goes back to the play icon.
    fn halt(&self) {
        self.run.set(self.run.get() + 1);
        self.start_at.take();
        let was_loading = self.status.get() == Status::Loading;
        self.set_status(Status::Stopped);
        let (track, sound) = (self.track.take(), self.sound.take());
        drop(self.download.take());
        drop(sound);
        if let Some(track) = track {
            if was_loading {
                downloads::cancel(&track.file);
            }
            touch(&track.file);
        }
    }

    fn stop(&self) {
        if self.track.borrow().is_none() {
            return;
        }
        self.halt();
        self.queue.take();
        self.notify(Change::State);
    }

    fn set_playing(&self, is_playing: bool) {
        let status = if is_playing {
            Status::Playing
        } else {
            Status::Paused
        };
        // Loading goes on to playing by itself.
        if !matches!(self.status.get(), Status::Playing | Status::Paused)
            || self.status.get() == status
        {
            return;
        }
        if let Some(sound) = self.sound.borrow().as_ref() {
            sound.set_playing(is_playing);
        }
        self.set_status(status);
        let file = self.track.borrow().as_ref().map(|track| track.file.clone());
        if let Some(file) = file {
            touch(&file);
        }
        self.notify(Change::State);
    }

    /// The seek line needs a timer only while time passes.
    fn set_status(&self, status: Status) {
        self.status.set(status);
        if let Some(ticker) = self.ticker.take() {
            ticker.remove();
        }
        if status == Status::Playing {
            let ticker = glib::timeout_add_local(TICK, || {
                PLAYER.with(|player| player.notify(Change::Position));
                glib::ControlFlow::Continue
            });
            self.ticker.replace(Some(ticker));
        }
    }

    fn ended(&self) {
        let id = self.track.borrow().as_ref().and_then(Track::message_id);
        let repeat = self.repeat.get();
        let is_music = self
            .track
            .borrow()
            .as_ref()
            .is_some_and(|track| track.is_music);
        let next = id.and_then(|id| self.queue.borrow().after(id, self.order_now()));
        if is_music && (repeat == Repeat::One || (repeat == Repeat::All && !can_step(true))) {
            let track = self.track.borrow().clone();
            if let Some(track) = track {
                self.start(track);
            }
        } else if next.is_some() || (is_music && repeat == Repeat::All) {
            self.step(true);
        } else {
            self.stop();
        }
    }

    /// Voice messages are always heard in the order they were sent.
    fn order_now(&self) -> Order {
        let track = self.track.borrow();
        if track.as_ref().is_some_and(|track| track.is_music) {
            self.order.get()
        } else {
            Order::Normal
        }
    }

    fn neighbour(&self, is_next: bool) -> Option<i64> {
        let track = self.track.borrow();
        let track = track.as_ref()?;
        let id = track.message_id()?;
        let (queue, order) = (self.queue.borrow(), self.order_now());
        let neighbour = if is_next {
            queue.after(id, order)
        } else {
            queue.before(id, order)
        };
        neighbour.or_else(|| {
            if !track.is_music || queue.len() < 2 {
                return None;
            }
            let start = if is_next {
                queue.first(order)
            } else {
                queue.last(order)
            };
            start.filter(|start| *start != id)
        })
    }

    fn step(&self, is_next: bool) {
        let Some(id) = self.neighbour(is_next) else {
            return;
        };
        let current = self.track.borrow().as_ref().and_then(Track::message_id);
        let track = self.queue.borrow().get(id).cloned();
        let (Some(current), Some(track)) = (current, track) else {
            return;
        };
        if self.order_now() == Order::Shuffled {
            let mut queue = self.queue.borrow_mut();
            if !is_next {
                queue.go_back();
            } else {
                if queue.after(current, Order::Shuffled).is_none() {
                    queue.forget_played();
                }
                queue.leave(current);
            }
        }
        self.start(track);
    }

    fn extend_queue(&self, run: u32) {
        let track = self.track.borrow();
        let Some((origin, is_music)) = track
            .as_ref()
            .and_then(|track| Some((track.origin.clone()?, track.is_music)))
        else {
            return;
        };
        let queue = self.queue.borrow();
        for side in queue.missing(origin.message_id) {
            let Some(edge) = queue.edge(side) else {
                continue;
            };
            let origin = origin.clone();
            relm4::spawn_local(async move {
                let found = queue::fetch(origin.clone(), edge, side, is_music).await;
                let Ok(messages) = found else { return };
                PLAYER.with(|player| player.queue_found(run, &origin, side, &messages));
            });
        }
    }

    fn queue_found(&self, run: u32, origin: &Origin, side: Side, messages: &[Message]) {
        // Also right for the next songs of the same chat, but they ask themselves.
        if run != self.run.get() {
            return;
        }
        let tracks: Vec<_> = {
            let store = self.store.borrow();
            let store = store.borrow();
            messages
                .iter()
                .filter_map(|message| {
                    let mut track = Track::of_message(message, &store)?;
                    // The next one stays in the same comments.
                    if let Some(new) = track.origin.as_mut() {
                        new.topic.clone_from(&origin.topic);
                    }
                    Some((message.id, track))
                })
                .collect()
        };
        // The song that started it knew only what its row did.
        let current = tracks
            .iter()
            .find(|(id, _)| *id == origin.message_id)
            .map(|(_, track)| track.clone());
        {
            let mut queue = self.queue.borrow_mut();
            let is_new = tracks.iter().any(|(id, _)| queue.get(*id).is_none());
            if side == Side::Older && !is_new {
                queue.set_oldest_known();
            }
            if let Some(track) = &current {
                queue.remove(origin.message_id);
                queue.add([(origin.message_id, track.clone())]);
            }
            queue.add(tracks);
        }
        if current.is_some() {
            self.track.replace(current);
            self.load_cover(run);
        }
        self.notify(Change::State);
    }

    /// For the desktop's media controls.
    fn load_cover(&self, run: u32) {
        let track = self.track.borrow();
        let Some(track) = track.as_ref().filter(|track| track.is_music) else {
            return;
        };
        let Some(cover) = track.cover.clone() else {
            let song = track.file.clone();
            relm4::spawn_local(async move {
                let show = move |cover: &File| PLAYER.with(|player| player.add_cover(run, cover));
                if let Some(cover) = song_cover::find(&song, show) {
                    show(&cover);
                }
            });
            return;
        };
        if latest(&cover).local.is_downloading_completed {
            return;
        }
        relm4::spawn_local(async move {
            if downloads::download_now(cover.id).await.is_some() {
                PLAYER.with(|player| {
                    if run == player.run.get() {
                        mpris::refresh();
                    }
                });
            }
        });
    }

    /// One that was inside the song.
    fn add_cover(&self, run: u32, cover: &File) {
        if run != self.run.get() {
            return;
        }
        if let Some(track) = self.track.borrow_mut().as_mut() {
            track.cover = Some(cover.clone());
        }
        self.notify(Change::State);
    }

    /// Tells the sender that their voice message was heard, as every Telegram app does.
    fn mark_listened(&self) {
        let track = self.track.borrow();
        if let Some(track) = track.as_ref().filter(|track| !track.is_music)
            && let Some(origin) = &track.origin
        {
            fire(functions::open_message_content(
                origin.chat_id,
                origin.message_id,
                tdlib::client_id(),
            ));
        }
    }
}

/// Brings the pictures of a video to the main loop.
fn frames_to_screen(run: u32, file_id: i32) -> OnFrame {
    let (sender, receiver) = relm4::channel::<Frame>();
    relm4::spawn_local(async move {
        while let Some(frame) = receiver.recv().await {
            if PLAYER.with(|player| player.run.get()) != run {
                return;
            }
            let played = position().div_duration_f64(duration().max(TICK));
            screen::show(file_id, &frame.texture(), played);
        }
    });
    Box::new(move |frame| sender.emit(frame))
}
