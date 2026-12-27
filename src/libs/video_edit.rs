//! Writes a part of a video as a new MP4 file (GStreamer): a stretch of its time, and a piece of
//! its picture.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use gstreamer as gst;
use gstreamer::prelude::*;
use relm4::gtk::glib;

use crate::libs::video_note::first_available;
use crate::libs::{paths, sound};

/// The cache directory of the new files.
pub const DIRECTORY: &str = "edited-videos";
/// Larger videos are made smaller.
const MAX_SIDE: f64 = 1920.0;
/// Enough for clean pictures at 30 a second.
const BITS_PER_PIXEL: f64 = 0.1;
const FRAMES: f64 = 30.0;
const MIN_KILOBITS: f64 = 600.0;
/// The best first.
const ENCODERS: [&str; 3] = ["x264enc", "vah264enc", "openh264enc"];
const PROGRESS_STEPS: f64 = 1000.0;
/// To open the file, and between two pictures.
const PATIENCE: Duration = Duration::from_secs(20);

/// What to keep.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edit {
    pub start: Duration,
    pub end: Duration,
    /// Quarter turns clockwise, before mirroring.
    pub turns: u8,
    pub is_mirrored: bool,
    pub area: Area,
}

/// A piece of the turned picture; its sides are 1 long.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Shared with the thread that writes.
#[derive(Default)]
pub struct Progress {
    done: AtomicU32,
    is_cancelled: AtomicBool,
}

impl Progress {
    /// From 0 to 1.
    pub fn done(&self) -> f64 {
        f64::from(self.done.load(Ordering::Relaxed)) / PROGRESS_STEPS
    }

    pub fn cancel(&self) {
        self.is_cancelled.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.is_cancelled.load(Ordering::Relaxed)
    }
}

/// Blocks until the file is complete. `size` is that of the picture as it is seen. `None` when it
/// was cancelled or can't be done.
pub fn write(
    path: &Path,
    size: (i32, i32),
    edit: Edit,
    progress: &Arc<Progress>,
) -> Option<PathBuf> {
    sound::init()?;
    let new = paths::new_cache_file(DIRECTORY, "mp4").ok()?;
    // The one of the graphics chip may refuse a size.
    let is_done = ENCODERS.iter().any(|encoder| {
        !progress.is_cancelled()
            && gst::ElementFactory::find(encoder).is_some()
            && Writer::new(path, &new, size, edit, encoder)
                .and_then(|writer| writer.run(edit, progress))
                .is_some()
    });
    if !is_done {
        let _ = std::fs::remove_file(&new);
        return None;
    }
    Some(new)
}

struct Writer {
    pipeline: gst::Pipeline,
    /// The source's pads, held back until the start is found.
    held: Arc<Mutex<Vec<(gst::Pad, gst::PadProbeId)>>>,
}

impl Writer {
    fn new(path: &Path, new: &Path, size: (i32, i32), edit: Edit, encoder: &str) -> Option<Self> {
        let pipeline = gst::parse::launch(&video_chain(size, edit, encoder))
            .ok()?
            .downcast::<gst::Pipeline>()
            .ok()?;
        pipeline
            .by_name("file")?
            .set_property("location", new.to_string_lossy().as_ref());
        let uri = glib::filename_to_uri(path, None).ok()?;
        let source = gst::ElementFactory::make("uridecodebin")
            .name("source")
            .property("uri", uri.as_str())
            .build()
            .ok()?;
        pipeline.add(&source).ok()?;

        let held = Arc::<Mutex<Vec<_>>>::default();
        let (weak, pads) = (pipeline.downgrade(), held.clone());
        source.connect_pad_added(move |_, pad| {
            let Some(pipeline) = weak.upgrade() else {
                return;
            };
            if link(&pipeline, pad).is_some() {
                let blocking = gst::PadProbeType::BLOCK_DOWNSTREAM;
                if let Some(id) = pad.add_probe(blocking, |_, _| gst::PadProbeReturn::Ok)
                    && let Ok(mut pads) = pads.lock()
                {
                    pads.push((pad.clone(), id));
                }
            }
        });
        Some(Self { pipeline, held })
    }

    fn run(&self, edit: Edit, progress: &Arc<Progress>) -> Option<()> {
        let (opened, is_open) = mpsc::channel();
        self.pipeline
            .by_name("source")?
            .connect_no_more_pads(move |_| {
                let _ = opened.send(());
            });
        self.pipeline.set_state(gst::State::Paused).ok()?;
        is_open.recv_timeout(PATIENCE).ok()?;

        // Before the first picture reaches the encoder: it can't go back.
        let pads = std::mem::take(&mut *self.held.lock().ok()?);
        let time = |at: Duration| gst::ClockTime::try_from(at).ok();
        let seek = gst::event::Seek::new(
            1.0,
            gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE,
            gst::SeekType::Set,
            time(edit.start)?,
            gst::SeekType::Set,
            time(edit.end)?,
        );
        if !pads.first()?.0.send_event(seek) {
            return None;
        }
        self.follow(edit, progress)?;
        for (pad, id) in pads {
            pad.remove_probe(id);
        }
        self.pipeline.set_state(gst::State::Playing).ok()?;
        self.wait(progress)
    }

