//! Puts pieces of recorded voice or video messages together into a new one (GStreamer).

use std::path::Path;
use std::thread;
use std::time::Duration;

use gstreamer as gst;
use gstreamer::prelude::*;

use super::recorder::{Clip, DIRECTORY};
use crate::libs::{paths, sound, video_note};

const RATE: u64 = 48_000;
/// Pictures a second, as the camera records them.
const FRAMES: u64 = 30;
const TIMEOUT: gst::ClockTime = gst::ClockTime::from_seconds(10);

/// What is kept of a recording.
#[derive(Clone, Debug)]
pub struct Piece {
    pub clip: Clip,
    pub start: Duration,
    pub end: Duration,
}

impl Piece {
    pub fn whole(clip: Clip) -> Self {
        Self {
            start: Duration::ZERO,
            end: clip.length,
            clip,
        }
    }

    pub fn is_whole(&self) -> bool {
        self.start.is_zero() && self.end >= self.clip.length
    }

    /// The meter readings of this part.
    fn levels(&self) -> &[u8] {
        let levels = &self.clip.levels;
        let whole = self.clip.length.as_secs_f64().max(f64::EPSILON);
        let place = |at: Duration| {
            let place = at.as_secs_f64() / whole * levels.len() as f64;
            (place.round() as usize).min(levels.len())
        };
        &levels[place(self.start)..place(self.end).max(place(self.start))]
    }
}

/// One kind of data in a recording, unpacked: samples of sound, or pictures.
struct Track {
    /// From the file to the unpacked data.
    reader: String,
    caps: String,
    unit_bytes: usize,
    per_second: u64,
    units_per_buffer: u64,
    /// The end may come before the length says: the last unit fills the rest, or sound and
    /// pictures of the next piece would be apart.
    is_filled: bool,
}

impl Track {
    fn voice() -> Self {
        Self {
            reader: "oggdemux ! opusdec ! audioconvert ! audioresample".to_owned(),
            is_filled: false,
            ..Self::sound()
        }
    }

    fn sound() -> Self {
        Self {
            reader: "decodebin ! audioconvert ! audioresample".to_owned(),
            caps: format!("audio/x-raw,format=S16LE,layout=interleaved,rate={RATE},channels=1"),
            unit_bytes: 2,
            per_second: RATE,
            units_per_buffer: RATE / 10,
            is_filled: true,
        }
    }

    fn pictures() -> Self {
        let side = video_note::SIDE;
        Self {
            reader: "decodebin ! videoconvert ! videoscale ! videorate".to_owned(),
            caps: format!(
                "video/x-raw,format=I420,width={side},height={side},framerate={FRAMES}/1,\
                 pixel-aspect-ratio=1/1"
            ),
            unit_bytes: (side * side * 3 / 2) as usize,
            per_second: FRAMES,
            units_per_buffer: 1,
            is_filled: true,
        }
    }

    fn units_in(&self, length: Duration) -> u64 {
        length.as_micros() as u64 * self.per_second / 1_000_000
    }

    fn length_of(&self, units: u64) -> Duration {
        Duration::from_nanos(units * 1_000_000_000 / self.per_second)
    }

    /// Takes the pieces apart and hands them to `source`, which it ends. Returns how much it was.
    fn copy_all(&self, pieces: &[Piece], source: &gst::Element) -> Option<u64> {
        let written = pieces
            .iter()
            .try_fold(0, |written, piece| self.copy(piece, source, written));
        // Also after a failure: the other track waits for this one.
        let _ = source.emit_by_name::<gst::FlowReturn>("end-of-stream", &[]);
        written
    }

