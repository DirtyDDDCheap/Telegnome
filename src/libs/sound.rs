//! Plays one local file (GStreamer), at any speed with its pitch kept: a sound, or a video whose
//! pictures go to the caller.

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use gstreamer as gst;
use gstreamer::prelude::*;
use relm4::gtk::glib;

use crate::libs::camera::{Frame, read_frame};

/// Runs on a streaming thread.
pub type OnFrame = Box<dyn Fn(Frame) + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// The length and the position are known from here on.
    Ready,
    Ended,
    Failed,
}

/// Dropping it stops the sound.
pub struct Sound {
    playbin: gst::Element,
    rate: Rc<Cell<f64>>,
    /// Where it was last: unknown for a moment after a jump.
    last: Cell<Duration>,
    _watch: gst::bus::BusWatchGuard,
}

impl Sound {
    /// Opens a file, paused; `on_event` runs on the main loop. Without `on_frame` only its sound
    /// plays.
    pub fn open(
        path: &Path,
        rate: f64,
        on_frame: Option<OnFrame>,
        on_event: impl Fn(Event) + 'static,
    ) -> Option<Self> {
        gst::init().ok()?;
        let uri = glib::filename_to_uri(path, None).ok()?;
        let playbin = gst::ElementFactory::make("playbin").build().ok()?;
        if let Some(on_frame) = on_frame {
            playbin.set_property_from_str("flags", "video+audio+soft-volume");
            playbin.set_property("video-sink", frame_sink(on_frame)?);
        } else {
            // Without the video flag: a song's cover would open a window of its own.
            playbin.set_property_from_str("flags", "audio+soft-volume");
        }
        playbin.set_property("uri", uri.as_str());
        if let Ok(filter) = gst::ElementFactory::make("scaletempo").build() {
            playbin.set_property("audio-filter", &filter);
        }

        let rate = Rc::new(Cell::new(rate));
        let watch = playbin
            .bus()?
            .add_watch_local({
                let (playbin, rate, is_ready) =
                    (playbin.downgrade(), rate.clone(), Cell::new(false));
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
                        gst::MessageView::Eos(_) => on_event(Event::Ended),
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
            _watch: watch,
        };
        sound.playbin.set_state(gst::State::Paused).ok()?;
        Some(sound)
    }

    pub fn set_playing(&self, is_playing: bool) {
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

    pub fn seek(&self, position: Duration) {
        self.last.set(position);
        seek(&self.playbin, self.rate.get(), position);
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
    sink.connect("new-sample", false, move |values| {
        let frame = values[0]
            .get::<gst::Element>()
            .ok()
            .and_then(|sink| sink.emit_by_name::<Option<gst::Sample>>("pull-sample", &[]))
            .and_then(|sample| read_frame(&sample));
        if let Some(frame) = frame {
            on_frame(frame);
        }
        Some(gst::FlowReturn::Ok.to_value())
    });
    Some(sink)
}

fn seek(playbin: &gst::Element, rate: f64, position: Duration) {
    let position = gst::ClockTime::try_from(position).unwrap_or_default();
    let _ = playbin.seek(
        rate,
        gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE,
        gst::SeekType::Set,
        position,
        gst::SeekType::None,
        gst::ClockTime::NONE,
    );
}
