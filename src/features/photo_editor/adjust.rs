//! The adjustments of light and color. They give the same look at every size of a picture.

use std::num::NonZero;
use std::thread;

use super::pixels::{PIXEL, Pixels};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dial {
    Enhance,
    Exposure,
    Contrast,
    Saturation,
    Warmth,
    Fade,
    Highlights,
    Shadows,
    Vignette,
    Grain,
    Sharpen,
}

impl Dial {
    pub const ALL: [Dial; 11] = [
        Dial::Enhance,
        Dial::Exposure,
        Dial::Contrast,
        Dial::Saturation,
        Dial::Warmth,
        Dial::Fade,
        Dial::Highlights,
        Dial::Shadows,
        Dial::Vignette,
        Dial::Grain,
        Dial::Sharpen,
    ];

    /// Whether it goes below zero too.
    pub fn is_two_sided(self) -> bool {
        matches!(
            self,
            Dial::Exposure
                | Dial::Contrast
                | Dial::Saturation
                | Dial::Warmth
                | Dial::Highlights
                | Dial::Shadows
        )
    }
}

/// How far each dial is turned, from -1 or 0 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look([f32; Dial::ALL.len()]);

impl Look {
    pub fn get(&self, dial: Dial) -> f32 {
        self.0[dial as usize]
    }

    pub fn set(&mut self, dial: Dial, to: f32) {
        self.0[dial as usize] = to;
    }
}

type Rgb = [f32; 3];

/// The darkest and the brightest light that count, for Enhance.
type Levels = (f32, f32);

pub fn apply(picture: &Pixels, look: &Look) -> Pixels {
    if *look == Look::default() {
        return picture.clone();
    }
    let levels = levels_of(picture);
    let mut data = vec![0; picture.data.len()];
    let stride = picture.width * PIXEL;
    let threads = thread::available_parallelism().map_or(1, NonZero::get);
    let rows = picture.height.div_ceil(threads.min(8)).max(1);
    thread::scope(|scope| {
        for (index, part) in data.chunks_mut(rows * stride).enumerate() {
            scope.spawn(move || {
                for (row, line) in part.chunks_mut(stride).enumerate() {
                    fill_row(picture, look, levels, index * rows + row, line);
                }
            });
        }
    });
    Pixels {
        width: picture.width,
        height: picture.height,
        data,
    }
}

fn fill_row(picture: &Pixels, look: &Look, levels: Levels, y: usize, line: &mut [u8]) {
    let long = picture.width.max(picture.height) as f32;
    let (sharpen, grain, vignette) = (
        look.get(Dial::Sharpen),
        look.get(Dial::Grain),
        look.get(Dial::Vignette),
    );
    // As wide on a small copy as on the full picture.
    let reach = ((long / 1600.0).round() as usize).max(1);
    let half = (picture.width as f32 / 2.0, picture.height as f32 / 2.0);
    for (x, target) in line.as_chunks_mut::<PIXEL>().0.iter_mut().enumerate() {
        let (mut color, alpha) = color_at(picture, x, y);
        if sharpen > 0.0 {
            let blurred = around(picture, x, y, reach);
            for (part, soft) in color.iter_mut().zip(blurred) {
                *part += (*part - soft) * sharpen * 1.6;
            }
        }
        color = tone(color, look, levels);
        if vignette > 0.0 {
            let off = (
                (x as f32 + 0.5 - half.0) / half.0,
                (y as f32 + 0.5 - half.1) / half.1,
            );
            let far = (off.0 * off.0 + off.1 * off.1).sqrt() / std::f32::consts::SQRT_2;
            let dark = smooth((far - 0.35) / 0.65) * vignette * 0.85;
            color = color.map(|part| part * (1.0 - dark));
        }
        if grain > 0.0 {
            let size = (long / 1400.0).max(1.0);
            let noise = noise((x as f32 / size) as u32, (y as f32 / size) as u32);
            color = color.map(|part| part + (noise - 0.5) * grain * 0.28);
        }
        let byte = |part: f32| (part.clamp(0.0, 1.0) * alpha * 255.0).round() as u8;
        target[0] = byte(color[2]);
        target[1] = byte(color[1]);
        target[2] = byte(color[0]);
        target[3] = (alpha * 255.0).round() as u8;
    }
}

fn tone(mut color: Rgb, look: &Look, (dark, bright): Levels) -> Rgb {
    let enhance = look.get(Dial::Enhance);
    if enhance > 0.0 {
        let spread = 1.0 / (bright - dark).max(0.2);
        color = color.map(|part| part + ((part - dark) * spread - part) * enhance);
        color = saturated(color, 1.0 + 0.2 * enhance);
    }
    let gain = look.get(Dial::Exposure).exp2();
    color = color.map(|part| part * gain);

    let light = luminance(color).clamp(0.0, 1.0);
    let (highlights, shadows) = (look.get(Dial::Highlights), look.get(Dial::Shadows));
    let lift = shadows * 0.45 * (1.0 - light).powi(3) * light.sqrt() * 2.0
        + highlights * 0.3 * light * light;
    color = color.map(|part| part + lift);

    let contrast = look.get(Dial::Contrast);
    let steep = if contrast > 0.0 {
        1.0 + contrast
    } else {
        1.0 + contrast * 0.6
    };
    color = color.map(|part| (part - 0.5) * steep + 0.5);
    let saturation = look.get(Dial::Saturation);
    let rich = if saturation > 0.0 {
        1.0 + saturation * 1.2
    } else {
        1.0 + saturation
    };
    color = saturated(color, rich);

    let warmth = look.get(Dial::Warmth) * 0.16;
    color[0] *= 1.0 + warmth;
    color[1] *= 1.0 + warmth * 0.2;
    color[2] *= 1.0 - warmth;
    let fade = look.get(Dial::Fade);
    color.map(|part| part * (1.0 - 0.35 * fade) + 0.2 * fade)
}

