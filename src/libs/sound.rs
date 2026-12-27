//! Plays one local file (GStreamer), at any speed with its pitch kept: a sound, or a video whose
//! pictures go to the caller.

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gstreamer as gst;
use gstreamer::prelude::*;
use relm4::gtk::{gdk, glib};

use crate::libs::camera::{Frame, read_frame};

/// Runs on a streaming thread.
pub type OnFrame = Box<dyn Fn(Frame) + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// The length and the position are known from here on.
    Ready,
    /// A jump to another place, or to another speed, is over.
    Moved,
    Ended,
    Failed,
}

/// What becomes of the pictures of a video.
pub enum Pictures {
    None,
    Frames(OnFrame),
    To(gst::Element),
}

/// Dropping it stops the sound.
pub struct Sound {
    playbin: gst::Element,
    rate: Rc<Cell<f64>>,
    /// Where it was last: unknown for a moment after a jump.
    last: Cell<Duration>,
    is_playing: Cell<bool>,
    is_over: Rc<Cell<bool>>,
    /// Where to go on after a restart.
    restart: Rc<Cell<Option<Duration>>>,
    _watch: gst::bus::BusWatchGuard,
}

impl Sound {
    /// Opens a file, paused; `on_event` runs on the main loop.
    pub fn open(
        path: &Path,
        rate: f64,
        pictures: Pictures,
        on_event: impl Fn(Event) + 'static,
    ) -> Option<Self> {
        init()?;
        let uri = glib::filename_to_uri(path, None).ok()?;
        let playbin = gst::ElementFactory::make("playbin").build().ok()?;
        let sink = match pictures {
            Pictures::None => None,
            Pictures::Frames(on_frame) => Some(frame_sink(on_frame)?),
            Pictures::To(sink) => Some(sink),
        };
        if let Some(sink) = sink {
            playbin.set_property_from_str("flags", "video+audio+soft-volume");
            playbin.set_property("video-sink", sink);
        } else {
            // Without the video flag: a song's cover would open a window of its own.
            playbin.set_property_from_str("flags", "audio+soft-volume");
        }
        playbin.set_property("uri", uri.as_str());
        if let Ok(filter) = gst::ElementFactory::make("scaletempo").build() {
            playbin.set_property("audio-filter", &filter);
        }

        let rate = Rc::new(Cell::new(rate));
        let is_over = Rc::new(Cell::new(false));
        let restart = Rc::new(Cell::new(None::<Duration>));
        let watch = playbin
            .bus()?
            .add_watch_local({
                let (playbin, rate, is_ready) =
                    (playbin.downgrade(), rate.clone(), Cell::new(false));
                let (is_over, restart) = (is_over.clone(), restart.clone());
                move |_, message| {
                    match message.view() {
                        gst::MessageView::AsyncDone(_) if !is_ready.replace(true) => {
                            if let Some(playbin) = playbin.upgrade()
                                && rate.get() != 1.0
                            {
                                seek(&playbin, rate.get(), Duration::ZERO);
                            }
                            on_event(Event::Ready);
                        }
                        gst::MessageView::AsyncDone(_) => {
                            match (playbin.upgrade(), restart.take()) {
                                (Some(playbin), Some(position)) => {
                                    seek(&playbin, rate.get(), position);
                                }
                                _ => on_event(Event::Moved),
                            }
                        }
                        gst::MessageView::Eos(_) => {
                            is_over.set(true);
                            on_event(Event::Ended);
                        }
                        gst::MessageView::Error(_) => on_event(Event::Failed),
                        _ => {}
                    }
                    glib::ControlFlow::Continue
                }
            })
            .ok()?;
        let sound = Self {
            playbin,
            rate,
            last: Cell::default(),
            is_playing: Cell::default(),
            is_over,
            restart,
            _watch: watch,
        };
        sound.playbin.set_state(gst::State::Paused).ok()?;
        Some(sound)
    }

    pub fn set_playing(&self, is_playing: bool) {
        self.is_playing.set(is_playing);
        let state = if is_playing {
            gst::State::Playing
        } else {
            gst::State::Paused
        };
        let _ = self.playbin.set_state(state);
    }

    pub fn position(&self) -> Duration {
        if let Some(position) = self.playbin.query_position::<gst::ClockTime>() {
            self.last.set(position.into());
        }
        self.last.get()
    }

