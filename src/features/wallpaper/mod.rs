//! What a chat looks like: its own background and theme, or those of the app.

mod backdrop;
mod builtin;
mod fill;
mod maker;
mod pattern;
mod picker;
mod picture;
mod themes;

use std::cell::Cell;

use relm4::adw;
use relm4::gtk::{self, gdk};
use tdlib_rs::enums::{BackgroundFill, BackgroundType, ChatTheme};
use tdlib_rs::types::{Background, Chat, EmojiChatTheme, ThemeSettings};

use crate::modules::preferences;
use crate::modules::store::Store;

pub use backdrop::{Backdrop, Look};
pub use builtin::css as builtin_css;
pub use picker::{Target, present};
pub use themes::{
    chosen as chosen_theme, no_theme_tile, present as choose_theme, set_for_all, tile,
};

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

/// The background of all chats that have no own one.
pub fn default_look(store: &Store) -> Option<Look> {
    let preferences = preferences::load();
    let default = store.default_backgrounds[usize::from(is_dark())].clone();
    default
        .filter(|_| preferences.wallpaper && preferences.bubbles)
        .map(plain)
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
    default_look(store)
}

fn plain(background: Background) -> Look {
    Look {
        background,
        dimming: 0,
    }
}

/// The colors that a chat's theme changes inside its pane, for [`PaneColors`].
pub fn colors_of(store: &Store, chat: &Chat) -> Option<String> {
    theme_of(store, chat).map(|theme| {
        let bubble = theme.outgoing_message_fill.as_ref().map(average);
        theme_tokens(theme.accent_color, bubble, is_dark())
    })
}

/// The colors of a chat's theme in one pane: windows may show chats with different ones.
pub struct PaneColors {
    class: String,
    tokens: Option<String>,
    provider: gtk::CssProvider,
}

impl PaneColors {
    pub fn new() -> Self {
        thread_local! {
            static COUNT: Cell<u32> = const { Cell::new(0) };
        }
        let number = COUNT.replace(COUNT.get() + 1);
        let provider = gtk::CssProvider::new();
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_add_provider_for_display(
                &display,
                &provider,
                crate::STYLE_PRIORITY + 2,
            );
        }
        Self {
            class: format!("chat-themed-{number}"),
            tokens: None,
            provider,
        }
    }

    pub fn show(&mut self, tokens: Option<String>) {
        // Loading a style makes GTK look at every widget again.
        if self.tokens != tokens {
            let style = tokens
                .as_ref()
                .map(|it| format!(".{} {{ {it} }}", self.class));
            self.provider.load_from_string(&style.unwrap_or_default());
            self.tokens = tokens;
        }
    }

    /// The pane's class, while there are any.
    pub fn class(&self) -> Option<&str> {
        self.tokens.as_ref().map(|_| self.class.as_str())
    }
}

impl Drop for PaneColors {
    fn drop(&mut self) {
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_remove_provider_for_display(&display, &self.provider);
        }
    }
}

/// The style of a theme from its accent and the color of the user's own bubbles.
pub fn theme_tokens(accent: i32, bubble: Option<i32>, is_dark: bool) -> String {
    let text = adw::rgba_to_standalone(&rgba(accent), is_dark);
    let accent = css(accent);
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

pub fn rgba(rgb: i32) -> gdk::RGBA {
    let [red, green, blue] = fill::color(rgb);
    gdk::RGBA::new(red, green, blue, 1.0)
}

pub fn rgb(color: &gdk::RGBA) -> i32 {
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as i32;
    channel(color.red()) << 16 | channel(color.green()) << 8 | channel(color.blue())
}

fn css(rgb: i32) -> String {
    format!("#{:06x}", rgb & 0xff_ffff)
}

pub fn lightness(rgb: i32) -> f32 {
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
