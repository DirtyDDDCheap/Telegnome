//! The drawings that Telegram lays over the colors of a background.

use std::io::{self, Read};

use relm4::gtk::gdk_pixbuf::Pixbuf;
use relm4::gtk::prelude::*;
use relm4::gtk::{self, gdk, gio, glib, graphene, gsk};
use tdlib_rs::types::BackgroundTypePattern;

use crate::libs::gzip;

/// Pixels of the drawing from top to bottom: sharp in a high window at 2x.
const HEIGHT: i32 = 1800;
const SMALL_HEIGHT: i32 = 360;
/// Telegram's drawings are portraits, 1440 by 2960.
const MAX_WIDTH: i32 = 1400;
const BLACK: u8 = 0;
/// A drawing at full strength would be louder than the messages.
const STRENGTH: f32 = 0.45;

/// How the drawing changes the colors below it. All of it is black: a lighter drawing on dark
/// colors is what is left out of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ink {
    Drawing(f32),
    /// Everything but the drawing, which lets the colors through that much.
    Around(f32),
}

impl Ink {
    pub fn of(pattern: &BackgroundTypePattern) -> Self {
        let intensity = pattern.intensity.clamp(0, 100) as f32 / 100.0;
        if pattern.is_inverted {
            Ink::Around(intensity)
        } else {
            Ink::Drawing(intensity * STRENGTH)
        }
    }

    fn opacity(self, coverage: u8) -> u8 {
        let coverage = f32::from(coverage) / 255.0;
        let opacity = match self {
            Ink::Drawing(strength) => coverage * strength,
            Ink::Around(strength) => 1.0 - coverage * strength,
        };
        (opacity * 255.0).round() as u8
    }
}

/// Draws the file, an SVG or a PNG with only its transparency in use, on a worker thread.
pub async fn load(path: String, ink: Ink, is_small: bool) -> Option<gdk::Texture> {
    gio::spawn_blocking(move || {
        let height = if is_small { SMALL_HEIGHT } else { HEIGHT };
        let data = read(&path).ok()?;
        let stream = gio::MemoryInputStream::from_bytes(&glib::Bytes::from_owned(data));
        let picture =
            Pixbuf::from_stream_at_scale(&stream, MAX_WIDTH, height, true, gio::Cancellable::NONE)
                .ok()?;
        let picture = picture.add_alpha(false, 0, 0, 0).ok()?;
        let (width, height) = (picture.width() as usize, picture.height() as usize);
        let (stride, bytes) = (picture.rowstride() as usize, picture.read_pixel_bytes());
        let pixels: Vec<u8> = (0..height)
            .flat_map(|y| bytes[y * stride..].iter().skip(3).step_by(4).take(width))
            .flat_map(|&coverage| [BLACK, ink.opacity(coverage)])
            .collect();
        let texture = gdk::MemoryTexture::new(
            picture.width(),
            picture.height(),
            gdk::MemoryFormat::G8a8Premultiplied,
            &glib::Bytes::from_owned(pixels),
            width * 2,
        );
        Some(texture.upcast())
    })
    .await
    .ok()
    .flatten()
}

fn read(path: &str) -> io::Result<Vec<u8>> {
    let mut start = [0; 2];
    std::fs::File::open(path)?.read_exact(&mut start)?;
    if gzip::is_packed(&start) {
        gzip::unpack(path)
    } else {
        std::fs::read(path)
    }
}

/// The drawing as high as the pane, and beside itself until the pane is full.
pub fn tiled(drawing: &gdk::Texture, size: (i32, i32)) -> Option<gdk::Paintable> {
    let (width, height) = (size.0 as f32, size.1 as f32);
    let tile = even(height * drawing.width() as f32 / drawing.height().max(1) as f32);
    if tile < 2.0 {
        return None;
    }
    let pane = graphene::Rect::new(0.0, 0.0, width, height);
    // The one in the middle is whole.
    let place = graphene::Rect::new(even((width - tile) / 2.0), 0.0, tile, height);
    // Its soft edges stay outside, or they would show as lines between the copies.
    let drawn = place.inset_r(-1.0, -1.0);
    let snapshot = gtk::Snapshot::new();
    snapshot.push_repeat(&pane, Some(&place));
    snapshot.append_scaled_texture(drawing, gsk::ScalingFilter::Trilinear, &drawn);
    snapshot.pop();
    snapshot.to_paintable(Some(&graphene::Size::new(width, height)))
}

/// Falls on whole pixels at 1.5x too.
fn even(length: f32) -> f32 {
    (length / 2.0).round() * 2.0
}

#[cfg(test)]
mod tests {
    use super::Ink;

    #[test]
    fn a_dark_pattern_lets_the_colors_through_its_drawing() {
        let ink = Ink::Around(0.5);
        assert_eq!((ink.opacity(0), ink.opacity(255)), (255, 128));
        let ink = Ink::Drawing(0.5);
        assert_eq!((ink.opacity(0), ink.opacity(255)), (0, 128));
    }
}