    pub fn duration(&self) -> Option<Duration> {
        self.playbin
            .query_duration::<gst::ClockTime>()
            .map(Into::into)
    }

    /// `Event::Moved` follows, unless it returns false.
    pub fn seek(&self, position: Duration) -> bool {
        self.last.set(position);
        if self.is_over.take() && has_decoder(&self.playbin, "openh264dec") {
            // After the end this decoder gives no more pictures (GStreamer 1.28).
            self.restart.set(Some(position));
            let _ = self.playbin.set_state(gst::State::Ready);
            self.set_playing(self.is_playing.get());
            return true;
        }
        seek(&self.playbin, self.rate.get(), position)
    }

    pub fn set_rate(&self, rate: f64) {
        self.rate.set(rate);
        self.seek(self.position());
    }

    /// From 0 to 1, as loud as it sounds: the scale of the ear, not of the samples.
    pub fn set_volume(&self, volume: f64) {
        self.playbin.set_property("volume", volume.powi(3));
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        let _ = self.playbin.set_state(gst::State::Null);
    }
}

pub fn init() -> Option<()> {
    gst::init().ok()?;
    thread_local! {
        static RANKED: Cell<bool> = const { Cell::new(false) };
    }
    if !RANKED.replace(true) {
        spare_nvidia();
    }
    Some(())
}

/// In a computer with two graphics chips, videos are decoded by the one that draws the desktop:
/// GStreamer finds both equally good, and the Nvidia chip would wake up for every video.
fn spare_nvidia() {
    let registry = gst::Registry::get();
    for decoder in registry.features_by_plugin("nvcodec") {
        let other = (decoder.name().strip_prefix("nv"))
            .filter(|name| name.ends_with("dec"))
            .and_then(|name| registry.lookup_feature(&format!("va{name}")));
        if let Some(other) = other {
            decoder.set_rank(other.rank() - 1);
        }
    }
}

/// Shows the pictures in GTK, straight from the graphics chip where it can.
pub fn screen_sink() -> Option<(gst::Element, gdk::Paintable)> {
    init()?;
    let sink = gst::ElementFactory::make("gtk4paintablesink")
        .build()
        .ok()?;
    let paintable = sink.property::<gdk::Paintable>("paintable");
    let has_gl = paintable
        .property::<Option<gdk::GLContext>>("gl-context")
        .is_some();
    if !has_gl {
        return Some((sink, paintable));
    }
    let gl_sink = gst::ElementFactory::make("glsinkbin")
        .property("sink", &sink)
        .build()
        .ok()?;
    Some((gl_sink, paintable))
}

/// playbin converts the pictures for it.
fn frame_sink(on_frame: OnFrame) -> Option<gst::Element> {
    let caps = gst::Caps::builder("video/x-raw")
        .field("format", "RGB")
        .build();
    let sink = gst::ElementFactory::make("appsink")
        .property("caps", caps)
        .property("emit-signals", true)
        .property("max-buffers", 1u32)
        .property("drop", true)
        .build()
        .ok()?;
    let on_frame = Arc::new(on_frame);
    // The second one is for a jump while paused.
    for (signal, pull) in [
        ("new-sample", "pull-sample"),
        ("new-preroll", "pull-preroll"),
    ] {
        let on_frame = on_frame.clone();
        sink.connect(signal, false, move |values| {
            let frame = values[0]
                .get::<gst::Element>()
                .ok()
                .and_then(|sink| sink.emit_by_name::<Option<gst::Sample>>(pull, &[]))
                .and_then(|sample| read_frame(&sample));
            if let Some(frame) = frame {
                on_frame(frame);
            }
            Some(gst::FlowReturn::Ok.to_value())
        });
    }
    Some(sink)
}

fn has_decoder(playbin: &gst::Element, name: &str) -> bool {
    let Some(playbin) = playbin.downcast_ref::<gst::Bin>() else {
        return false;
    };
    (playbin.iterate_recurse().into_iter().flatten())
        .filter_map(|element| element.factory())
        .any(|factory| factory.name() == name)
}

fn seek(playbin: &gst::Element, rate: f64, position: Duration) -> bool {
    let position = gst::ClockTime::try_from(position).unwrap_or_default();
    let result = playbin.seek(
        rate,
        gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE,
        gst::SeekType::Set,
        position,
        gst::SeekType::None,
        gst::ClockTime::NONE,
    );
    result.is_ok()
}
