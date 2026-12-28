//! Saves stickers and custom emoji in formats that other programs can open.

use std::path::{Path, PathBuf};
use std::time::Duration;

use gstreamer as gst;
use gstreamer::prelude::{ElementExt, GstBinExt};
use relm4::gtk::gdk_pixbuf::Pixbuf;
use relm4::gtk::prelude::*;
use relm4::gtk::{gdk, gio, glib};
use relm4::tokio::sync::oneshot;

use super::animation::{Decoder, Format, Frame};
use super::lottie::{self, Lottie};
use super::textures;

/// The frames of a saved animation: fast enough to look smooth.
const FRAME_INTERVAL: Duration = Duration::from_millis(33);
/// Between the frames that are looked at for a still picture.
const LOOK_INTERVAL: Duration = Duration::from_millis(250);
/// An animation may start with next to nothing: a frame is only left for one that shows this
/// many times as much.
const MUCH_MORE: f64 = 1.5;
const ENCODING_ENDS: gst::ClockTime = gst::ClockTime::from_seconds(60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// The file as Telegram has it.
    Original,
    Png,
    /// A WebP picture that moves.
    Moving,
    Svg,
}

/// A file of Telegram's and how it is drawn.
#[derive(Clone, Debug)]
pub struct Source {
    pub path: String,
    /// `None` for a still WebP picture.
    pub format: Option<Format>,
    /// A still picture keeps its own.
    pub size: (i32, i32),
}

/// Writes `source` to `to`. Returns whether that worked.
pub async fn save(source: Source, target: Target, to: PathBuf) -> bool {
    match (target, source.format) {
        (Target::Original, _) => copy(PathBuf::from(source.path), to).await,
        (Target::Png, _) => match still(&source).await {
            Some(texture) => write(to, move || texture.save_to_png_bytes().to_vec()).await,
            None => false,
        },
        (Target::Svg, Some(Format::Lottie)) => match vector(source).await {
            Some(svg) => write(to, move || svg.into_bytes()).await,
            None => false,
        },
        (Target::Moving, Some(format)) => moving(&source, format, &to).await.is_some(),
        (Target::Svg | Target::Moving, _) => false,
    }
}

async fn copy(from: PathBuf, to: PathBuf) -> bool {
    let copied = gio::spawn_blocking(move || std::fs::copy(from, to)).await;
    matches!(copied, Ok(Ok(_)))
}

async fn write(to: PathBuf, bytes: impl FnOnce() -> Vec<u8> + Send + 'static) -> bool {
    let written = gio::spawn_blocking(move || std::fs::write(to, bytes())).await;
    matches!(written, Ok(Ok(())))
}

async fn still(source: &Source) -> Option<gdk::Texture> {
    let (path, size) = (source.path.clone(), source.size);
    match source.format {
        None => {
            let from = path.clone();
            let own = gio::spawn_blocking(move || Pixbuf::file_info(from));
            let own = own.await.ok()?.map(|(_, width, height)| (width, height));
            textures::decode_file(path, own?).await
        }
        Some(format) => {
            let decoder = Decoder::open(path, format, size, LOOK_INTERVAL).await?;
            Some(fullest(decoder).await?.1)
        }
    }
}

/// The frame that stands for the whole animation, and its number.
async fn fullest(mut decoder: Decoder) -> Option<(usize, gdk::Texture)> {
    let mut best: Option<(usize, f64, gdk::Texture)> = None;
    for index in 0.. {
        let (next, frame) = decoder.next().await?;
        let shown = coverage(&frame.texture);
        if best
            .as_ref()
            .is_none_or(|(_, most, _)| shown > most * MUCH_MORE)
        {
            best = Some((index, shown, frame.texture));
        }
        if frame.is_last {
            next.close();
            break;
        }
        decoder = next;
    }
    best.map(|(index, _, texture)| (index, texture))
}

/// How much of a picture isn't transparent.
fn coverage(texture: &gdk::Texture) -> f64 {
    let pixels = pixels_of(texture);
    pixels
        .iter()
        .skip(3)
        .step_by(4)
        .map(|a| f64::from(*a))
        .sum()
}

/// Red, green, blue and alpha, not premultiplied.
fn pixels_of(texture: &gdk::Texture) -> glib::Bytes {
    let mut downloader = gdk::TextureDownloader::new(texture);
    downloader.set_format(gdk::MemoryFormat::R8g8b8a8);
    downloader.download_bytes().0
}

