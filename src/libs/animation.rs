//! Decodes looping animations frame by frame, off the main thread.

use std::time::Duration;

use gstreamer as gst;
use gstreamer::prelude::*;
use relm4::gtk::{gdk, gio, glib};
use relm4::tokio::sync::oneshot;

use super::lottie::{self, Lottie};

/// A decoder that gives no frame for this long is broken.
const TIMEOUT: gst::ClockTime = gst::ClockTime::from_seconds(5);
const DEFAULT_DURATION: gst::ClockTime = gst::ClockTime::from_mseconds(33);

/// VP9 with an alpha channel, then without. Decoded in software: these are tiny, and a video
/// chip, maybe one of a sleeping second GPU, would take more power than it saves.
const WEBM: &[&str] = &[
    "matroskademux ! vp9parse ! vp9alphadecodebin",
    "matroskademux ! vp9dec",
];
/// Phones turn their videos; `videoflip` takes no alpha channel, so only these go through it.
const MP4: &[&str] = &[
    "qtdemux ! h264parse ! avdec_h264 ! videoflip video-direction=auto",
    "qtdemux ! h264parse ! openh264dec ! videoflip video-direction=auto",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    /// A TGS file.
    Lottie,
    /// A WebM file, maybe with an alpha channel.
    Webm,
    /// A silent H.264 video, as GIFs are sent.
    Mp4,
}

#[derive(Clone)]
pub struct Frame {
    pub texture: gdk::Texture,
    pub duration: Duration,
    /// The animation starts over after it.
    pub is_last: bool,
}

pub enum Decoder {
    Lottie(Lottie),
    Video(Video),
}

impl Decoder {
    pub async fn open(
        path: String,
        format: Format,
        size: (i32, i32),
        min_interval: Duration,
    ) -> Option<Self> {
        run(format == Format::Lottie, move || match format {
            Format::Lottie => Lottie::open(&path, size, min_interval).map(Self::Lottie),
            Format::Webm => Video::open_any(&path, WEBM, size).map(Self::Video),
            Format::Mp4 => Video::open_any(&path, MP4, size).map(Self::Video),
        })
        .await
        .flatten()
    }

    fn is_lottie(&self) -> bool {
        matches!(self, Self::Lottie(_))
    }

    /// The next frame, and the decoder for the one after it; nothing when it is broken.
    pub async fn next(mut self) -> Option<(Self, Frame)> {
        run(self.is_lottie(), move || {
            let frame = match &mut self {
                Self::Lottie(lottie) => lottie.next(),
                Self::Video(video) => video.next(),
            }?;
            Some((self, frame))
        })
        .await
        .flatten()
    }

    /// Frees it off the main thread.
    pub fn close(self) {
        if self.is_lottie() {
            lottie::run(move || drop(self));
        } else {
            drop(gio::spawn_blocking(move || drop(self)));
        }
    }
}

async fn run<T: Send + 'static>(
    is_lottie: bool,
    job: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    if !is_lottie {
        return gio::spawn_blocking(job).await.ok();
    }
    let (sender, receiver) = oneshot::channel();
    lottie::run(move || {
        let _ = sender.send(job());
    });
    receiver.await.ok()
}

pub struct Video {
    pipeline: gst::Pipeline,
    sink: gst::Element,
    size: (i32, i32),
    /// Read ahead, to know which frame is the last.
    next: gst::Sample,
}

impl Video {
    fn open_any(path: &str, decoders: &[&str], size: (i32, i32)) -> Option<Self> {
        decoders
            .iter()
            .find_map(|decoder| Self::open(path, decoder, size))
    }

    fn open(path: &str, decoder: &str, size: (i32, i32)) -> Option<Self> {
        gst::init().ok()?;
        let description = format!(
            "filesrc name=source ! {decoder} \
             ! aspectratiocrop aspect-ratio={}/{} ! videoconvertscale \
             ! video/x-raw,format=BGRA,width={},height={},pixel-aspect-ratio=1/1 \
             ! appsink name=sink sync=false max-buffers=2",
            size.0, size.1, size.0, size.1
        );
        let pipeline = gst::parse::launch(&description)
            .ok()?
            .downcast::<gst::Pipeline>()
            .ok()?;
        pipeline.by_name("source")?.set_property("location", path);
        let sink = pipeline.by_name("sink")?;
        let first = match pipeline.set_state(gst::State::Playing) {
            Ok(_) => pull(&pipeline, &sink),
            Err(_) => None,
        };
        let Some(next) = first else {
            let _ = pipeline.set_state(gst::State::Null);
            return None;
        };
        Some(Self {
            pipeline,
            sink,
            size,
            next,
        })
    }

    fn next(&mut self) -> Option<Frame> {
        let following = pull(&self.pipeline, &self.sink);
        let is_last = following.is_none();
        let following = match following {
            Some(sample) => sample,
            None => {
                self.pipeline
                    .seek_simple(gst::SeekFlags::FLUSH, gst::ClockTime::ZERO)
                    .ok()?;
                pull(&self.pipeline, &self.sink)?
            }
        };
        let sample = std::mem::replace(&mut self.next, following);

        let buffer = sample.buffer()?;
        let map = buffer.map_readable().ok()?;
        let stride = usize::try_from(self.size.0).ok()? * 4;
        if map.len() < stride * usize::try_from(self.size.1).ok()? {
            return None;
        }
        let texture = gdk::MemoryTexture::new(
            self.size.0,
            self.size.1,
            gdk::MemoryFormat::B8g8r8a8,
            &glib::Bytes::from(map.as_slice()),
            stride,
        );
        Some(Frame {
            texture: texture.upcast(),
            duration: buffer.duration().unwrap_or(DEFAULT_DURATION).into(),
            is_last,
        })
    }
}

impl Drop for Video {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

/// Nothing at the end of the file, or when decoding fails.
fn pull(pipeline: &gst::Pipeline, sink: &gst::Element) -> Option<gst::Sample> {
    let deadline = std::time::Instant::now() + TIMEOUT.into();
    // In short waits: an error elsewhere in the pipeline does not wake the sink.
    while std::time::Instant::now() < deadline {
        let wait = gst::ClockTime::from_mseconds(100);
        let sample =
            sink.emit_by_name::<Option<gst::Sample>>("try-pull-sample", &[&wait.nseconds()]);
        if sample.is_some() {
            return sample;
        }
        let has_failed = pipeline
            .bus()?
            .pop_filtered(&[gst::MessageType::Error])
            .is_some();
        if has_failed || sink.property::<bool>("eos") {
            return None;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use relm4::gtk::prelude::*;

    use super::*;

    #[test]
    fn a_video_sticker_stays_transparent() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/libs/testdata/transparent.webm"
        );
        let mut video = Video::open_any(path, WEBM, (100, 100)).unwrap();
        let texture = video.next().unwrap().texture;
        let mut pixels = vec![0; 100 * 100 * 4];
        texture.download(&mut pixels, 400);
        let alpha = |x: usize, y: usize| pixels[(y * 100 + x) * 4 + 3];
        assert_eq!(alpha(2, 2), 0);
        assert_eq!(alpha(40, 40), 255);
    }
}
