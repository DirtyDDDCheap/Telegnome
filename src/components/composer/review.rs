//! A paused recording: playing it and cutting its ends off before it goes on or out.

use super::record::{Take, elapsed_label};
use super::video_circle::VideoCircle;
use super::*;
use crate::components::trim_strip::{Part, Range, TrimStrip};
use crate::components::widgets::icon_button;
use crate::libs::recorder::Clip;
use crate::libs::recording_edit::{self, Piece};
use crate::libs::sound::{self, Pictures, Sound};

const TICK: Duration = Duration::from_millis(40);

#[derive(Clone)]
pub struct Review {
    pub root: gtk::Box,
    play: gtk::Button,
    time: gtk::Label,
    strip: TrimStrip,
    clip: Rc<RefCell<Option<Clip>>>,
    sound: Rc<RefCell<Option<Sound>>>,
    is_playing: Rc<Cell<bool>>,
    circle: VideoCircle,
}

impl Review {
    pub fn new(circle: VideoCircle) -> Self {
        let play = icon_button("ggram-play-symbolic", &gettext("Play"));
        play.add_css_class("flat");
        play.add_css_class("composer-button");
        play.set_valign(gtk::Align::Center);
        let strip = TrimStrip::of_sound();
        strip.set_valign(gtk::Align::Center);
        strip.set_tooltip_text(Some(&gettext("Drag the ends to trim the message")));
        strip.update_property(&[gtk::accessible::Property::Label(&gettext("Trim"))]);
        let time = gtk::Label::builder()
            .css_classes(["numeric", "heading"])
            .width_chars(5)
            .build();
        let root = gtk::Box::builder().spacing(8).hexpand(true).build();
        root.append(&play);
        root.append(&strip);
        root.append(&time);

        let this = Self {
            root,
            play,
            time,
            strip,
            clip: Rc::default(),
            sound: Rc::default(),
            is_playing: Rc::default(),
            circle,
        };
        let review = this.clone();
        this.strip.connect_moved(move |part, at| {
            if part != Part::Position {
                review.set_playing(false);
            }
            if let Some(sound) = &*review.sound.borrow() {
                sound.seek(at);
            }
            review.show_position();
            review.show_time();
        });
        let review = this.clone();
        this.play.connect_clicked(move |_| {
            let range = review.strip.range();
            if !review.is_playing.get() && review.strip.position() >= range.end {
                review.go_to(range.start);
            }
            review.set_playing(!review.is_playing.get());
        });
        this
    }

    /// Videos play in the circle over the chat.
    pub fn open(&self, piece: Piece, is_video: bool) {
        let Piece { clip, start, end } = piece;
        self.strip.set_levels(clip.levels.clone());
        self.strip.show(clip.length, Range { start, end });
        self.strip.set_position(start);
        let pictures = if is_video {
            Pictures::Frames(self.circle.review())
        } else {
            Pictures::None
        };
        let review = self.clone();
        let sound = Sound::open(&clip.path, 1.0, pictures, move |event| {
            if matches!(event, sound::Event::Ended | sound::Event::Failed) {
                review.set_playing(false);
                review.strip.set_position(review.strip.range().end);
            }
        });
        self.play.set_sensitive(sound.is_some());
        self.sound.replace(sound);
        self.clip.replace(Some(clip));
        self.show_time();
    }

    pub fn is_open(&self) -> bool {
        self.clip.borrow().is_some()
    }

    /// Hands out the recording with what the user kept of it.
    pub fn take(&self) -> Option<Piece> {
        self.set_playing(false);
        self.sound.take();
        let clip = self.clip.take()?;
        self.circle.root.set_visible(false);
        let Range { start, end } = self.strip.range();
        Some(Piece { clip, start, end })
    }

    /// Of what is kept.
    pub fn length(&self) -> Duration {
        self.strip.range().length()
    }

    pub fn discard(&self) {
        if let Some(piece) = self.take() {
            piece.clip.delete();
        }
    }

    fn set_playing(&self, is_playing: bool) {
        if is_playing == self.is_playing.replace(is_playing) {
            return;
        }
        if let Some(sound) = &*self.sound.borrow() {
            sound.set_playing(is_playing);
        }
        let (icon, label) = if is_playing {
            ("ggram-pause-symbolic", gettext("Pause"))
        } else {
            ("ggram-play-symbolic", gettext("Play"))
        };
        self.play.set_icon_name(icon);
        self.play.set_tooltip_text(Some(&label));
        self.play
            .update_property(&[gtk::accessible::Property::Label(&label)]);
        if is_playing {
            player::pause();
            let review = self.clone();
            glib::timeout_add_local(TICK, move || review.tick());
        }
    }

    fn tick(&self) -> glib::ControlFlow {
        let position = self.sound.borrow().as_ref().map(Sound::position);
        let Some(position) = position.filter(|_| self.is_playing.get()) else {
            return glib::ControlFlow::Break;
        };
        let end = self.strip.range().end;
        self.strip.set_position(position.min(end));
        self.show_position();
        if position >= end {
            self.set_playing(false);
        }
        glib::ControlFlow::Continue
    }

