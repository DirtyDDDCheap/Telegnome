//! The colors of a background as a small texture, which GTK stretches over the pane.

use relm4::gtk::prelude::*;
use relm4::gtk::{gdk, glib};
use tdlib_rs::enums::BackgroundFill;

/// Enough for color runs without edges; there is nothing sharp in them.
const SIDE: usize = 64;

type Color = [f32; 3];

pub fn color(rgb: i32) -> Color {
    [16, 8, 0].map(|shift| ((rgb >> shift) & 0xff) as f32 / 255.0)
}

pub fn colors(fill: &BackgroundFill) -> Vec<i32> {
    match fill {
        BackgroundFill::Solid(solid) => vec![solid.color],
        BackgroundFill::Gradient(gradient) => vec![gradient.top_color, gradient.bottom_color],
        BackgroundFill::FreeformGradient(gradient) => gradient.colors.clone(),
    }
}

pub fn texture(fill: &BackgroundFill) -> gdk::Texture {
    let points = (0..SIDE * SIDE).map(|index| {
        let place = |step: usize| (step as f32 + 0.5) / SIDE as f32;
        (place(index % SIDE), place(index / SIDE))
    });
    let pixels: Vec<u8> = match fill {
        BackgroundFill::Solid(solid) => {
            let color = color(solid.color);
            points.flat_map(|_| bytes(color)).collect()
        }
        BackgroundFill::Gradient(gradient) => {
            let ends = (color(gradient.top_color), color(gradient.bottom_color));
            points
                .flat_map(|point| {
                    let part = along(point, gradient.rotation_angle);
                    bytes(std::array::from_fn(|i| {
                        ends.0[i] + (ends.1[i] - ends.0[i]) * part
                    }))
                })
                .collect()
        }
        BackgroundFill::FreeformGradient(gradient) => {
            let colors: Vec<Color> = gradient.colors.iter().map(|&rgb| color(rgb)).collect();
            points
                .flat_map(|point| bytes(freeform(point, &colors)))
                .collect()
        }
    };
    gdk::MemoryTexture::new(
        SIDE as i32,
        SIDE as i32,
        gdk::MemoryFormat::R8g8b8,
        &glib::Bytes::from_owned(pixels),
        SIDE * 3,
    )
    .upcast()
}

fn bytes(color: Color) -> [u8; 3] {
    color.map(|channel| (channel.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// How far a point lies from the first color to the second. 0 degrees run from top to bottom,
/// more turn it clockwise.
fn along((x, y): (f32, f32), degrees: i32) -> f32 {
    let (sin, cos) = (degrees as f32).to_radians().sin_cos();
    let reach = sin.abs() + cos.abs();
    (0.5 + ((y - 0.5) * cos - (x - 0.5) * sin) / reach).clamp(0.0, 1.0)
}

/// Where the three or four colors have their centres, as in Telegram's own apps.
const CENTRES: [(f32, f32); 4] = [(0.80, 0.10), (0.35, 0.25), (0.20, 0.90), (0.65, 0.75)];

fn freeform((x, y): (f32, f32), colors: &[Color]) -> Color {
    let (from_x, from_y) = (x - 0.5, y - 0.5);
    let swirl = 0.35 * from_x.hypot(from_y);
    let (sin, cos) = (swirl * swirl * 0.8 * 8.0).sin_cos();
    let x = (0.5 + from_x * cos - from_y * sin).clamp(0.0, 1.0);
    let y = (0.5 + from_x * sin + from_y * cos).clamp(0.0, 1.0);

    let mut sum = 0.0;
    let mut mixed = [0.0; 3];
    for (color, centre) in colors.iter().zip(CENTRES) {
        let weight = (0.9 - (x - centre.0).hypot(y - centre.1)).max(0.0).powi(4);
        sum += weight;
        for (channel, part) in mixed.iter_mut().zip(color) {
            *channel += part * weight;
        }
    }
    if sum == 0.0 {
        return colors.first().copied().unwrap_or_default();
    }
    mixed.map(|channel| channel / sum)
}

#[cfg(test)]
mod tests {
    use super::{along, freeform};

    #[test]
    fn a_gradient_turns_clockwise() {
        assert!(along((0.5, 0.0), 0) < 0.01 && along((0.5, 1.0), 0) > 0.99);
        assert!(along((1.0, 0.0), 45) < 0.01 && along((0.0, 1.0), 45) > 0.99);
        assert!(along((1.0, 0.5), 90) < 0.01 && along((0.0, 0.5), 90) > 0.99);
        assert!(along((0.5, 1.0), 180) < 0.01 && along((0.5, 0.0), 180) > 0.99);
    }

    #[test]
    fn one_color_stays_itself() {
        let color = [0.2, 0.4, 0.6];
        let mixed = freeform((0.3, 0.7), &[color; 4]);
        assert!(mixed.iter().zip(color).all(|(a, b)| (a - b).abs() < 1e-5));
    }
}
