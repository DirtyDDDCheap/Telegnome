//! Records a round video message (GStreamer): the camera's middle square and the microphone in
//! one MP4 file.

use std::os::fd::{AsRawFd, OwnedFd};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gettextrs::gettext;
use gstreamer as gst;
use gstreamer::prelude::*;
use relm4::gtk::glib;

use crate::libs::camera::{Frame, read_frame};
use crate::libs::paths;
use crate::libs::recorder::{self, Clip};

/// The cache directory of the recordings.
pub const DIRECTORY: &str = "video-notes";
/// Width and height of the picture.
pub const SIDE: i32 = 400;
/// Telegram takes no longer ones.
pub const MAX_DURATION: Duration = Duration::from_secs(60);

const BYTES_PER_PIXEL: usize = 4;
const VIDEO_ENCODERS: [&str; 3] = [
    "openh264enc bitrate=1000000 gop-size=60",
    "x264enc bitrate=1000 key-int-max=60 tune=zerolatency speed-preset=veryfast",
    "vah264enc bitrate=1000 key-int-max=60",
];
const AUDIO_ENCODERS: [&str; 2] = ["fdkaacenc bitrate=64000", "avenc_aac bitrate=64000"];

#[derive(Debug)]
pub enum Event {
    /// The loudness (as in a voice message) and the time since the first picture.
    Level {
        level: u8,
        elapsed: Duration,
    },
    /// The file is complete after `stop`.
    Done(Clip),
    Failed(String),
}

/// Where picture and sound come from, as GStreamer writes them.
pub struct Sources {
    pub camera: String,
    pub microphone: String,
}

impl Sources {
    pub fn of_devices(remote: Option<&OwnedFd>) -> Result<Self, String> {
        gst::init().map_err(|error| error.to_string())?;
        let camera = match remote {
            Some(fd) => format!("pipewiresrc fd={}", fd.as_raw_fd()),
            None => "pipewiresrc".to_owned(),
        };
        let microphone = recorder::source()?
            .factory()
            .map(|factory| factory.name().to_string())
            .ok_or_else(|| gettext("No microphone found"))?;
        Ok(Self {
            // Without the caps PipeWire can't tell that a camera is wanted.
            camera: format!("{camera} ! video/x-raw;image/jpeg ! decodebin"),
            microphone,
        })
    }
}

/// A recording in progress. Dropping it turns the camera off; `cancel` also deletes the file.
pub struct VideoRecorder {
    pipeline: gst::Pipeline,
    path: PathBuf,
    _watch: gst::bus::BusWatchGuard,
    /// PipeWire's connection from the portal, open while the pipeline uses it.
    remote: Option<OwnedFd>,
}