    fn follow(&self, edit: Edit, progress: &Arc<Progress>) -> Option<()> {
        let length = (edit.end - edit.start).as_secs_f64();
        let progress = progress.clone();
        let pad = self.pipeline.by_name("cut")?.static_pad("src")?;
        pad.add_probe(gst::PadProbeType::BUFFER, move |_, info| {
            if let Some(at) = info.buffer().and_then(|buffer| buffer.pts()) {
                let passed = Duration::from(at).saturating_sub(edit.start);
                let part = (passed.as_secs_f64() / length).clamp(0.0, 1.0);
                let steps = (part * PROGRESS_STEPS) as u32;
                progress.done.store(steps, Ordering::Relaxed);
            }
            gst::PadProbeReturn::Ok
        });
        Some(())
    }

    fn wait(&self, progress: &Progress) -> Option<()> {
        let bus = self.pipeline.bus()?;
        let kinds = [gst::MessageType::Eos, gst::MessageType::Error];
        let (mut done, mut quiet) = (0.0, Duration::ZERO);
        let step = Duration::from_millis(100);
        loop {
            let message = bus.timed_pop_filtered(gst::ClockTime::try_from(step).ok()?, &kinds);
            match message.as_ref().map(|message| message.view()) {
                Some(gst::MessageView::Eos(_)) => return Some(()),
                Some(gst::MessageView::Error(error)) => {
                    eprintln!("Can't write the video: {}", error.error());
                    return None;
                }
                _ => {}
            }
            // A broken file may stop without a word.
            quiet = if progress.done() == done {
                quiet + step
            } else {
                Duration::ZERO
            };
            done = progress.done();
            if progress.is_cancelled() || quiet > PATIENCE {
                return None;
            }
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

/// Connects the first picture and the first sound of the file.
fn link(pipeline: &gst::Pipeline, pad: &gst::Pad) -> Option<()> {
    let caps = pad.current_caps().unwrap_or_else(|| pad.query_caps(None));
    let kind = caps.structure(0)?.name().to_string();
    let sink = if kind.starts_with("video/") {
        pipeline.by_name("picture")?.static_pad("sink")?
    } else if kind.starts_with("audio/") && pipeline.by_name("sound").is_none() {
        let encoder =
            first_available(&["fdkaacenc bitrate=128000", "avenc_aac bitrate=128000"]).ok()?;
        // A muxer waits for every stream it was promised, so this is only for files with sound.
        let sound = gst::parse::bin_from_description_with_name(
            &format!(
                "queue ! audioconvert ! audioresample \
                 ! audio/x-raw,channels=[1,2],rate=[8000,48000] ! {encoder} ! aacparse ! queue"
            ),
            true,
            "sound",
        )
        .ok()?;
        pipeline.add(&sound).ok()?;
        sound.link(&pipeline.by_name("mux")?).ok()?;
        sound.sync_state_with_parent().ok()?;
        sound.static_pad("sink")?
    } else {
        return None;
    };
    if sink.is_linked() {
        return None;
    }
    pad.link(&sink).ok().map(|_| ())
}

fn video_chain(size: (i32, i32), edit: Edit, encoder: &str) -> String {
    let turn = match edit.turns % 4 {
        1 => "clockwise",
        2 => "rotate-180",
        3 => "counterclockwise",
        _ => "none",
    };
    let mirror = if edit.is_mirrored {
        "horizontal-flip"
    } else {
        "none"
    };
    let (width, height) = if edit.turns % 2 == 1 {
        (size.1, size.0)
    } else {
        size
    };
    let Cut {
        left,
        top,
        right,
        bottom,
        new,
    } = cut((width, height), edit.area);
    let settings = settings(encoder, kilobits(new));
    format!(
        "queue name=picture ! videoflip video-direction=auto ! videoflip method={turn} \
         ! videoflip method={mirror} ! videoconvertscale \
         ! video/x-raw,width={width},height={height},pixel-aspect-ratio=1/1 \
         ! videocrop name=cut left={left} top={top} right={right} bottom={bottom} \
         ! videoconvertscale ! video/x-raw,width={},height={},pixel-aspect-ratio=1/1 \
         ! {encoder} {settings} ! h264parse ! queue ! mux. \
         mp4mux name=mux faststart=true ! filesink name=file",
        new.0, new.1
    )
}

fn settings(encoder: &str, kilobits: i32) -> String {
    match encoder {
        "x264enc" => format!("bitrate={kilobits} speed-preset=veryfast key-int-max=120"),
        "vah264enc" => format!("bitrate={kilobits} rate-control=vbr key-int-max=120"),
        _ => format!(
            "bitrate={} rate-control=bitrate gop-size=120",
            kilobits * 1000
        ),
    }
}

#[derive(Debug, PartialEq)]
struct Cut {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    /// H.264 has only even sides.
    new: (i32, i32),
}

fn cut((width, height): (i32, i32), area: Area) -> Cut {
    let part = |start: f64, length: f64, whole: i32| {
        let side = f64::from(whole);
        let before = ((start * side).round() as i32).clamp(0, whole - 2);
        let kept = ((length * side).round() as i32).clamp(2, whole - before);
        (before, whole - before - kept, kept)
    };
    let (left, right, kept_width) = part(area.x, area.width, width);
    let (top, bottom, kept_height) = part(area.y, area.height, height);
    let scale = (MAX_SIDE / f64::from(kept_width.max(kept_height))).min(1.0);
    let even = |side: i32| (((f64::from(side) * scale) / 2.0).round() as i32 * 2).max(16);
    Cut {
        left,
        top,
        right,
        bottom,
        new: (even(kept_width), even(kept_height)),
    }
}

fn kilobits((width, height): (i32, i32)) -> i32 {
    let bits = f64::from(width) * f64::from(height) * FRAMES * BITS_PER_PIXEL;
    (bits / 1000.0).max(MIN_KILOBITS) as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::libs::video_clip::VideoClip;

    const WHOLE: Area = Area {
        x: 0.0,
        y: 0.0,
        width: 1.0,
        height: 1.0,
    };

    /// Six seconds, 320 by 180: the left half is red and the right one blue.
    fn sample(name: &str, sound: &str) -> PathBuf {
        gst::init().unwrap();
        let path = glib::tmp_dir().join(name);
        let video = first_available(&["openh264enc", "x264enc", "vah264enc"]).unwrap();
        let half = "video/x-raw,width=160,height=180,framerate=30/1";
        let pipeline = gst::parse::launch(&format!(
            "videomixer name=mix sink_1::xpos=160 ! videoconvert ! {video} ! h264parse ! mux. \
             videotestsrc num-buffers=180 pattern=red ! {half} ! mix.sink_0 \
             videotestsrc num-buffers=180 pattern=blue ! {half} ! mix.sink_1 \
             {sound} mp4mux name=mux ! filesink location={}",
            path.display()
        ))
        .unwrap();
        pipeline.set_state(gst::State::Playing).unwrap();
        let kinds = [gst::MessageType::Eos, gst::MessageType::Error];
        let end = pipeline
            .bus()
            .unwrap()
            .timed_pop_filtered(gst::ClockTime::from_seconds(20), &kinds)
            .unwrap();
        assert!(matches!(end.view(), gst::MessageView::Eos(_)), "{end:?}");
        pipeline.set_state(gst::State::Null).unwrap();
        path
    }

    fn written(source: &Path, edit: Edit) -> VideoClip {
        let progress = Arc::<Progress>::default();
        let path = write(source, (320, 180), edit, &progress).unwrap();
        let clip = VideoClip::read(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        std::fs::remove_file(source).unwrap();
        clip
    }

    #[test]
    fn keeps_only_the_wanted_time_and_the_sound() {
        let sound = "audiotestsrc num-buffers=258 ! audio/x-raw,rate=44100 ! avenc_aac \
                     ! aacparse ! mux.";
        let source = sample("ggram-cut-time.mp4", sound);
        let edit = Edit {
            start: Duration::from_secs(2),
            end: Duration::from_millis(4500),
            turns: 0,
            is_mirrored: false,
            area: WHOLE,
        };
        let clip = written(&source, edit);
        let off = clip.length.abs_diff(Duration::from_millis(2500));
        assert!(off < Duration::from_millis(120), "{:?}", clip.length);
        assert_eq!((clip.first.width, clip.first.height), (320, 180));
    }

    #[test]
    fn a_turned_piece_is_the_shown_one() {
        // Turned clockwise, the red half is at the top.
        let source = sample("ggram-cut-turned.mp4", "");
        let edit = Edit {
            start: Duration::ZERO,
            end: Duration::from_secs(1),
            turns: 1,
            is_mirrored: false,
            area: Area {
                height: 0.4,
                ..WHOLE
            },
        };
        let clip = written(&source, edit);
        assert_eq!((clip.first.width, clip.first.height), (180, 128));
        let middle = clip.first.stride * 64 + 90 * 3;
        let pixel = &clip.first.bytes[middle..middle + 3];
        assert!(pixel[0] > 200 && pixel[2] < 60, "{pixel:?}");
    }

    #[test]
    fn large_videos_get_smaller_and_sides_even() {
        let cut = cut((3840, 2161), WHOLE);
        assert_eq!(cut.new, (1920, 1080));
        assert_eq!((cut.right, cut.bottom), (0, 0));
    }
}
