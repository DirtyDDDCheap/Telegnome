//! Photos as backgrounds.

use relm4::gtk::gdk_pixbuf::{InterpType, Pixbuf};
use relm4::gtk::prelude::*;
use relm4::gtk::{gdk, gio, glib};

use crate::libs::textures::texture_from_pixbuf;

/// No screen shows more, and a photo from a camera would take 100 MB.
const MAX_SIDE: i32 = 3840;
/// A blurred picture has no details to lose.
const BLURRED_SIDE: i32 = 450;
const BLUR_RADIUS: usize = 12;

pub async fn load(path: String, is_blurred: bool) -> Option<gdk::Texture> {
    gio::spawn_blocking(move || {
        let max = if is_blurred { BLURRED_SIDE } else { MAX_SIDE };
        let (_, width, height) = Pixbuf::file_info(&path)?;
        let picture = if width.max(height) > max {
            Pixbuf::from_file_at_scale(&path, max, max, true).ok()?
        } else {
            Pixbuf::from_file(&path).ok()?
        };
        let picture = picture.apply_embedded_orientation()?;
        if is_blurred {
            Some(blurred(&picture))
        } else {
            Some(texture_from_pixbuf(&picture))
        }
    })
    .await
    .ok()
    .flatten()
}

/// The tiny picture that comes with the message, until the real one is there.
pub async fn miniature(data: String) -> Option<gdk::Texture> {
    gio::spawn_blocking(move || {
        let bytes = glib::Bytes::from_owned(glib::base64_decode(&data));
        let stream = gio::MemoryInputStream::from_bytes(&bytes);
        let small = Pixbuf::from_stream(&stream, gio::Cancellable::NONE).ok()?;
        let (width, height) = (small.width() * 6, small.height() * 6);
        let large = small.scale_simple(width, height, InterpType::Bilinear)?;
        Some(blurred(&large))
    })
    .await
    .ok()
    .flatten()
}

fn blurred(picture: &Pixbuf) -> gdk::Texture {
    let (width, height) = (picture.width() as usize, picture.height() as usize);
    let channels = picture.n_channels() as usize;
    let (stride, source) = (picture.rowstride() as usize, picture.read_pixel_bytes());
    let mut pixels: Vec<[u8; 3]> = (0..height)
        .flat_map(|y| source[y * stride..].chunks(channels).take(width))
        .map(|pixel| [pixel[0], pixel[1], pixel[2]])
        .collect();
    // Two rounds of averages look like a soft blur.
    for _ in 0..2 {
        pixels = smooth_rows(&pixels, width);
        pixels = turned(&smooth_rows(&turned(&pixels, width), height), height);
    }
    let bytes: Vec<u8> = pixels.into_iter().flatten().collect();
    gdk::MemoryTexture::new(
        width as i32,
        height as i32,
        gdk::MemoryFormat::R8g8b8,
        &glib::Bytes::from_owned(bytes),
        width * 3,
    )
    .upcast()
}

/// Rows become columns.
fn turned(pixels: &[[u8; 3]], width: usize) -> Vec<[u8; 3]> {
    (0..width)
        .flat_map(|x| pixels[x..].iter().step_by(width))
        .copied()
        .collect()
}

/// Each pixel becomes the average of those up to the radius beside it.
fn smooth_rows(pixels: &[[u8; 3]], width: usize) -> Vec<[u8; 3]> {
    let mut smooth = Vec::with_capacity(pixels.len());
    for row in pixels.chunks(width) {
        let mut sums = vec![[0u32; 3]; row.len() + 1];
        for (x, pixel) in row.iter().enumerate() {
            sums[x + 1] = std::array::from_fn(|i| sums[x][i] + u32::from(pixel[i]));
        }
        smooth.extend((0..row.len()).map(|x| -> [u8; 3] {
            let (from, to) = (
                x.saturating_sub(BLUR_RADIUS),
                (x + BLUR_RADIUS + 1).min(row.len()),
            );
            std::array::from_fn(|i| ((sums[to][i] - sums[from][i]) / (to - from) as u32) as u8)
        }));
    }
    smooth
}

#[cfg(test)]
mod tests {
    use super::{smooth_rows, turned};

    #[test]
    fn a_plain_picture_stays_plain() {
        let plain = vec![[10, 20, 30]; 40 * 3];
        assert_eq!(smooth_rows(&plain, 40), plain);
    }

    #[test]
    fn turning_twice_gives_the_same_picture() {
        let picture: Vec<[u8; 3]> = (0..6).map(|n| [n, 0, 0]).collect();
        let once = turned(&picture, 3);
        assert_eq!(
            once.iter().map(|p| p[0]).collect::<Vec<_>>(),
            [0, 3, 1, 4, 2, 5]
        );
        assert_eq!(turned(&once, 2), picture);
    }
}
