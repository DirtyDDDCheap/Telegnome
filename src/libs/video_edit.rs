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
const MAX_SIDE: i32 = 1920;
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

impl Edit {
    pub fn whole(length: Duration) -> Self {
        Self {
            start: Duration::ZERO,
            end: length,
            turns: 0,
            is_mirrored: false,
            area: Area {
                x: 0.0,
                y: 0.0,
                width: 1.0,
                height: 1.0,
            },
        }
    }
}

/// How much a video is compressed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quality {
    /// 720 for "720p".
    pub lines: i32,
    longest_side: i32,
    video_kilobits: i32,
    audio_kilobits: i32,
    channels: i32,
}

const fn quality(
    lines: i32,
    longest_side: i32,
    video_kilobits: i32,
    (audio_kilobits, channels): (i32, i32),
) -> Quality {
    Quality {
        lines,
        longest_side,
        video_kilobits,
        audio_kilobits,
        channels,
    }
}

/// The numbers of Telegram for macOS, the smallest first.
pub const QUALITIES: [Quality; 5] = [
    quality(240, 480, 400, (32, 1)),
    quality(360, 640, 700, (32, 1)),
    quality(480, 848, 1600, (64, 2)),
    quality(720, 1280, 3000, (64, 2)),
    quality(1080, 1920, 6600, (64, 2)),
];

/// A new file isn't worth the loss unless it is this much smaller.
const WORTHWHILE: f64 = 0.9;
/// So much more is needed to keep a picture that was compressed already.
const COMPRESSED_AGAIN: f64 = 1.5;
const AUDIO_KILOBITS: i32 = 128;

/// The video that is cut.
#[derive(Clone, Debug)]
pub struct Source {
    pub path: PathBuf,
    /// That of the picture as it is seen.
    pub size: (i32, i32),
    pub length: Duration,
    pub bytes: i64,
    pub has_sound: bool,
}

/// What the new file is like.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    pub edit: Edit,
    /// `None` keeps the picture as good as it is.
    pub quality: Option<Quality>,
    pub has_sound: bool,
}

impl Source {
    pub fn is_whole(&self, edit: Edit) -> bool {
        edit == Edit::whole(self.length)
    }

    /// The size to expect.
    pub fn expected_bytes(&self, target: &Target) -> i64 {
        if target.quality.is_none() && self.is_whole(target.edit) {
            return self.bytes;
        }
        let (video, audio) = self.kilobits(target);
        let length = target.edit.end.saturating_sub(target.edit.start);
        (f64::from(video + audio) * 125.0 * length.as_secs_f64()) as i64
    }

    /// The ones that make this part smaller, the smallest first.
    pub fn qualities(&self, edit: Edit, has_sound: bool) -> Vec<Quality> {
        let target = |quality| Target {
            edit,
            quality,
            has_sound,
        };
        let new = self.cut(&target(None)).new;
        let most = self.expected_bytes(&target(None)) as f64 * WORTHWHILE;
        let mut qualities = QUALITIES.to_vec();
        qualities.retain(|quality| {
            // Cropped or odd sizes are a bit below the usual ones.
            let has_pixels = f64::from(new.0.max(new.1)) >= f64::from(quality.longest_side) * 0.9;
            has_pixels && (self.expected_bytes(&target(Some(*quality))) as f64) < most
        });
        qualities
    }

    /// Of the picture and of the sound.
    fn kilobits(&self, target: &Target) -> (i32, i32) {
        let (video, audio) = target.quality.map_or_else(
            || {
                let old = self.bytes as f64 / 125.0 / self.length.as_secs_f64().max(0.1);
                let most = (old * COMPRESSED_AGAIN).max(MIN_KILOBITS) as i32;
                (kilobits(self.cut(target).new).min(most), AUDIO_KILOBITS)
            },
            |quality| (quality.video_kilobits, quality.audio_kilobits),
        );
        let has_sound = self.has_sound && target.has_sound;
        (video, if has_sound { audio } else { 0 })
    }

    fn cut(&self, target: &Target) -> Cut {
        let max_side = target.quality.map_or(MAX_SIDE, |it| it.longest_side);
        cut(self.turned(target.edit), target.edit.area, max_side)
    }

