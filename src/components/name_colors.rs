//! The color that Telegram gives to a person or a chat: of the name, the replies to them, the
//! links and quotes they send. A widget with [`classes`] hands it to all that is inside, as
//! `--name`, `--name-tint` for what lies behind a text, and `--name-bar` for the bar beside it.

use std::cell::RefCell;
use std::collections::HashSet;
use std::f32::consts::SQRT_2;
use std::fmt::Write;

use relm4::gtk::{self, gdk};
use tdlib_rs::types::AccentColor;

/// Telegram's base colors, 0 red … 6 pink, are in `base.css`.
pub const BASE_COUNT: i32 = 7;
/// Of a bar's stripes together, from top to bottom.
const STRIPES: f32 = 18.0;

thread_local! {
    static KNOWN: RefCell<HashSet<i32>> = RefCell::default();
    static PROVIDER: gtk::CssProvider = {
        let provider = gtk::CssProvider::new();
        if let Some(display) = gdk::Display::default() {
            let priority = crate::STYLE_PRIORITY + 1;
            gtk::style_context_add_provider_for_display(&display, &provider, priority);
        }
        provider
    };
}

/// Takes the colors that Telegram has besides the base ones.
pub fn load(colors: &[AccentColor]) {
    KNOWN.with_borrow_mut(|known| *known = colors.iter().map(|color| color.id).collect());
    PROVIDER.with(|provider| provider.load_from_string(&css(colors)));
}

pub fn classes(id: i32) -> [String; 2] {
    let is_known = KNOWN.with_borrow(|known| known.contains(&id));
    let id = if is_known {
        id
    } else {
        id.rem_euclid(BASE_COUNT)
    };
    ["named".to_owned(), format!("name-{id}")]
}

fn css(colors: &[AccentColor]) -> String {
    let mut css = String::new();
    for color in colors {
        let themes = [
            ("", &color.light_theme_colors),
            ("window.dark ", &color.dark_theme_colors),
        ];
        for (theme, shades) in themes {
            let Some(first) = shades.first() else {
                continue;
            };
            let _ = writeln!(
                css,
                "{theme}.name-{} {{ --name: {}; --name-bar: {}; }}",
                color.id,
                hex(*first),
                bar(shades)
            );
        }
    }
    css
}

/// Slanted stripes of all shades.
fn bar(shades: &[i32]) -> String {
    // Across the slant they are thinner.
    let stripe = STRIPES / shades.len() as f32 / SQRT_2;
    let stops: Vec<String> = shades
        .iter()
        .enumerate()
        .map(|(index, shade)| {
            let (color, start) = (hex(*shade), stripe * index as f32);
            format!("{color} {start:.2}px, {color} {:.2}px", start + stripe)
        })
        .collect();
    format!("repeating-linear-gradient(135deg, {})", stops.join(", "))
}

fn hex(rgb: i32) -> String {
    format!("#{:06x}", rgb & 0xff_ffff)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_color_of_two_shades_has_stripes() {
        let color = AccentColor {
            id: 9,
            built_in_accent_color_id: 2,
            light_theme_colors: vec![0xa0_5f_f3, 0xf4_8f_ff],
            dark_theme_colors: vec![],
            ..Default::default()
        };
        assert_eq!(
            css(&[color]),
            ".name-9 { --name: #a05ff3; --name-bar: repeating-linear-gradient(135deg, \
             #a05ff3 0.00px, #a05ff3 6.36px, #f48fff 6.36px, #f48fff 12.73px); }\n"
        );
    }

    #[test]
    fn a_color_that_nobody_told_of_is_a_base_one() {
        assert_eq!(classes(3)[1], "name-3");
        assert_eq!(classes(9)[1], "name-2");
    }
}
