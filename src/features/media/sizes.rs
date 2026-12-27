use tdlib_rs::types::{Minithumbnail, PhotoSize};

use crate::libs::textures;

/// Photos, videos and animations never grow past this, like Unigram's `TelegramMediaMax*`.
const MEDIA_MAX: i32 = 432;
const MEDIA_MIN: i32 = 96;
/// As in Telegram for macOS: a text under a narrower picture would be hard to read.
const CAPTION_MIN: i32 = 320;
pub(super) const STICKER_MAX: i32 = 224;
pub const VIDEO_NOTE_SIZE: i32 = 224;
const FALLBACK_SIZE: (i32, i32) = (320, 200);

/// The picture size of a photo, video or animation: the source size, scaled down to fit
/// 432 × 432, then raised to at least 96 × 96 (Unigram's `AspectView`).
pub fn media_size(width: i32, height: i32) -> (i32, i32) {
    if width <= 0 || height <= 0 {
        return FALLBACK_SIZE;
    }

    let (mut w, mut h) = (f64::from(width), f64::from(height));
    let max = f64::from(MEDIA_MAX);
    if w > max || h > max {
        let ratio = (max / w).min(max / h);
        (w, h) = (w * ratio, h * ratio);
    }

    let min = f64::from(MEDIA_MIN);
    (w.max(min).round() as i32, h.max(min).round() as i32)
}

/// How wide a picture's place is with a text under it. The picture keeps its size.
pub fn captioned_width(picture: i32) -> i32 {
    picture.max(CAPTION_MIN)
}

/// The real size of a photo. A copy that an app sent without saying its size has none, but
/// the ones that Telegram made of it do.
pub(super) fn natural_size(sizes: &[PhotoSize], mini: Option<&Minithumbnail>) -> (i32, i32) {
    let known = sizes
        .iter()
        .rev()
        .map(|size| (size.width, size.height))
        .find(|(width, height)| *width > 0 && *height > 0);
    known
        .or_else(|| {
            // Tiny, but of the same shape.
            let mini = mini.filter(|mini| mini.width > 0 && mini.height > 0)?;
            let scale = MEDIA_MAX / mini.width.max(mini.height) + 1;
            Some((mini.width * scale, mini.height * scale))
        })
        .unwrap_or(FALLBACK_SIZE)
}

pub fn fit_box(width: i32, height: i32, max: i32) -> (i32, i32) {
    if width <= 0 || height <= 0 {
        return (max, max);
    }

    let ratio = (f64::from(max) / f64::from(width))
        .min(f64::from(max) / f64::from(height))
        .min(1.0);
    (
        ((f64::from(width) * ratio).round() as i32).max(1),
        ((f64::from(height) * ratio).round() as i32).max(1),
    )
}

/// A size this close to the wanted one saves downloading the next, much bigger one.
const NEARLY: f64 = 0.9;

/// The smallest size that is sharp at `width` on every screen.
pub fn photo_size_for(sizes: &[PhotoSize], width: i32) -> Option<&PhotoSize> {
    let wanted = f64::from(width) * textures::pixel_ratio() * NEARLY;
    sizes
        .iter()
        .find(|size| f64::from(size.width) >= wanted)
        .or_else(|| sizes.last())
}

/// The smallest size that fills a square with sides of `side` sharply on every screen.
pub fn photo_covering(sizes: &[PhotoSize], side: i32) -> Option<&PhotoSize> {
    let wanted = f64::from(side) * textures::pixel_ratio() * NEARLY;
    sizes
        .iter()
        .find(|size| f64::from(size.width.min(size.height)) >= wanted)
        .or_else(|| sizes.last())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(width: i32, height: i32) -> PhotoSize {
        PhotoSize {
            width,
            height,
            ..PhotoSize::default()
        }
    }

    #[test]
    fn a_photo_sent_without_its_size_keeps_its_shape() {
        let sizes = [size(180, 320), size(450, 800), size(0, 0)];
        assert_eq!(natural_size(&sizes, None), (450, 800));

        let mini = Minithumbnail {
            width: 22,
            height: 40,
            ..Minithumbnail::default()
        };
        let (width, height) = natural_size(&[size(0, 0)], Some(&mini));
        assert_eq!(width * 40, height * 22);
        assert!(height >= MEDIA_MAX);
        assert_eq!(natural_size(&[size(0, 0)], None), FALLBACK_SIZE);
    }

    #[test]
    fn a_small_square_is_filled_by_the_short_side() {
        // Wide enough for any screen, but not high enough.
        let sizes = [size(2000, 10), size(2000, 1500), size(4000, 3000)];
        let picked = photo_covering(&sizes, 36).map(|size| size.height);
        assert_eq!(picked, Some(1500));
        let picked = photo_covering(&sizes[..1], 36).map(|size| size.height);
        assert_eq!(picked, Some(10));
    }
}