    /// The size after turning.
    fn turned(&self, edit: Edit) -> (i32, i32) {
        if edit.turns % 2 == 1 {
            (self.size.1, self.size.0)
        } else {
            self.size
        }
    }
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

/// The only videos that Telegram makes GIFs of.
pub fn is_mp4(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("mp4"))
}

/// Blocks until the file is complete. `None` when it was cancelled or can't be done.
pub fn write(source: &Source, target: &Target, progress: &Arc<Progress>) -> Option<PathBuf> {
    sound::init()?;
    let new = paths::new_cache_file(DIRECTORY, "mp4").ok()?;
    let is_copied = !target.has_sound
        && target.quality.is_none()
        && source.is_whole(target.edit)
        && Writer::copying(&source.path, &new)
            .and_then(|writer| writer.copy(target, progress))
            .is_some();
    // The one of the graphics chip may refuse a size.
    let is_done = is_copied
        || ENCODERS.iter().any(|encoder| {
            !progress.is_cancelled()
                && gst::ElementFactory::find(encoder).is_some()
                && Writer::encoding(source, target, encoder, &new)
                    .and_then(|writer| writer.run(target, progress))
                    .is_some()
        });
    if !is_done {
        let _ = std::fs::remove_file(&new);
        return None;
    }
    progress
        .done
        .store(PROGRESS_STEPS as u32, Ordering::Relaxed);
    Some(new)
}

struct Writer {
    pipeline: gst::Pipeline,
    /// The source's pads, held back until the start is found.
    held: Arc<Mutex<Vec<(gst::Pad, gst::PadProbeId)>>>,
}

impl Writer {
    fn open(chain: &str, new: &Path) -> Option<Self> {
        let pipeline = gst::parse::launch(chain)
            .ok()?
            .downcast::<gst::Pipeline>()
            .ok()?;
        pipeline
            .by_name("file")?
            .set_property("location", new.to_string_lossy().as_ref());
        Some(Self {
            pipeline,
            held: Arc::default(),
        })
    }

    /// Only leaves the sound out. Works with H.264, the kind of video that every app plays.
    fn copying(path: &Path, new: &Path) -> Option<Self> {
        let writer = Self::open(
            "filesrc name=old ! parsebin name=source \
             h264parse name=cut ! queue ! mp4mux faststart=true ! filesink name=file",
            new,
        )?;
        let pipeline = &writer.pipeline;
        pipeline
            .by_name("old")?
            .set_property("location", path.to_string_lossy().as_ref());
        let weak = pipeline.downgrade();
        pipeline
            .by_name("source")?
            .connect_pad_added(move |source, pad| {
                let caps = pad.current_caps().unwrap_or_else(|| pad.query_caps(None));
                let kind = caps.structure(0).map(|kind| kind.name().to_string());
                let kind = kind.unwrap_or_default();
                if kind == "video/x-h264" {
                    let sink = weak
                        .upgrade()
                        .and_then(|pipeline| pipeline.by_name("cut")?.static_pad("sink"));
                    if let Some(sink) = sink.filter(|sink| !sink.is_linked()) {
                        let _ = pad.link(&sink);
                    }
                } else if kind.starts_with("video/") {
                    gst::element_error!(source, gst::StreamError::WrongType, ["{kind}"]);
                }
            });
        Some(writer)
    }

    fn copy(&self, target: &Target, progress: &Arc<Progress>) -> Option<()> {
        self.follow(target.edit, progress)?;
        self.pipeline.set_state(gst::State::Playing).ok()?;
        self.wait(progress)
    }