async fn vector(source: Source) -> Option<String> {
    let Source { path, size, .. } = source;
    let decoder = Decoder::open(path.clone(), Format::Lottie, size, LOOK_INTERVAL).await?;
    let (index, _) = fullest(decoder).await?;
    let (sender, receiver) = oneshot::channel();
    lottie::run(move || {
        let svg = Lottie::open_for_svg(&path, size, LOOK_INTERVAL).and_then(|mut lottie| {
            lottie.seek(index);
            lottie.next()?;
            Some(lottie.svg())
        });
        let _ = sender.send(svg);
    });
    receiver.await.ok().flatten()
}

async fn moving(source: &Source, format: Format, to: &Path) -> Option<()> {
    let mut decoder =
        Decoder::open(source.path.clone(), format, source.size, FRAME_INTERVAL).await?;
    let mut encoder = Encoder::start(source.size, to)?;
    loop {
        let (next, frame) = decoder.next().await?;
        let is_last = frame.is_last;
        // Waits while the encoder is behind.
        encoder = gio::spawn_blocking(move || encoder.add(&frame).then_some(encoder))
            .await
            .ok()??;
        if is_last {
            next.close();
            break;
        }
        decoder = next;
    }
    let is_done = gio::spawn_blocking(move || encoder.finish()).await;
    matches!(is_done, Ok(true)).then_some(())
}

struct Encoder {
    pipeline: gst::Pipeline,
    source: gst::Element,
    time: gst::ClockTime,
}

impl Encoder {
    fn start((width, height): (i32, i32), to: &Path) -> Option<Self> {
        gst::init().ok()?;
        let description = format!(
            "appsrc name=source format=time block=true max-bytes=16777216 \
             caps=video/x-raw,format=RGBA,width={width},height={height},framerate=30/1 \
             ! webpenc animated=true quality=85 ! filesink name=sink"
        );
        let pipeline = gst::parse::launch(&description).ok()?;
        let pipeline = pipeline.downcast::<gst::Pipeline>().ok()?;
        pipeline.by_name("sink")?.set_property("location", to);
        let source = pipeline.by_name("source")?;
        let this = Self {
            pipeline,
            source,
            time: gst::ClockTime::ZERO,
        };
        this.pipeline.set_state(gst::State::Playing).ok()?;
        Some(this)
    }

    fn add(&mut self, frame: &Frame) -> bool {
        let mut buffer = gst::Buffer::from_slice(pixels_of(&frame.texture));
        let duration = gst::ClockTime::try_from(frame.duration).unwrap_or_default();
        if let Some(buffer) = buffer.get_mut() {
            buffer.set_pts(self.time);
            buffer.set_duration(duration);
        }
        self.time += duration;
        let pushed = self
            .source
            .emit_by_name::<gst::FlowReturn>("push-buffer", &[&buffer]);
        pushed == gst::FlowReturn::Ok
    }

    /// Whether all of it is written.
    fn finish(self) -> bool {
        let ended = self
            .source
            .emit_by_name::<gst::FlowReturn>("end-of-stream", &[]);
        if ended != gst::FlowReturn::Ok {
            return false;
        }
        let ends = [gst::MessageType::Eos, gst::MessageType::Error];
        let end = self
            .pipeline
            .bus()
            .and_then(|bus| bus.timed_pop_filtered(ENCODING_ENDS, &ends));
        end.is_some_and(|end| end.type_() == gst::MessageType::Eos)
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Converts every file of `STICKERS` to `CONVERTED`, to compare them by eye or by pixel.
    /// `STILL` leaves out the moving pictures, which take the longest.
    #[test]
    #[ignore = "needs a folder of stickers"]
    fn convert_a_folder() {
        let (from, to) = (std::env::var("STICKERS"), std::env::var("CONVERTED"));
        let (from, to) = (from.unwrap(), PathBuf::from(to.unwrap()));
        let context = glib::MainContext::default();
        for entry in std::fs::read_dir(from).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            let format = match path.extension().and_then(|it| it.to_str()) {
                Some("tgs") => Some(Format::Lottie),
                Some("webm") => Some(Format::Webm),
                _ => None,
            };
            let source = Source {
                path: path.to_string_lossy().into_owned(),
                format,
                size: (512, 512),
            };
            for (target, end) in [
                (Target::Png, "png"),
                (Target::Svg, "svg"),
                (Target::Moving, "moving.webp"),
            ] {
                if target == Target::Moving && std::env::var_os("STILL").is_some() {
                    continue;
                }
                let to = to.join(format!("{name}.{end}"));
                let started = std::time::Instant::now();
                let is_saved = context.block_on(save(source.clone(), target, to));
                println!("{name} {target:?} {is_saved} {:?}", started.elapsed());
            }
        }
    }
}
