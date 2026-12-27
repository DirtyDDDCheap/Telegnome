//! Stickers and emoji as pictures. Of animated ones, one frame.

use std::sync::Arc;
use std::time::Duration;

use relm4::gtk::cairo::{Context, Format as Pixel, ImageSurface};
use relm4::gtk::{gio, pango};
use tdlib_rs::enums::StickerFormat;

use super::model::{self, Point};
use super::pixels::{PIXEL, Pixels};
use crate::features::media::downloads::download_now;
use crate::libs::animation::{Decoder, Format};

/// The long side of a sticker, in Telegram's files too.
const SIDE: f64 = 512.0;
/// Many stickers begin empty and fill up.
const FRAMES: usize = 40;
const ENOUGH: f64 = 0.12;

/// The long side is as long as `long`.
pub fn placed(picture: Pixels, file: Option<i32>, long: f64) -> model::Kind {
    let (width, height) = (picture.width as f64, picture.height as f64);
    let scale = long / width.max(height);
    model::Kind::Sticker(model::Sticker {
        picture: Arc::new(picture),
        file,
        width: width * scale,
        height: height * scale,
    })
}

pub async fn still(sticker: &tdlib_rs::types::Sticker) -> Option<Pixels> {
    let path = download_now(sticker.sticker.id).await?;
    let format = match sticker.format {
        StickerFormat::Webp => {
            let read = gio::spawn_blocking(move || Pixels::read(path.as_ref(), Some(SIDE)));
            return read.await.ok().flatten();
        }
        StickerFormat::Tgs => Format::Lottie,
        StickerFormat::Webm => Format::Webm,
    };
    let (width, height) = fitted((sticker.width.into(), sticker.height.into()));
    let mut decoder = Decoder::open(path, format, (width, height), Duration::ZERO).await?;
    let mut best: Option<(f64, Pixels)> = None;
    for _ in 0..FRAMES {
        let Some((next, frame)) = decoder.next().await else {
            break;
        };
        decoder = next;
        let picture = Pixels::of_texture(&frame.texture);
        let covered = covered(&picture);
        if best.as_ref().is_none_or(|(most, _)| covered > *most) {
            best = Some((covered, picture));
        }
        if covered > ENOUGH || frame.is_last {
            break;
        }
    }
    best.map(|(_, picture)| picture)
}

fn fitted(size: Point) -> (i32, i32) {
    let scale = SIDE / size.0.max(size.1).max(1.0);
    let side = |side: f64| ((side * scale).round() as i32).max(1);
    (side(size.0), side(size.1))
}

/// The part of the picture that isn't transparent.
fn covered(picture: &Pixels) -> f64 {
    let pixels = picture.data.as_chunks::<PIXEL>().0;
    let count = pixels.len().max(1);
    pixels.iter().filter(|pixel| pixel[3] > 32).count() as f64 / count as f64
}

pub fn emoji(text: &str) -> Option<Pixels> {
    use relm4::gtk::prelude::*;

    let context = pangocairo::FontMap::default().create_context();
    let layout = pango::Layout::new(&context);
    let mut font = pango::FontDescription::from_string("emoji");
    font.set_absolute_size(SIDE * 0.8 * f64::from(pango::SCALE));
    layout.set_font_description(Some(&font));
    layout.set_text(text);
    let (ink, _) = layout.pixel_extents();
    let surface = ImageSurface::create(Pixel::ARgb32, ink.width(), ink.height()).ok()?;
    let cr = Context::new(&surface).ok()?;
    cr.move_to(f64::from(-ink.x()), f64::from(-ink.y()));
    pangocairo::functions::show_layout(&cr, &layout);
    drop(cr);
    let picture = Pixels::of_surface(surface)?;
    (picture.width > 0 && picture.height > 0).then_some(picture)
}
