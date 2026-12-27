//! What Telegram wants to know about a video file before it is sent: its length, its size as it
//! is seen, and a small picture.

use std::path::{Path, PathBuf};

use gstreamer as gst;
use gstreamer::prelude::*;
use relm4::gtk::gdk_pixbuf::{Colorspace, InterpType, Pixbuf};
use relm4::gtk::glib;

use crate::libs::camera::{Frame, read_frame};
use crate::libs::{paths, sound};

/// The cache directory of the pictures.
pub const DIRECTORY: &str = "video-pictures";
/// The largest side that Telegram takes.
const PICTURE_SIDE: f64 = 320.0;
const TIMEOUT: gst::ClockTime = gst::ClockTime::from_seconds(5);

pub struct VideoClip {
    /// Whole, and at least one.
    pub seconds: i32,
    pub first: Frame,
}

pub struct Picture {
    pub path: PathBuf,
    pub width: i32,
    pub height: i32,
}

impl VideoClip {
    /// Blocks until the first picture is there. `None` for a file that GStreamer can't play.
    pub fn read(path: &Path) -> Option<Self> {
        sound::init()?;
        let uri = glib::filename_to_uri(path, None).ok()?;
        let caps = gst::Caps::builder("video/x-raw")
            .field("format", "RGB")
            .field("pixel-aspect-ratio", gst::Fraction::new(1, 1))
            .build();
        let sink = gst::ElementFactory::make("appsink")
            .property("caps", caps)
            .build()
            .ok()?;
        // Phones store upright videos lying on their side.
        let turn = gst::ElementFactory::make("videoflip")
            .property_from_str("video-direction", "auto")
            .build()
            .ok()?;
        let playbin = gst::ElementFactory::make("playbin")
            .property("uri", uri.as_str())
            .property("video-sink", &sink)
            .property("video-filter", &turn)
            .property_from_str("flags", "video")
            .build()
            .ok()?;
        let clip = Self::of(&playbin, &sink);
        let _ = playbin.set_state(gst::State::Null);
        clip
    }

    fn of(playbin: &gst::Element, sink: &gst::Element) -> Option<Self> {
        playbin.set_state(gst::State::Paused).ok()?;
        playbin.state(TIMEOUT).0.ok()?;
        let timeout = TIMEOUT.nseconds();
        let sample = sink.emit_by_name::<Option<gst::Sample>>("try-pull-preroll", &[&timeout])?;
        let length = playbin.query_duration::<gst::ClockTime>()?;
        let seconds = length.nseconds().div_ceil(1_000_000_000).max(1);
        Some(Self {
            seconds: i32::try_from(seconds).ok()?,
            first: read_frame(&sample)?,
        })
    }

    /// Writes the small picture.
    pub fn picture(&self) -> Option<Picture> {
        let frame = &self.first;
        let pixbuf = Pixbuf::from_bytes(
            &frame.bytes,
            Colorspace::Rgb,
            false,
            8,
            frame.width,
            frame.height,
            i32::try_from(frame.stride).ok()?,
        );
        let (width, height) = picture_size(frame.width, frame.height);
        let small = pixbuf.scale_simple(width, height, InterpType::Bilinear)?;
        let path = paths::new_cache_file(DIRECTORY, "jpg").ok()?;
        small.savev(&path, "jpeg", &[("quality", "85")]).ok()?;
        Some(Picture {
            path,
            width,
            height,
        })
    }
}

fn picture_size(width: i32, height: i32) -> (i32, i32) {
    let (width, height) = (f64::from(width), f64::from(height));
    let scale = (PICTURE_SIDE / width.max(height)).min(1.0);
    let side = |side: f64| ((side * scale).round() as i32).max(1);
    (side(width), side(height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_keeps_the_shape() {
        assert_eq!(picture_size(1920, 1080), (320, 180));
        assert_eq!(picture_size(1080, 1920), (180, 320));
        assert_eq!(picture_size(100, 50), (100, 50));
        assert_eq!(picture_size(4000, 2), (320, 1));
    }
}