impl VideoRecorder {
    /// `on_frame` runs on a streaming thread, `on_event` on the main loop.
    pub fn start(
        sources: &Sources,
        remote: Option<OwnedFd>,
        on_frame: impl Fn(Frame) + Send + Sync + 'static,
        on_event: impl Fn(Event) + 'static,
    ) -> Result<Self, String> {
        gst::init().map_err(|error| error.to_string())?;
        let path = paths::new_cache_file(DIRECTORY, "mp4").map_err(|error| error.to_string())?;
        let pipeline = gst::parse::launch(&description(sources)?)
            .map_err(|error| error.to_string())?
            .downcast::<gst::Pipeline>()
            .map_err(|_| gettext("The camera could not start"))?;
        let element = |name: &str| {
            pipeline
                .by_name(name)
                .ok_or_else(|| gettext("The camera could not start"))
        };

        element("file")?.set_property("location", path.to_string_lossy().as_ref());
        cut_to_circle(&element("circle")?);
        start_together(&element("circle")?, &element("sound")?);
        element("preview")?.connect("new-sample", false, move |values| {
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

        let bus = pipeline
            .bus()
            .ok_or_else(|| gettext("The recording pipeline has no bus"))?;
        let watch = watch_bus(&bus, path.clone(), on_event).map_err(|error| error.to_string())?;
        // A failure reaches `on_event` through the bus.
        pipeline.call_async(|pipeline| {
            let _ = pipeline.set_state(gst::State::Playing);
        });
        Ok(Self {
            pipeline,
            path,
            _watch: watch,
            remote,
        })
    }

    /// Ends the recording; `Event::Done` follows once the file is complete.
    pub fn stop(&self) {
        // Behind the sources: `pipewiresrc` doesn't always pass the end on.
        self.pipeline.call_async(|pipeline| {
            for name in ["circle", "sound"] {
                if let Some(pad) = pipeline
                    .by_name(name)
                    .and_then(|element| element.static_pad("sink"))
                {
                    pad.send_event(gst::event::Eos::new());
                }
            }
        });
    }

    pub fn cancel(self) {
        let path = self.path.clone();
        drop(self);
        let _ = std::fs::remove_file(path);
    }
}

impl Drop for VideoRecorder {
    fn drop(&mut self) {
        // Off the main thread: `pipewiresrc` can block here after a failed start.
        let remote = self.remote.take();
        self.pipeline.call_async(move |pipeline| {
            let _ = pipeline.set_state(gst::State::Null);
            drop(remote);
        });
    }
}

fn description(sources: &Sources) -> Result<String, String> {
    let Sources { camera, microphone } = sources;
    let (video, audio) = encoders()?;
    Ok(format!(
        "{camera} ! queue ! videoconvert ! aspectratiocrop aspect-ratio=1/1 ! videoscale \
         ! videorate skip-to-first=true \
         ! video/x-raw,format=RGBx,width={SIDE},height={SIDE},framerate=30/1,pixel-aspect-ratio=1/1 \
         ! identity name=circle ! tee name=pictures \
         pictures. ! queue ! videoconvert ! {video} ! h264parse ! queue ! mux. \
         pictures. ! queue leaky=downstream max-size-buffers=2 ! videoconvert \
         ! video/x-raw,format=RGB \
         ! appsink name=preview emit-signals=true sync=false max-buffers=1 drop=true \
         {microphone} ! queue ! audioconvert ! audioresample ! identity name=sound ! level \
         ! {audio} ! aacparse ! queue ! mux. \
         mp4mux name=mux faststart=true ! filesink name=file"
    ))
}

/// For the pictures and for the sound.
pub fn encoders() -> Result<(&'static str, &'static str), String> {
    Ok((
        first_available(&VIDEO_ENCODERS)?,
        first_available(&AUDIO_ENCODERS)?,
    ))
}

/// Of elements with their settings, the first one that is installed.
pub(super) fn first_available<'a>(encoders: &[&'a str]) -> Result<&'a str, String> {
    encoders
        .iter()
        .find(|encoder| {
            let name = encoder.split(' ').next().unwrap_or_default();
            gst::ElementFactory::find(name).is_some()
        })
        .copied()
        .ok_or_else(|| gettext("This computer can't encode video"))
}

/// Telegram wants nothing in the file outside the visible circle.
fn cut_to_circle(element: &gst::Element) {
    let Some(pad) = element.static_pad("sink") else {
        return;
    };
    let margins = circle_margins(SIDE as usize);
    pad.add_probe(gst::PadProbeType::BUFFER, move |_, info| {
        if let Some(buffer) = info.buffer_mut()
            && let Ok(mut data) = buffer.make_mut().map_writable()
        {
            let row_bytes = SIDE as usize * BYTES_PER_PIXEL;
            for (row, margin) in data.chunks_exact_mut(row_bytes).zip(&margins) {
                let margin = margin * BYTES_PER_PIXEL;
                row[..margin].fill(u8::MAX);
                row[row_bytes - margin..].fill(u8::MAX);
            }
        }
        gst::PadProbeReturn::Ok
    });
}

/// How many pixels on each side of a row lie outside the circle.
fn circle_margins(side: usize) -> Vec<usize> {
    let radius = side as f64 / 2.0;
    (0..side)
        .map(|row| {
            let height = row as f64 + 0.5 - radius;
            let half_width = (radius * radius - height * height).sqrt();
            (radius - half_width).floor() as usize
        })
        .collect()
}