    /// Returns how much has been written with this piece.
    fn copy(&self, piece: &Piece, to: &gst::Element, mut written: u64) -> Option<u64> {
        let Self { reader, caps, .. } = self;
        let reader = Pipeline::launch(&format!(
            "filesrc name=file ! {reader} ! {caps} ! appsink name=sink sync=false max-buffers=8"
        ))?;
        reader.point("file", &piece.clip.path)?;
        let sink = reader.0.by_name("sink")?;
        reader.0.set_state(gst::State::Playing).ok()?;
        let (first, last) = (self.units_in(piece.start), self.units_in(piece.end));
        let mut at = 0;
        let mut last_unit = Vec::new();
        while at < last {
            let sample = sink.emit_by_name::<Option<gst::Sample>>("try-pull-sample", &[&TIMEOUT]);
            let Some(sample) = sample else {
                if !sink.property::<bool>("eos") {
                    return None;
                }
                break;
            };
            let buffer = sample.buffer()?.map_readable().ok()?;
            let count = (buffer.len() / self.unit_bytes) as u64;
            let from = first.saturating_sub(at).min(count);
            let until = (last - at).min(count);
            at += count;
            if from < until {
                let part =
                    &buffer[from as usize * self.unit_bytes..until as usize * self.unit_bytes];
                last_unit = part[part.len() - self.unit_bytes..].to_vec();
                written = self.push(to, part.to_vec(), written)?;
            }
        }
        if !self.is_filled {
            return Some(written);
        }
        let mut missing = last.saturating_sub(at.max(first));
        while missing > 0 && !last_unit.is_empty() {
            let count = missing.min(self.units_per_buffer);
            written = self.push(to, last_unit.repeat(count as usize), written)?;
            missing -= count;
        }
        Some(written)
    }

    fn push(&self, to: &gst::Element, data: Vec<u8>, written: u64) -> Option<u64> {
        let count = (data.len() / self.unit_bytes) as u64;
        let mut part = gst::Buffer::from_slice(data);
        let timing = part.get_mut()?;
        timing.set_pts(gst::ClockTime::try_from(self.length_of(written)).ok()?);
        timing.set_duration(gst::ClockTime::try_from(self.length_of(count)).ok()?);
        let flow = to.emit_by_name::<gst::FlowReturn>("push-buffer", &[&part]);
        (flow == gst::FlowReturn::Ok).then_some(written + count)
    }
}

/// Writes the pieces one after the other. Blocks until the file is complete.
pub fn join(pieces: &[Piece], is_video: bool) -> Option<Clip> {
    sound::init()?;
    let (directory, extension) = if is_video {
        (video_note::DIRECTORY, "mp4")
    } else {
        (DIRECTORY, "ogg")
    };
    let path = paths::new_cache_file(directory, extension).ok()?;
    let length = if is_video {
        write_video(pieces, &path)
    } else {
        write_voice(pieces, &path)
    };
    let Some(length) = length.filter(|length| !length.is_zero()) else {
        let _ = std::fs::remove_file(&path);
        return None;
    };
    Some(Clip {
        path,
        length,
        levels: pieces.iter().flat_map(Piece::levels).copied().collect(),
    })
}

fn write_voice(pieces: &[Piece], path: &Path) -> Option<Duration> {
    let track = Track::voice();
    let writer = Pipeline::launch(&format!(
        "appsrc name=sound format=time block=true caps={} \
         ! audioconvert ! opusenc ! oggmux ! filesink name=file",
        track.caps
    ))?;
    writer.point("file", path)?;
    let source = writer.0.by_name("sound")?;
    writer.0.set_state(gst::State::Playing).ok()?;
    let written = track.copy_all(pieces, &source)?;
    writer.wait()?;
    Some(track.length_of(written))
}

fn write_video(pieces: &[Piece], path: &Path) -> Option<Duration> {
    let (pictures, sound) = (Track::pictures(), Track::sound());
    let (video, audio) = video_note::encoders().ok()?;
    let writer = Pipeline::launch(&format!(
        "appsrc name=pictures format=time block=true max-bytes=8000000 caps={} \
         ! videoconvert ! {video} ! h264parse ! queue ! mux. \
         appsrc name=sound format=time block=true caps={} \
         ! audioconvert ! {audio} ! aacparse ! queue ! mux. \
         mp4mux name=mux faststart=true ! filesink name=file",
        pictures.caps, sound.caps
    ))?;
    writer.point("file", path)?;
    let source = writer.0.by_name("pictures")?;
    let sound_source = writer.0.by_name("sound")?;
    writer.0.set_state(gst::State::Playing).ok()?;
    // Each waits until the file has taken what the other one gave.
    let (written, has_sound) = thread::scope(|scope| {
        let sound = scope.spawn(|| sound.copy_all(pieces, &sound_source));
        let written = pictures.copy_all(pieces, &source);
        (written, sound.join().ok().flatten().is_some())
    });
    let written = written.filter(|_| has_sound)?;
    writer.wait()?;
    Some(pictures.length_of(written))
}