fn saturated(color: Rgb, by: f32) -> Rgb {
    let light = luminance(color);
    color.map(|part| light + (part - light) * by)
}

fn luminance([red, green, blue]: Rgb) -> f32 {
    0.2126 * red + 0.7152 * green + 0.0722 * blue
}

fn smooth(at: f32) -> f32 {
    let at = at.clamp(0.0, 1.0);
    at * at * (3.0 - 2.0 * at)
}

fn color_at(picture: &Pixels, x: usize, y: usize) -> (Rgb, f32) {
    let start = (y * picture.width + x) * PIXEL;
    let pixel = &picture.data[start..start + PIXEL];
    let alpha = f32::from(pixel[3]) / 255.0;
    let part = |byte: u8| f32::from(byte) / f32::from(pixel[3].max(1));
    ([part(pixel[2]), part(pixel[1]), part(pixel[0])], alpha)
}

/// The mean of the pixel and the eight around it.
fn around(picture: &Pixels, x: usize, y: usize, reach: usize) -> Rgb {
    let mut sum = [0.0; 3];
    for y in [
        y.saturating_sub(reach),
        y,
        (y + reach).min(picture.height - 1),
    ] {
        for x in [
            x.saturating_sub(reach),
            x,
            (x + reach).min(picture.width - 1),
        ] {
            let (color, _) = color_at(picture, x, y);
            for (sum, part) in sum.iter_mut().zip(color) {
                *sum += part;
            }
        }
    }
    sum.map(|part| part / 9.0)
}

/// From 0 to 1, always the same for a place.
fn noise(x: u32, y: u32) -> f32 {
    let mut hash = x.wrapping_mul(0x9e37_79b1) ^ y.wrapping_mul(0x85eb_ca77);
    hash = (hash ^ (hash >> 15)).wrapping_mul(0x2c1b_3c6d);
    hash = (hash ^ (hash >> 12)).wrapping_mul(0x297a_2d39);
    (hash ^ (hash >> 15)) as f32 / u32::MAX as f32
}

/// Leaves out the darkest and the brightest hundredth: single pixels say nothing.
fn levels_of(picture: &Pixels) -> Levels {
    let mut counts = [0usize; 256];
    let step = (picture.data.len() / PIXEL / 100_000).max(1);
    let mut total = 0;
    for pixel in picture.data.as_chunks::<PIXEL>().0.iter().step_by(step) {
        let light = luminance([pixel[2], pixel[1], pixel[0]].map(f32::from));
        counts[light.round().clamp(0.0, 255.0) as usize] += 1;
        total += 1;
    }
    let edge = total / 100;
    let dark = first_above(edge, counts.iter().copied().enumerate());
    let bright = first_above(edge, counts.iter().copied().enumerate().rev());
    (dark, bright)
}

fn first_above(edge: usize, mut counts: impl Iterator<Item = (usize, usize)>) -> f32 {
    let mut seen = 0;
    let found = counts.find(|(_, count)| {
        seen += count;
        seen > edge
    });
    found.map_or(0.0, |(light, _)| light as f32 / 255.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gray(level: u8, side: usize) -> Pixels {
        let data = [level, level, level, 255].repeat(side * side);
        Pixels {
            width: side,
            height: side,
            data,
        }
    }

    fn with(dial: Dial, to: f32) -> Look {
        let mut look = Look::default();
        look.set(dial, to);
        look
    }

    #[test]
    fn untouched_dials_change_nothing() {
        let picture = gray(90, 5);
        assert_eq!(apply(&picture, &Look::default()), picture);
        // Every pixel goes through the maths here, and only the vignette's edge changes.
        let middle = apply(&picture, &with(Dial::Vignette, 0.5)).data[2 * 5 * PIXEL + 8];
        assert_eq!(middle, 90);
    }

    #[test]
    fn exposure_brightens_and_darkens() {
        let picture = gray(90, 4);
        assert!(apply(&picture, &with(Dial::Exposure, 0.5)).data[0] > 90);
        assert!(apply(&picture, &with(Dial::Exposure, -0.5)).data[0] < 90);
    }

    #[test]
    fn warmth_moves_red_and_blue_apart() {
        let warm = apply(&gray(120, 4), &with(Dial::Warmth, 1.0)).data;
        assert!(warm[2] > 120 && warm[0] < 120 && warm[3] == 255);
    }

    #[test]
    fn transparent_pixels_stay_so() {
        let mut picture = gray(0, 2);
        picture.data.fill(0);
        assert_eq!(apply(&picture, &with(Dial::Fade, 1.0)), picture);
    }
}