/// A camera takes a moment to start: the sound waits for its first picture.
fn start_together(pictures: &gst::Element, sound: &gst::Element) {
    let has_picture = Arc::new(AtomicBool::new(false));
    if let Some(pad) = pictures.static_pad("src") {
        let has_picture = has_picture.clone();
        pad.add_probe(gst::PadProbeType::BUFFER, move |_, _| {
            has_picture.store(true, Ordering::Release);
            gst::PadProbeReturn::Remove
        });
    }
    if let Some(pad) = sound.static_pad("sink") {
        pad.add_probe(gst::PadProbeType::BUFFER, move |_, _| {
            if has_picture.load(Ordering::Acquire) {
                gst::PadProbeReturn::Remove
            } else {
                gst::PadProbeReturn::Drop
            }
        });
    }
}

fn watch_bus(
    bus: &gst::Bus,
    path: PathBuf,
    on_event: impl Fn(Event) + 'static,
) -> Result<gst::bus::BusWatchGuard, glib::BoolError> {
    let mut start = None;
    let mut elapsed = Duration::ZERO;
    let mut levels = Vec::new();
    bus.add_watch_local(move |_, message| match message.view() {
        gst::MessageView::Element(_) => {
            let reading = message
                .structure()
                .filter(|structure| structure.has_name("level"))
                .and_then(recorder::reading);
            if let Some((level, end)) = reading {
                elapsed = end.saturating_sub(*start.get_or_insert(end));
                levels.push(level);
                on_event(Event::Level { level, elapsed });
            }
            glib::ControlFlow::Continue
        }
        gst::MessageView::Eos(_) => {
            on_event(Event::Done(Clip {
                path: path.clone(),
                length: elapsed,
                levels: std::mem::take(&mut levels),
            }));
            glib::ControlFlow::Break
        }
        gst::MessageView::Error(error) => {
            on_event(Event::Failed(error.error().to_string()));
            glib::ControlFlow::Break
        }
        _ => glib::ControlFlow::Continue,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_circle_touches_the_middle_of_each_side() {
        let margins = circle_margins(400);
        assert_eq!(margins[200], 0);
        assert!(margins[0] > 180);
        assert_eq!(margins[0], margins[399]);
    }

    #[test]
    fn records_picture_and_sound_into_one_file() {
        let sources = Sources {
            camera: "videotestsrc is-live=true ! video/x-raw,width=640,height=480,framerate=30/1"
                .to_owned(),
            microphone: "audiotestsrc is-live=true".to_owned(),
        };
        let main_loop = glib::MainLoop::new(None, false);
        let clip = std::rc::Rc::new(std::cell::RefCell::new(None));
        let (quit, done) = (main_loop.clone(), clip.clone());
        let recorder = VideoRecorder::start(
            &sources,
            None,
            |frame| assert_eq!((frame.width, frame.height), (SIDE, SIDE)),
            move |event| match event {
                Event::Done(clip) => {
                    done.replace(Some(clip));
                    quit.quit();
                }
                Event::Failed(error) => panic!("{error}"),
                Event::Level { .. } => {}
            },
        )
        .unwrap();
        let recorder = std::rc::Rc::new(recorder);
        let stopping = recorder.clone();
        glib::timeout_add_local_once(Duration::from_millis(2200), move || stopping.stop());
        main_loop.run();

        let clip = clip.take().unwrap();
        assert_eq!(clip.length.as_secs_f64().round(), 2.0);
        assert!(!clip.levels.is_empty());
        assert!(std::fs::metadata(&clip.path).unwrap().len() > 10_000);
        if let Ok(kept) = std::env::var("KEEP_VIDEO_NOTE") {
            std::fs::copy(&clip.path, kept).unwrap();
        }
        std::fs::remove_file(clip.path).unwrap();
    }
}