    fn encoding(from: &Source, target: &Target, encoder: &str, new: &Path) -> Option<Self> {
        let writer = Self::open(&chain(from, target, encoder), new)?;
        let (pipeline, held) = (&writer.pipeline, &writer.held);
        let sound = target.has_sound.then(|| {
            let channels = target.quality.map_or(2, |it| it.channels);
            (from.kilobits(target).1, channels)
        });
        let uri = glib::filename_to_uri(&from.path, None).ok()?;
        let source = gst::ElementFactory::make("uridecodebin")
            .name("source")
            .property("uri", uri.as_str())
            .build()
            .ok()?;
        pipeline.add(&source).ok()?;

        let (weak, pads) = (pipeline.downgrade(), held.clone());
        source.connect_pad_added(move |_, pad| {
            let Some(pipeline) = weak.upgrade() else {
                return;
            };
            if link(&pipeline, pad, sound).is_some() {
                let blocking = gst::PadProbeType::BLOCK_DOWNSTREAM;
                if let Some(id) = pad.add_probe(blocking, |_, _| gst::PadProbeReturn::Ok)
                    && let Ok(mut pads) = pads.lock()
                {
                    pads.push((pad.clone(), id));
                }
            }
        });
        Some(writer)
    }

    fn run(&self, target: &Target, progress: &Arc<Progress>) -> Option<()> {
        let edit = target.edit;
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

/// Connects the first picture and, unless there is to be none, the first sound of the file.
/// `sound` is its kilobits and most channels.
fn link(pipeline: &gst::Pipeline, pad: &gst::Pad, sound: Option<(i32, i32)>) -> Option<()> {
    let caps = pad.current_caps().unwrap_or_else(|| pad.query_caps(None));
    let kind = caps.structure(0)?.name().to_string();
    let sink = if kind.starts_with("video/") {
        pipeline.by_name("picture")?.static_pad("sink")?
    } else if kind.starts_with("audio/") && pipeline.by_name("sound").is_none() {
        let encoder = first_available(&["fdkaacenc", "avenc_aac"]).ok()?;
        let (kilobits, most_channels) = sound?;
        let channels = if most_channels == 1 { "1" } else { "[1,2]" };
        // A muxer waits for every stream it was promised, so this is only for files with sound.
        let sound = gst::parse::bin_from_description_with_name(
            &format!(
                "queue ! audioconvert ! audioresample \
                 ! audio/x-raw,channels={channels},rate=[8000,48000] \
                 ! {encoder} bitrate={} ! aacparse ! queue",
                kilobits * 1000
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

fn chain(source: &Source, target: &Target, encoder: &str) -> String {
    let edit = target.edit;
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
    let (width, height) = source.turned(edit);
    let Cut {
        left,
        top,
        right,
        bottom,
        new,
    } = source.cut(target);
    let settings = settings(encoder, source.kilobits(target).0);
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

fn cut((width, height): (i32, i32), area: Area, max_side: i32) -> Cut {
    let part = |start: f64, length: f64, whole: i32| {
        let side = f64::from(whole);
        let before = ((start * side).round() as i32).clamp(0, whole - 2);
        let kept = ((length * side).round() as i32).clamp(2, whole - before);
        (before, whole - before - kept, kept)
    };
    let (left, right, kept_width) = part(area.x, area.width, width);
    let (top, bottom, kept_height) = part(area.y, area.height, height);
    let scale = (f64::from(max_side) / f64::from(kept_width.max(kept_height))).min(1.0);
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

    const SOUND: &str = "audiotestsrc num-buffers=258 ! audio/x-raw,rate=44100 ! avenc_aac \
                         ! aacparse ! mux.";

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

    fn source(path: PathBuf) -> Source {
        Source {
            size: (320, 180),
            length: Duration::from_secs(6),
            bytes: std::fs::metadata(&path).unwrap().len() as i64,
            has_sound: true,
            path,
        }
    }

    fn kept(edit: Edit) -> Target {
        Target {
            edit,
            quality: None,
            has_sound: true,
        }
    }

    /// The new file, and its size.
    fn written(source: &Source, target: &Target) -> (VideoClip, i64) {
        let progress = Arc::<Progress>::default();
        let path = write(source, target, &progress).unwrap();
        let clip = VideoClip::read(&path).unwrap();
        let bytes = std::fs::metadata(&path).unwrap().len() as i64;
        std::fs::remove_file(path).unwrap();
        assert!((progress.done() - 1.0).abs() < f64::EPSILON);
        (clip, bytes)
    }

    #[test]
    fn keeps_only_the_wanted_time_and_the_sound() {
        let source = source(sample("ggram-cut-time.mp4", SOUND));
        let edit = Edit {
            start: Duration::from_secs(2),
            ..Edit::whole(Duration::from_millis(4500))
        };
        let (clip, _) = written(&source, &kept(edit));
        std::fs::remove_file(source.path).unwrap();
        let off = clip.length.abs_diff(Duration::from_millis(2500));
        assert!(off < Duration::from_millis(120), "{:?}", clip.length);
        assert_eq!((clip.first.width, clip.first.height), (320, 180));
        assert!(clip.has_sound);
    }

    #[test]
    fn a_turned_piece_is_the_shown_one() {
        // Turned clockwise, the red half is at the top.
        let source = source(sample("ggram-cut-turned.mp4", ""));
        let mut edit = Edit::whole(Duration::from_secs(1));
        (edit.turns, edit.area.height) = (1, 0.4);
        let (clip, _) = written(&source, &kept(edit));
        std::fs::remove_file(source.path).unwrap();
        assert_eq!((clip.first.width, clip.first.height), (180, 128));
        let middle = clip.first.stride * 64 + 90 * 3;
        let pixel = &clip.first.bytes[middle..middle + 3];
        assert!(pixel[0] > 200 && pixel[2] < 60, "{pixel:?}");
    }

    #[test]
    fn a_compressed_video_is_as_small_as_expected() {
        let source = source(sample("ggram-compress.mp4", SOUND));
        let target = Target {
            quality: Some(Quality {
                longest_side: 160,
                ..QUALITIES[0]
            }),
            ..kept(Edit::whole(source.length))
        };
        let (clip, bytes) = written(&source, &target);
        std::fs::remove_file(&source.path).unwrap();
        assert!(bytes <= source.expected_bytes(&target), "{bytes}");
        assert_eq!((clip.first.width, clip.first.height), (160, 90));
        assert!(clip.has_sound);
    }

    #[test]
    fn a_silent_copy_keeps_the_picture() {
        let source = source(sample("ggram-silent.mp4", SOUND));
        assert!(VideoClip::read(&source.path).unwrap().has_sound);
        let silent = |edit| Target {
            has_sound: false,
            ..kept(edit)
        };
        let (copy, _) = written(&source, &silent(Edit::whole(source.length)));
        assert!(!copy.has_sound);
        assert_eq!((copy.first.width, copy.first.height), (320, 180));
        let off = copy.length.abs_diff(source.length);
        assert!(off < Duration::from_millis(60), "{:?}", copy.length);

        let part = silent(Edit::whole(Duration::from_secs(1)));
        assert!(!written(&source, &part).0.has_sound);
        std::fs::remove_file(source.path).unwrap();
    }

    #[test]
    fn only_smaller_files_are_offered() {
        let film = |size, megabytes: i64| Source {
            path: PathBuf::new(),
            size,
            length: Duration::from_secs(60),
            bytes: megabytes * 1024 * 1024,
            has_sound: true,
        };
        let lines = |source: &Source, edit| -> Vec<i32> {
            let qualities = source.qualities(edit, true);
            qualities.iter().map(|quality| quality.lines).collect()
        };
        let whole = Edit::whole(Duration::from_secs(60));
        let phone = film((1080, 1920), 120);
        assert_eq!(lines(&phone, whole), [240, 360, 480, 720, 1080]);
        // Two megabytes a minute is less than any of them.
        assert!(lines(&film((1920, 1080), 2), whole).is_empty());
        // A small picture doesn't get better from more bits.
        assert_eq!(lines(&film((640, 360), 120), whole), [240, 360]);
        let mut piece = whole;
        (piece.area.width, piece.area.height) = (0.5, 0.35);
        assert_eq!(lines(&phone, piece), [240, 360]);
    }

    #[test]
    fn large_videos_get_smaller_and_sides_even() {
        let cut = cut((3840, 2161), Edit::whole(Duration::ZERO).area, MAX_SIDE);
        assert_eq!(cut.new, (1920, 1080));
        assert_eq!((cut.right, cut.bottom), (0, 0));
    }
}