/// Stops when it is dropped.
struct Pipeline(gst::Pipeline);

impl Pipeline {
    fn launch(description: &str) -> Option<Self> {
        let pipeline = gst::parse::launch(description).ok()?;
        pipeline.downcast::<gst::Pipeline>().ok().map(Self)
    }

    fn point(&self, element: &str, path: &Path) -> Option<()> {
        let element = self.0.by_name(element)?;
        element.set_property("location", path.to_string_lossy().as_ref());
        Some(())
    }

    /// Until everything is written.
    fn wait(&self) -> Option<()> {
        let end = [gst::MessageType::Eos, gst::MessageType::Error];
        let message = self.0.bus()?.timed_pop_filtered(TIMEOUT, &end)?;
        (message.type_() == gst::MessageType::Eos).then_some(())
    }
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        let _ = self.0.set_state(gst::State::Null);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(name: &str, seconds: u64) -> Clip {
        sound::init().unwrap();
        let path =
            std::env::temp_dir().join(format!("ggram-test-{name}-{}.ogg", std::process::id()));
        // 20 ms in each buffer.
        let pipeline = Pipeline::launch(&format!(
            "audiotestsrc num-buffers={} samplesperbuffer=960 ! {} \
             ! audioconvert ! opusenc ! oggmux ! filesink name=file",
            seconds * 50,
            Track::voice().caps
        ))
        .unwrap();
        pipeline.point("file", &path).unwrap();
        pipeline.0.set_state(gst::State::Playing).unwrap();
        pipeline.wait().unwrap();
        Clip {
            path,
            length: Duration::from_secs(seconds),
            levels: (0..seconds as u8 * 10).collect(),
        }
    }

    #[test]
    fn pieces_go_one_after_the_other() {
        let (first, second) = (tone("a", 2), tone("b", 1));
        let pieces = [
            Piece {
                start: Duration::from_millis(500),
                end: Duration::from_millis(1500),
                clip: first.clone(),
            },
            Piece::whole(second.clone()),
        ];
        let joined = join(&pieces, false).unwrap();
        assert!(joined.length.abs_diff(Duration::from_secs(2)) < Duration::from_millis(50));
        assert_eq!(joined.levels[..2], [5, 6]);
        assert_eq!(joined.levels.len(), 20);
        for clip in [first, second, joined] {
            assert!(std::fs::metadata(&clip.path).unwrap().len() > 1000);
            std::fs::remove_file(clip.path).unwrap();
        }
    }

    fn film(name: &str, seconds: u64, pattern: &str) -> Clip {
        sound::init().unwrap();
        let path =
            std::env::temp_dir().join(format!("ggram-test-{name}-{}.mp4", std::process::id()));
        let (video, audio) = video_note::encoders().unwrap();
        let pipeline = Pipeline::launch(&format!(
            "videotestsrc num-buffers={} pattern={pattern} ! {} ! {video} ! h264parse ! queue ! mux. \
             audiotestsrc num-buffers={} samplesperbuffer=4800 ! {} ! {audio} ! aacparse ! queue ! mux. \
             mp4mux name=mux ! filesink name=file",
            seconds * 30,
            Track::pictures().caps,
            seconds * 10,
            Track::sound().caps
        ))
        .unwrap();
        pipeline.point("file", &path).unwrap();
        pipeline.0.set_state(gst::State::Playing).unwrap();
        pipeline.wait().unwrap();
        Clip {
            path,
            length: Duration::from_secs(seconds),
            levels: vec![9; seconds as usize * 10],
        }
    }

    #[test]
    fn video_pieces_keep_their_length_and_sound() {
        let (first, second) = (film("c", 2, "red"), film("d", 1, "blue"));
        let pieces = [
            Piece {
                start: Duration::from_millis(500),
                end: Duration::from_millis(1500),
                clip: first.clone(),
            },
            Piece::whole(second.clone()),
        ];
        let joined = join(&pieces, true).unwrap();
        assert_eq!(joined.length, Duration::from_secs(2));
        assert_eq!(joined.levels.len(), 20);
        let read = crate::libs::video_clip::VideoClip::read(&joined.path).unwrap();
        assert!(read.has_sound);
        assert!(read.length.abs_diff(joined.length) < Duration::from_millis(100));
        for clip in [first, second, joined] {
            clip.delete();
        }
    }
}
