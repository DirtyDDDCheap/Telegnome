//! What a chat looks like: its own background and theme, or those of the app.

mod backdrop;
mod builtin;
mod fill;
mod pattern;
mod picker;
mod picture;
mod themes;

use relm4::adw;
use relm4::gtk::{self, gdk};
use tdlib_rs::enums::{BackgroundFill, BackgroundType, ChatTheme};
use tdlib_rs::types::{Background, Chat, EmojiChatTheme, ThemeSettings};

use crate::modules::preferences;
use crate::modules::store::Store;

pub use backdrop::{Backdrop, Look};
pub use builtin::css as builtin_css;
pub use picker::{Target, present};
pub use themes::present as choose_theme;

pub fn is_dark() -> bool {
    adw::StyleManager::default().is_dark()
}

fn settings_of<'a>(store: &'a Store, name: &str) -> Option<&'a ThemeSettings> {
    let mut themes = store.chat_themes.iter();
    themes
        .find(|theme| theme.name == name)
        .map(|theme| shade_of(theme, is_dark()))
}

fn shade_of(theme: &EmojiChatTheme, is_dark: bool) -> &ThemeSettings {
    if is_dark {
        &theme.dark_settings
    } else {
        &theme.light_settings
    }
}

/// The settings of the theme that the two people of a chat gave it.
fn theme_of<'a>(store: &'a Store, chat: &Chat) -> Option<&'a ThemeSettings> {
    match chat.theme.as_ref()? {
        ChatTheme::Emoji(theme) => settings_of(store, &theme.name),
        ChatTheme::Gift(_) => None,
    }
}

/// The background of a chat; `None` for the app's own pattern or for none at all.
pub fn look_of(store: &Store, chat: &Chat) -> Option<Look> {
    let preferences = preferences::load();
    if !preferences.bubbles {
        return None;
    }
    if let Some(own) = &chat.background {
        if let BackgroundType::ChatTheme(theme) = &own.background.r#type {
            let background = settings_of(store, &theme.theme_name)?.background.clone()?;
            return Some(plain(background));
        }
        return Some(Look {
            background: own.background.clone(),
            dimming: if is_dark() { own.dark_theme_dimming } else { 0 },
        });
    }
    if let Some(background) = theme_of(store, chat).and_then(|theme| theme.background.clone()) {
        return Some(plain(background));
    }
    let default = store.default_backgrounds[usize::from(is_dark())].clone();
    default.filter(|_| preferences.wallpaper).map(plain)
}

fn plain(background: Background) -> Look {
    Look {
        background,
        dimming: 0,
    }
}

/// The class of a pane with the colors of a chat's theme.
pub const THEMED_CLASS: &str = "chat-themed";

/// The colors that a chat's theme changes inside its pane.
pub fn colors_of(store: &Store, chat: &Chat) -> Option<String> {
    theme_of(store, chat).map(|theme| format!(".{THEMED_CLASS} {{ {} }}", tokens(theme)))
}

thread_local! {
    /// The colors of the open chat's theme.
    static COLORS: gtk::CssProvider = {
        let provider = gtk::CssProvider::new();
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_add_provider_for_display(
                &display,
                &provider,
                crate::STYLE_PRIORITY + 2,
            );
        }
        provider
    };
}

pub fn set_colors(colors: Option<&str>) {
    COLORS.with(|provider| provider.load_from_string(colors.unwrap_or_default()));
}

fn tokens(theme: &ThemeSettings) -> String {
    let accent = css(theme.accent_color);
    let is_dark = is_dark();
    let text = adw::rgba_to_standalone(&rgba(theme.accent_color), is_dark);
    let bubble = theme.outgoing_message_fill.as_ref().map(average);
    let mut tokens = format!(
        "--accent-bg: {accent}; --accent-tint: {accent}33; --accent: {text}; \
         --bubble-out: color-mix(in srgb, {accent} {}%, var(--bubble-in));",
        if is_dark { 42 } else { 14 }
    );
    if let Some(bubble) = bubble {
        let is_light = lightness(bubble) > 0.6;
        let (fg, meta) = if is_light {
            ("#1f1f21", "#1f1f21a6")
        } else {
            ("#ffffff", "#ffffffb3")
        };
        tokens.push_str(&format!(
            " --bubble-out: {}; --bubble-out-fg: {fg}; --bubble-out-meta: {meta};",
            css(bubble)
        ));
    }
    tokens
}

fn rgba(rgb: i32) -> gdk::RGBA {
    let [red, green, blue] = fill::color(rgb);
    gdk::RGBA::new(red, green, blue, 1.0)
}

fn css(rgb: i32) -> String {
    format!("#{:06x}", rgb & 0xff_ffff)
}

fn lightness(rgb: i32) -> f32 {
    let [red, green, blue] = fill::color(rgb);
    0.299 * red + 0.587 * green + 0.114 * blue
}

/// One color for a bubble: a gradient through all bubbles would move with every scroll.
fn average(fill: &BackgroundFill) -> i32 {
    let colors = fill::colors(fill);
    let count = colors.len().max(1) as i32;
    [16, 8, 0]
        .map(|shift| (colors.iter().map(|rgb| (rgb >> shift) & 0xff).sum::<i32>() / count) << shift)
        .iter()
        .sum()
}

#[cfg(test)]
mod tests {
    use tdlib_rs::enums::BackgroundFill;
    use tdlib_rs::types::BackgroundFillGradient;

    use super::{average, css};

    #[test]
    fn a_bubble_takes_the_middle_of_a_gradient() {
        let fill = BackgroundFill::Gradient(BackgroundFillGradient {
            top_color: 0x20_40_00,
            bottom_color: 0x40_00_ff,
            rotation_angle: 0,
        });
        assert_eq!(css(average(&fill)), "#30207f");
    }
}
