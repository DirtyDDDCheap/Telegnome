//! Turns the settings of the look into GTK's color scheme and styles.

use std::cell::{Cell, RefCell};

use relm4::adw;
use relm4::gtk::{self, gdk, glib};

use crate::components::message_bubble;
use crate::features::wallpaper::{self, lightness};
use crate::modules::night;
use crate::modules::preferences::{self, Accent, AutoNight, Preferences, Theme};

thread_local! {
    /// Overrides the accent and wallpaper tokens; replaced on every change.
    static ACCENT_PROVIDER: gtk::CssProvider = {
        let provider = gtk::CssProvider::new();
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_add_provider_for_display(
                &display,
                &provider,
                crate::STYLE_PRIORITY + 1,
            );
        }
        provider
    };
    static IS_NIGHT: Cell<bool> = const { Cell::new(false) };
    /// Runs while the theme depends on the time.
    static CLOCK: RefCell<Option<glib::SourceId>> = const { RefCell::new(None) };
}

/// Applies the color scheme, accent override and wallpaper: at startup and after every change.
pub fn apply(preferences: &Preferences) {
    let is_night = night::is_night(preferences);
    IS_NIGHT.set(is_night);
    follow_time(preferences.auto_night);
    adw::StyleManager::default().set_color_scheme(match preferences.theme {
        _ if is_night => adw::ColorScheme::ForceDark,
        Theme::System => adw::ColorScheme::Default,
        Theme::Light => adw::ColorScheme::ForceLight,
        Theme::Dark | Theme::Black => adw::ColorScheme::ForceDark,
    });
    message_bubble::set_list_mode(!preferences.bubbles);
    message_bubble::set_text_size(preferences.text_size, preferences.big_emoji);
    let is_black = is_black(preferences);
    let css = format!(
        ":root {{ --message-size: {}px; }}\n{}\n{}\n{}\n{}\n{}",
        preferences.text_size,
        accent_css(preferences),
        color_themes_css(preferences),
        swatch_css(),
        if is_black { BLACK_CSS } else { "" },
        wallpaper::builtin_css(preferences.wallpaper, preferences.bubbles, is_black)
    );
    ACCENT_PROVIDER.with(|provider| provider.load_from_string(&css));
}

/// Whether the dark theme is the black one.
pub fn is_black(preferences: &Preferences) -> bool {
    match preferences.theme {
        Theme::Black => true,
        Theme::Dark => false,
        Theme::System | Theme::Light => preferences.prefers_black,
    }
}

fn follow_time(auto_night: AutoNight) {
    CLOCK.with_borrow_mut(|clock| {
        if auto_night == AutoNight::Off {
            if let Some(running) = clock.take() {
                running.remove();
            }
        } else if clock.is_none() {
            *clock = Some(glib::timeout_add_seconds_local(60, || {
                let preferences = preferences::load();
                if night::is_night(&preferences) != IS_NIGHT.get() {
                    apply(&preferences);
                }
                glib::ControlFlow::Continue
            }));
        }
    });
}

/// The desktop's accent color can change while the app runs.
pub fn follow_system_accent() {
    adw::StyleManager::default().connect_accent_color_rgba_notify(|_| apply(&preferences::load()));
}

pub fn change(change: impl FnOnce(&mut Preferences)) {
    apply(&preferences::update(change));
}

/// One accent theme of the design (`renderVals` in mockups/Main.dc.html): the accent and its
/// gradient partner, the accent text for each theme, and the two wallpaper tints.
struct Palette<'a> {
    accent: &'a str,
    second: &'a str,
    text_light: &'a str,
    text_dark: &'a str,
    wallpaper: [&'a str; 2],
    wallpaper_dark: [&'a str; 2],
}

/// `None` for colors from elsewhere, see [`css_from`].
fn palette(accent: Accent) -> Option<Palette<'static>> {
    Some(match accent {
        Accent::System | Accent::Own => return None,
        Accent::Blue => Palette {
            accent: "#1c71d8",
            second: "#4a3fc4",
            text_light: "#1560b0",
            text_dark: "#78baf7",
            wallpaper: ["#d3e3f6", "#e6ddf6"],
            wallpaper_dark: ["#18212e", "#1a1a23"],
        },
        Accent::Teal => Palette {
            accent: "#0e7a86",
            second: "#1a6e9e",
            text_light: "#0b6670",
            text_dark: "#6fd4de",
            wallpaper: ["#d0ebe8", "#d9e6f3"],
            wallpaper_dark: ["#172226", "#181c22"],
        },
        Accent::Purple => Palette {
            accent: "#813d9c",
            second: "#b02f6c",
            text_light: "#6f2f8a",
            text_dark: "#d7a6ec",
            wallpaper: ["#e9dbf2", "#f6dbe6"],
            wallpaper_dark: ["#221c28", "#20191f"],
        },
        Accent::Pink => Palette {
            accent: "#b02f6c",
            second: "#b8341e",
            text_light: "#9a2a5e",
            text_dark: "#f5a3c7",
            wallpaper: ["#f6dbe6", "#fbe3d4"],
            wallpaper_dark: ["#271a23", "#20191b"],
        },
        Accent::Orange => Palette {
            accent: "#c04a00",
            second: "#b8341e",
            text_light: "#a33c00",
            text_dark: "#ffb380",
            wallpaper: ["#fbe4cf", "#f7dbd4"],
            wallpaper_dark: ["#291d18", "#20191b"],
        },
    })
}

