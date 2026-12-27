//! Puts pieces of recorded voice messages together into a new one (GStreamer).

use std::path::Path;
use std::time::Duration;

use gstreamer as gst;
use gstreamer::prelude::*;

use super::recorder::{Clip, DIRECTORY};
use crate::libs::{paths, sound};

const RATE: u64 = 48_000;
/// Two bytes for each sample of the one channel.
const FORMAT: &str = "audio/x-raw,format=S16LE,layout=interleaved,rate=48000,channels=1";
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

/// Writes the pieces one after the other. Blocks until the file is complete.
pub fn join(pieces: &[Piece]) -> Option<Clip> {
    sound::init()?;
    let path = paths::new_cache_file(DIRECTORY, "ogg").ok()?;
    let Some(samples) = write(pieces, &path) else {
        let _ = std::fs::remove_file(&path);
        return None;
    };
    Some(Clip {
        path,
        length: length_of(samples),
        levels: pieces.iter().flat_map(Piece::levels).copied().collect(),
    })
}

fn length_of(samples: u64) -> Duration {
    Duration::from_micros(samples * 1_000_000 / RATE)
}

fn samples_in(length: Duration) -> u64 {
    length.as_micros() as u64 * RATE / 1_000_000
}

/// How many samples were written.
fn write(pieces: &[Piece], path: &Path) -> Option<u64> {
    let writer = Pipeline::launch(&format!(
        "appsrc name=source format=time block=true caps={FORMAT} \
         ! audioconvert ! opusenc ! oggmux ! filesink name=file"
    ))?;
    writer.point("file", path)?;
    let source = writer.0.by_name("source")?;
    writer.0.set_state(gst::State::Playing).ok()?;
    let mut written = 0;
    for piece in pieces {
        written = copy(piece, &source, written)?;
    }
    let _ = source.emit_by_name::<gst::FlowReturn>("end-of-stream", &[]);
    let end = [gst::MessageType::Eos, gst::MessageType::Error];
    let message = writer.0.bus()?.timed_pop_filtered(TIMEOUT, &end)?;
    (message.type_() == gst::MessageType::Eos && written > 0).then_some(written)
}

/// Decodes a piece into the writer, and returns how much has been written with it.
fn copy(piece: &Piece, to: &gst::Element, mut written: u64) -> Option<u64> {
    let reader = Pipeline::launch(&format!(
        "filesrc name=file ! oggdemux ! opusdec ! audioconvert ! audioresample \
         ! {FORMAT} ! appsink name=sink sync=false max-buffers=8"
    ))?;
    reader.point("file", &piece.clip.path)?;
    let sink = reader.0.by_name("sink")?;
    reader.0.set_state(gst::State::Playing).ok()?;
    let (first, last) = (samples_in(piece.start), samples_in(piece.end));
    let mut at = 0;
    while at < last {
        let Some(sample) = sink.emit_by_name::<Option<gst::Sample>>("try-pull-sample", &[&TIMEOUT])
        else {
            // The end may come a little before the meter said.
            return sink.property::<bool>("eos").then_some(written);
        };
        let buffer = sample.buffer()?.map_readable().ok()?;
        let count = buffer.len() as u64 / 2;
        let from = first.saturating_sub(at).min(count);
        let until = (last - at).min(count);
        at += count;
        if from >= until {
            continue;
        }
        let mut part =
            gst::Buffer::from_slice(buffer[from as usize * 2..until as usize * 2].to_vec());
        let timing = part.get_mut()?;
        timing.set_pts(gst::ClockTime::try_from(length_of(written)).ok()?);
        timing.set_duration(gst::ClockTime::try_from(length_of(until - from)).ok()?);
        if to.emit_by_name::<gst::FlowReturn>("push-buffer", &[&part]) != gst::FlowReturn::Ok {
            return None;
        }
        written += until - from;
    }
    Some(written)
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
            "audiotestsrc num-buffers={} samplesperbuffer=960 ! {FORMAT} \
             ! audioconvert ! opusenc ! oggmux ! filesink name=file",
            seconds * 50
        ))
        .unwrap();
        pipeline.point("file", &path).unwrap();
        pipeline.0.set_state(gst::State::Playing).unwrap();
        let end = [gst::MessageType::Eos, gst::MessageType::Error];
        pipeline.0.bus().unwrap().timed_pop_filtered(TIMEOUT, &end);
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
        let joined = join(&pieces).unwrap();
        assert!(joined.length.abs_diff(Duration::from_secs(2)) < Duration::from_millis(50));
        assert_eq!(joined.levels[..2], [5, 6]);
        assert_eq!(joined.levels.len(), 20);
        for clip in [first, second, joined] {
            assert!(std::fs::metadata(&clip.path).unwrap().len() > 1000);
            std::fs::remove_file(clip.path).unwrap();
        }
    }
}