    fn show_position(&self) {
        let Range { start, end } = self.strip.range();
        let played = self.strip.position().saturating_sub(start);
        let length = end.saturating_sub(start).max(TICK);
        self.circle
            .show_progress(played.div_duration_f64(length).min(1.0));
    }

    fn go_to(&self, position: Duration) {
        self.strip.set_position(position);
        if let Some(sound) = &*self.sound.borrow() {
            sound.seek(position);
        }
    }

    fn show_time(&self) {
        self.time
            .set_label(&elapsed_label(self.strip.range().length()));
    }
}

/// The parts of a recording became one.
#[derive(Debug)]
pub struct Joined {
    clip: Option<Clip>,
    pieces: Vec<Piece>,
    pauses: bool,
}

impl Composer {
    pub(super) fn has_recording(&self) -> bool {
        self.recorder.is_some() || self.is_joining || self.review.is_open()
    }

    pub(super) fn length_so_far(&self) -> Duration {
        let piece = self.so_far.as_ref();
        piece.map_or(Duration::ZERO, |piece| {
            piece.end.saturating_sub(piece.start)
        })
    }

    pub(super) fn discard_review(&mut self) {
        self.review.discard();
        self.pauses = false;
        self.is_joining = false;
        self.keep_thumbnail(None);
        if let Some(piece) = self.so_far.take() {
            piece.clip.delete();
        }
    }

    pub(super) fn resume_recording(&mut self, sender: &ComponentSender<Self>) {
        if self.records_video && self.review.length() + record::SHORTEST > MAX_DURATION {
            let notice = gettext("A video message can't be longer than a minute");
            let _ = sender.output(ComposerOutput::Toast(notice));
            return;
        }
        self.so_far = self.review.take();
        self.start_recording(sender);
        if self.recorder.is_none() {
            self.review_so_far();
        }
    }

    /// Back to where the last pause was. False when there was none.
    pub(super) fn review_so_far(&mut self) -> bool {
        let piece = self.so_far.take();
        let has_piece = piece.is_some();
        if let Some(piece) = piece {
            self.review.open(piece, self.records_video);
        }
        has_piece
    }

    /// Nothing has come from the camera or microphone since the last pause.
    pub(super) fn is_at_pause(&self) -> bool {
        self.so_far.is_some() && self.elapsed == self.length_so_far()
    }

    /// Of a video, for as long as the chats don't have the file.
    fn keep_thumbnail(&mut self, thumbnail: Option<PathBuf>) {
        if let Some(old) = std::mem::replace(&mut self.film_thumbnail, thumbnail) {
            let _ = std::fs::remove_file(old);
        }
    }

    fn whole_take(&mut self, clip: Clip) -> Take {
        if self.records_video {
            let thumbnail = self.film_thumbnail.take();
            Take::Video { clip, thumbnail }
        } else {
            Take::Voice(clip)
        }
    }

    /// What was recorded up to a pause, or after one.
    pub(super) fn add_recording(&mut self, take: Take, sender: &ComponentSender<Self>) {
        let clip = match take {
            Take::Voice(clip) => clip,
            Take::Video { clip, thumbnail } => {
                self.keep_thumbnail(thumbnail);
                clip
            }
        };
        let pauses = std::mem::take(&mut self.pauses);
        match self.so_far.take() {
            None => self.review.open(Piece::whole(clip), self.records_video),
            Some(first) => self.join_pieces(vec![first, Piece::whole(clip)], pauses, sender),
        }
    }

    pub(super) fn send_reviewed(&mut self, sender: &ComponentSender<Self>) {
        match self.review.take() {
            Some(piece) if piece.is_whole() => {
                let take = self.whole_take(piece.clip);
                sender.input(ComposerMsg::SendTake(take));
            }
            Some(piece) => self.join_pieces(vec![piece], false, sender),
            None => {}
        }
    }

    fn join_pieces(&mut self, pieces: Vec<Piece>, pauses: bool, sender: &ComponentSender<Self>) {
        self.is_joining = true;
        let is_video = self.records_video;
        sender.spawn_oneshot_command(move || {
            let clip = recording_edit::join(&pieces, is_video);
            ComposerCmd::Joined(Joined {
                clip,
                pieces,
                pauses,
            })
        });
    }

    pub(super) fn joined(&mut self, joined: Joined, sender: &ComponentSender<Self>) {
        let Joined {
            clip,
            mut pieces,
            pauses,
        } = joined;
        let is_wanted = std::mem::take(&mut self.is_joining);
        let is_whole = clip.is_some();
        let clip = clip.or_else(|| {
            // Better the longest part than nothing.
            pieces.sort_by_key(|piece| piece.clip.length);
            pieces.pop().map(|piece| piece.clip)
        });
        for piece in pieces {
            piece.clip.delete();
        }
        let Some(clip) = clip else {
            return;
        };
        if !is_wanted {
            clip.delete();
            return;
        }
        if !is_whole {
            let notice = gettext("Couldn't put the recording together");
            let _ = sender.output(ComposerOutput::Toast(notice));
        }
        if pauses || !is_whole {
            self.review.open(Piece::whole(clip), self.records_video);
        } else {
            let take = self.whole_take(clip);
            sender.input(ComposerMsg::SendTake(take));
        }
    }
}
