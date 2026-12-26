//! Reads the picture for the crop tool and writes the cropped one. Both block.

use std::path::{Path, PathBuf};

use relm4::gtk::gdk;
use relm4::gtk::gdk_pixbuf::{Colorspace, InterpType, Pixbuf, PixbufRotation};

use super::geometry::Frame;
use crate::libs::{paths, textures};

/// Also in the cache: cropped pictures that are about to be sent.
pub const DIRECTORY: &str = "cropped";
/// Sharp in the largest dialog on a HiDPI screen.
const SHOWN_MAX: f64 = 2048.0;
/// Telegram shows profile photos as squares of this side.
const PROFILE_SIDE: i32 = 640;
const JPEG_QUALITY: &str = "95";

/// What was done to a picture, so that cropping it again starts there.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Crop {
    /// Quarter turns clockwise, before mirroring.
    pub turns: u8,
    pub is_mirrored: bool,
    /// The frame in parts of the shown width.
    pub frame: Frame,
}

fn open(path: &Path) -> Option<Pixbuf> {
    let picture = Pixbuf::from_file(path).ok()?;
    Some(picture.apply_embedded_orientation().unwrap_or(picture))
}

pub fn shown(path: &Path) -> Option<gdk::Texture> {
    let picture = open(path)?;
    let (width, height) = (f64::from(picture.width()), f64::from(picture.height()));
    let scale = (SHOWN_MAX / width.max(height)).min(1.0);
    let side = |side: f64| ((side * scale).round() as i32).max(1);
    let fitted = picture.scale_simple(side(width), side(height), InterpType::Bilinear)?;
    Some(textures::texture_from_pixbuf(&fitted))
}

/// The cropped picture as a new file. A profile photo is a JPEG, the only format TDLib takes;
/// other pictures keep their transparency.
pub fn save(path: &Path, crop: Crop, is_profile: bool) -> Option<PathBuf> {
    let turn = match crop.turns % 4 {
        1 => PixbufRotation::Clockwise,
        2 => PixbufRotation::Upsidedown,
        3 => PixbufRotation::Counterclockwise,
        _ => PixbufRotation::None,
    };
    let mut picture = open(path)?.rotate_simple(turn)?;
    if crop.is_mirrored {
        picture = picture.flip(true)?;
    }

    let frame = crop.frame.scaled(f64::from(picture.width()));
    let (max_width, max_height) = (picture.width(), picture.height());
    let x = (frame.x.round() as i32).clamp(0, max_width - 1);
    let y = (frame.y.round() as i32).clamp(0, max_height - 1);
    let width = (frame.width.round() as i32).clamp(1, max_width - x);
    let height = (frame.height.round() as i32).clamp(1, max_height - y);
    let mut cropped = picture.new_subpixbuf(x, y, width, height);
    if is_profile {
        cropped = cropped.scale_simple(PROFILE_SIDE, PROFILE_SIDE, InterpType::Bilinear)?;
        if cropped.has_alpha() {
            cropped = on_white(&cropped)?;
        }
    }

    let (kind, extension, options): (_, _, &[(&str, &str)]) = if cropped.has_alpha() {
        ("png", "png", &[])
    } else {
        ("jpeg", "jpg", &[("quality", JPEG_QUALITY)])
    };
    let path = paths::new_cache_file(DIRECTORY, extension).ok()?;
    cropped.savev(&path, kind, options).ok()?;
    Some(path)
}

fn on_white(picture: &Pixbuf) -> Option<Pixbuf> {
    let (width, height) = (picture.width(), picture.height());
    // Without an alpha channel: with one, gdk-pixbuf writes the JPEG in shades of grey.
    let white = Pixbuf::new(Colorspace::Rgb, false, 8, width, height)?;
    white.fill(0xffffffff);
    let nearest = InterpType::Nearest;
    picture.composite(
        &white, 0, 0, width, height, 0.0, 0.0, 1.0, 1.0, nearest, 255,
    );
    Some(white)
}

#[cfg(test)]
mod tests {
    use super::*;
    use relm4::gtk::glib;

    /// Red, green, blue and transparent quarters, clockwise from the top left.
    fn quarters(name: &str) -> PathBuf {
        let picture = Pixbuf::new(Colorspace::Rgb, true, 8, 80, 40).unwrap();
        for (x, y, color) in [
            (0, 0, 0xff0000ff),
            (40, 0, 0x00ff00ff),
            (40, 20, 0x0000ffff),
            (0, 20, 0),
        ] {
            picture.new_subpixbuf(x, y, 40, 20).fill(color);
        }
        let path = glib::tmp_dir().join(name);
        picture.savev(&path, "png", &[]).unwrap();
        path
    }

    fn saved(source: &Path, crop: Crop, is_profile: bool) -> (Pixbuf, String) {
        let path = save(source, crop, is_profile).unwrap();
        let picture = Pixbuf::from_file(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let extension = path.extension().unwrap().to_string_lossy().into_owned();
        (picture, extension)
    }

    #[test]
    fn a_turned_and_mirrored_corner_is_the_shown_one() {
        let source = quarters("ggram-quarters-turned.png");
        // Turned clockwise the top row is transparent, red; mirrored it is red, transparent.
        let mut crop = Crop {
            turns: 1,
            is_mirrored: true,
            frame: Frame {
                x: 0.0,
                y: 0.0,
                width: 0.5,
                height: 0.5,
            },
        };
        let (picture, extension) = saved(&source, crop, false);
        assert_eq!((picture.width(), picture.height()), (20, 20));
        assert_eq!(picture.read_pixel_bytes()[..4], [255, 0, 0, 255]);
        assert_eq!(extension, "png");

        crop.is_mirrored = false;
        let (picture, _) = saved(&source, crop, false);
        assert_eq!(picture.read_pixel_bytes()[3], 0);
        std::fs::remove_file(source).unwrap();
    }

    #[test]
    fn a_profile_photo_is_a_jpeg_without_transparency() {
        let source = quarters("ggram-quarters-profile.png");
        let crop = Crop {
            frame: Frame {
                x: 0.0,
                y: 0.25,
                width: 0.25,
                height: 0.25,
            },
            ..Crop::default()
        };
        let (picture, extension) = saved(&source, crop, true);
        std::fs::remove_file(source).unwrap();
        let side = (picture.width(), picture.height());
        assert_eq!(side, (PROFILE_SIDE, PROFILE_SIDE));
        assert_eq!(extension, "jpg");
        assert!(picture.read_pixel_bytes()[0] > 250);
    }

    #[test]
    fn a_profile_photo_keeps_its_colors() {
        let source = quarters("ggram-quarters-colors.png");
        let crop = Crop {
            frame: Frame {
                x: 0.0,
                y: 0.0,
                width: 0.25,
                height: 0.25,
            },
            ..Crop::default()
        };
        let (picture, _) = saved(&source, crop, true);
        std::fs::remove_file(source).unwrap();
        let pixels = picture.read_pixel_bytes();
        assert!(pixels[0] > 250 && pixels[1] < 5 && pixels[2] < 5);
    }
}