fn hex(color: gdk::RGBA) -> String {
    let channel = |value: f32| (value * 255.0).round() as u8;
    let (red, green, blue) = (color.red(), color.green(), color.blue());
    format!(
        "#{:02x}{:02x}{:02x}",
        channel(red),
        channel(green),
        channel(blue)
    )
}

/// The other tones follow from the one color.
fn css_from(color: gdk::RGBA) -> String {
    let accent = hex(color);
    let text = |is_dark| hex(adw::rgba_to_standalone(&color, is_dark));
    let mix = |percent: u8, base: &str| format!("color-mix(in srgb, {accent} {percent}%, {base})");
    tokens(&Palette {
        accent: &accent,
        second: &mix(72, "black"),
        text_light: &text(false),
        text_dark: &text(true),
        wallpaper: [&mix(20, "white"), &mix(12, "white")],
        wallpaper_dark: [&mix(10, "#17171a"), &mix(4, "#17171a")],
    })
}

/// Over the dark tokens of `base.css`: what lies on the black is only slightly lighter.
const BLACK_CSS: &str = "window.dark, dnd.dark {
  --window-bg: #000000; --view-bg: #000000; --chat-bg: #000000;
  --headerbar-bg: #000000; --sidebar-bg: #000000;
  --card-bg: #1a1a1c; --popover-bg: #1f1f22; --bubble-in: #1a1a1c; --glass: #1a1a1cd9;
  --badge-muted-bg: #3a3a3f; --service-bg: #2a2a2dcc;
  --secondary-sidebar-bg-color: #000000; --active-toggle-bg-color: #2a2a2d;
}";

/// The accent tokens for both themes. Light values sit on `window`, dark ones on `window.dark`.
fn accent_css(preferences: &Preferences) -> String {
    if let Some(palette) = palette(preferences.accent) {
        return tokens(&palette);
    }
    if preferences.accent == Accent::System {
        return css_from(adw::StyleManager::default().accent_color_rgba());
    }
    let color = preferences.own_accent;
    format!(
        "{}\nwindow {{ --accent-on: {}; }}",
        css_from(wallpaper::rgba(color)),
        if lightness(color) > 0.6 {
            "#1f1f21"
        } else {
            "#ffffff"
        }
    )
}

/// Telegram's ready-made themes have colors of their own in the light and in the dark.
fn color_themes_css(preferences: &Preferences) -> String {
    let places = ["window:not(.dark)", "window.dark"];
    let themes = places.iter().zip(&preferences.color_themes).enumerate();
    themes
        .filter_map(|(is_dark, (place, theme))| {
            let theme = theme.as_ref()?;
            let tokens = wallpaper::theme_tokens(theme.accent, theme.bubble, is_dark == 1);
            Some(format!("{place} {{ {tokens} }}"))
        })
        .collect()
}

fn tokens(p: &Palette) -> String {
    format!(
        "window {{ --accent-bg: {a}; --accent-2: {second}; --accent: {light}; \
         --accent-tint: {a}24; --wp1: {w0}; --wp2: {w1}; }}\n\
         window.dark {{ --accent: {dark}; --accent-tint: {dark}33; --wp1: {d0}; --wp2: {d1}; }}",
        a = p.accent,
        second = p.second,
        light = p.text_light,
        dark = p.text_dark,
        w0 = p.wallpaper[0],
        w1 = p.wallpaper[1],
        d0 = p.wallpaper_dark[0],
        d1 = p.wallpaper_dark[1],
    )
}

/// Each swatch takes its theme's accent, so the colours stay in the one palette table.
fn swatch_css() -> String {
    Accent::ALL
        .iter()
        .filter(|accent| **accent != Accent::Own)
        .map(|accent| {
            let color = palette(*accent).map_or_else(
                || hex(adw::StyleManager::default().accent_color_rgba()),
                |palette| palette.accent.to_owned(),
            );
            format!(
                "button.accent-swatch.swatch-{} {{ background-color: {color}; }}",
                accent.key(),
            )
        })
        .chain(std::iter::once(own_swatch_css()))
        .collect::<Vec<_>>()
        .join("\n")
}

/// All colors until the user picked one.
fn own_swatch_css() -> String {
    let preferences = preferences::load();
    let look = if preferences.accent == Accent::Own {
        let color = hex(wallpaper::rgba(preferences.own_accent));
        format!("background-color: {color};")
    } else {
        "background-image: conic-gradient(#e5484d, #f5a524, #30a46c, #0ea5e9, #8e4ec6, #e5484d);"
            .to_owned()
    };
    format!("button.accent-swatch.swatch-own {{ {look} }}")
}
