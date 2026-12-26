use gettextrs::gettext;
use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk::{self, gdk};

use relm4::Sender;

use super::SettingsMsg;
use crate::components::message_bubble;
use crate::features::chat::wallpaper;
use crate::modules::preferences::{self, Accent, Preferences, Theme};

fn theme_labels() -> [String; 4] {
    [
        gettext("System"),
        gettext("Light"),
        gettext("Dark"),
        "AMOLED".to_owned(),
    ]
}

fn accent_labels() -> [String; 6] {
    [
        gettext("Blue"),
        gettext("Teal"),
        gettext("Purple"),
        gettext("Pink"),
        gettext("Orange"),
        gettext("System"),
    ]
}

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
}

/// The design's appearance card: theme tiles, accent swatches and wallpaper tiles.
pub fn group(toast: &Sender<SettingsMsg>) -> adw::PreferencesGroup {
    let preferences = preferences::load();
    let group = adw::PreferencesGroup::builder()
        .title(gettext("Appearance"))
        .build();
    group.add(&theme_row(preferences.theme));
    group.add(&accent_row(preferences.accent));
    let wallpaper = wallpaper_row(preferences.wallpaper, toast);
    group.add(&bubbles_row(preferences.bubbles, &wallpaper, toast));
    group.add(&wallpaper);
    group
}

fn card_row(
    title: &str,
    subtitle: Option<&gtk::Label>,
    content: &impl IsA<gtk::Widget>,
) -> gtk::ListBoxRow {
    let heading = gtk::Label::builder().label(title).xalign(0.0).build();
    let column = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["appearance-row"])
        .build();
    column.append(&heading);
    if let Some(subtitle) = subtitle {
        column.append(subtitle);
    }
    column.append(content);
    gtk::ListBoxRow::builder()
        .child(&column)
        .activatable(false)
        .selectable(false)
        .build()
}

/// Buttons of one choice: clicking one marks it `selected` and clears the others.
fn choice_buttons(
    buttons: &[gtk::Button],
    selected: Option<usize>,
    on_pick: impl Fn(usize) + Clone + 'static,
) {
    for (index, button) in buttons.iter().enumerate() {
        if Some(index) == selected {
            button.add_css_class("selected");
        }
        let (all, on_pick) = (buttons.to_vec(), on_pick.clone());
        button.connect_clicked(move |_| {
            for (other_index, other) in all.iter().enumerate() {
                if other_index == index {
                    other.add_css_class("selected");
                } else {
                    other.remove_css_class("selected");
                }
            }
            on_pick(index);
        });
    }
}

fn theme_row(current: Theme) -> gtk::ListBoxRow {
    let tiles = gtk::Box::builder().spacing(12).homogeneous(true).build();
    let buttons: Vec<gtk::Button> = Theme::ALL
        .iter()
        .zip(theme_labels())
        .map(|(theme, label)| {
            let preview = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(5)
                .valign(gtk::Align::Fill)
                .css_classes(["theme-preview"])
                .build();
            preview.add_css_class(&format!("theme-{}", theme.key()));
            preview.set_size_request(-1, 64);
            let line = gtk::Box::builder()
                .css_classes(["preview-line"])
                .halign(gtk::Align::Start)
                .valign(gtk::Align::End)
                .vexpand(true)
                .build();
            line.set_size_request(48, 10);
            let bubble = gtk::Box::builder()
                .css_classes(["preview-bubble"])
                .halign(gtk::Align::End)
                .valign(gtk::Align::Start)
                .vexpand(true)
                .build();
            bubble.set_size_request(40, 10);
            preview.append(&line);
            preview.append(&bubble);
            let column = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(6)
                .build();
            column.append(&preview);
            column.append(
                &gtk::Label::builder()
                    .label(&label)
                    .css_classes(["tile-label"])
                    .build(),
            );
            let button = gtk::Button::builder()
                .child(&column)
                .css_classes(["flat", "theme-tile"])
                .tooltip_text(&label)
                .build();
            tiles.append(&button);
            button
        })
        .collect();
    choice_buttons(
        &buttons,
        Theme::ALL.iter().position(|t| *t == current),
        |index| {
            if let Some(&theme) = Theme::ALL.get(index) {
                change(|preferences| preferences.theme = theme);
            }
        },
    );
    card_row(&gettext("Theme"), None, &tiles)
}

fn accent_row(current: Accent) -> gtk::ListBoxRow {
    let name = |accent: Accent| {
        let index = Accent::ALL
            .iter()
            .position(|a| *a == accent)
            .unwrap_or_default();
        accent_labels()[index].clone()
    };
    let subtitle = gtk::Label::builder()
        .label(name(current))
        .xalign(0.0)
        .css_classes(["dim-label", "row-subtitle"])
        .build();
    let swatches = gtk::Box::builder().spacing(8).homogeneous(true).build();
    let buttons: Vec<gtk::Button> = Accent::ALL
        .iter()
        .zip(accent_labels())
        .map(|(accent, label)| swatch(&format!("swatch-{}", accent.key()), &label))
        .collect();
    for button in &buttons {
        swatches.append(button);
    }
    let label = subtitle.clone();
    choice_buttons(
        &buttons,
        Accent::ALL.iter().position(|a| *a == current),
        move |index| {
            if let Some(&accent) = Accent::ALL.get(index) {
                label.set_label(&name(accent));
                change(|preferences| preferences.accent = accent);
            }
        },
    );
    card_row(&gettext("Accent Color"), Some(&subtitle), &swatches)
}

fn swatch(class: &str, label: &str) -> gtk::Button {
    let button = gtk::Button::builder()
        .css_classes(["accent-swatch", class])
        .tooltip_text(label)
        .valign(gtk::Align::Center)
        .halign(gtk::Align::Center)
        .build();
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button
}

/// Off is macOS Telegram's list mode, which has no wallpaper either.
fn bubbles_row(
    is_on: bool,
    wallpaper: &gtk::ListBoxRow,
    settings: &Sender<SettingsMsg>,
) -> adw::SwitchRow {
    let row = adw::SwitchRow::builder()
        .title(gettext("Bubble Mode"))
        .active(is_on)
        .build();
    wallpaper.set_sensitive(is_on);
    let (wallpaper, settings) = (wallpaper.clone(), settings.clone());
    row.connect_active_notify(move |row| {
        let is_on = row.is_active();
        wallpaper.set_sensitive(is_on);
        change(|preferences| preferences.bubbles = is_on);
        settings.emit(SettingsMsg::MessageStyleChanged);
    });
    row
}

/// Our wallpaper is on or off: the first tile is the pattern, the last none. The two picture
/// tiles of the design are placeholders.
fn wallpaper_row(is_on: bool, toast: &Sender<SettingsMsg>) -> gtk::ListBoxRow {
    let tiles = gtk::Box::builder().spacing(10).homogeneous(true).build();
    let tile = |class: &str, label: String| {
        let button = gtk::Button::builder()
            .css_classes(["wallpaper-tile", class])
            .tooltip_text(&label)
            .build();
        button.set_size_request(-1, 72);
        button.update_property(&[gtk::accessible::Property::Label(&label)]);
        tiles.append(&button);
        button
    };
    let pattern = tile("pattern", gettext("Pattern"));
    for (class, label) in [
        ("sunset", gettext("Sunset")),
        ("mountains", gettext("Mountains")),
    ] {
        let toast = toast.clone();
        tile(class, label).connect_clicked(move |_| {
            toast.emit(SettingsMsg::Toast(gettext("Not implemented yet")));
        });
    }
    let none = tile("none", gettext("No Wallpaper"));
    choice_buttons(&[pattern, none], Some(if is_on { 0 } else { 1 }), |index| {
        change(|preferences| preferences.wallpaper = index == 0);
    });
    card_row(&gettext("Chat Wallpaper"), None, &tiles)
}

/// Applies the color scheme, accent override and wallpaper: at startup and after every change.
pub fn apply(preferences: &Preferences) {
    adw::StyleManager::default().set_color_scheme(match preferences.theme {
        Theme::System => adw::ColorScheme::Default,
        Theme::Light => adw::ColorScheme::ForceLight,
        Theme::Dark | Theme::Black => adw::ColorScheme::ForceDark,
    });
    message_bubble::set_list_mode(!preferences.bubbles);
    let is_black = preferences.theme == Theme::Black;
    let css = format!(
        "{}\n{}\n{}\n{}",
        accent_css(preferences.accent),
        swatch_css(),
        if is_black { BLACK_CSS } else { "" },
        wallpaper::css(preferences.wallpaper, preferences.bubbles, is_black)
    );
    ACCENT_PROVIDER.with(|provider| provider.load_from_string(&css));
}

/// The desktop's accent color can change while the app runs.
pub fn follow_system_accent() {
    adw::StyleManager::default().connect_accent_color_rgba_notify(|_| apply(&preferences::load()));
}

fn change(change: impl FnOnce(&mut Preferences)) {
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

/// `None` for the system's accent, see [`system_accent_css`].
fn palette(accent: Accent) -> Option<Palette<'static>> {
    Some(match accent {
        Accent::System => return None,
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

/// The other tones follow from the one color the desktop gives.
fn system_accent_css() -> String {
    let manager = adw::StyleManager::default();
    let accent = hex(manager.accent_color_rgba());
    let text = |is_dark| hex(manager.accent_color().to_standalone_rgba(is_dark));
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
const BLACK_CSS: &str = "window.dark {
  --window-bg: #000000; --view-bg: #000000; --chat-bg: #000000;
  --headerbar-bg: #000000; --sidebar-bg: #000000;
  --card-bg: #1a1a1c; --popover-bg: #1f1f22; --bubble-in: #1a1a1c; --glass: #1a1a1cd9;
  --badge-muted-bg: #3a3a3f; --service-bg: #2a2a2dcc;
  --secondary-sidebar-bg-color: #000000; --active-toggle-bg-color: #2a2a2d;
}";

/// The accent tokens for both themes. Light values sit on `window`, dark ones on `window.dark`.
fn accent_css(accent: Accent) -> String {
    palette(accent).map_or_else(system_accent_css, |palette| tokens(&palette))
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
        .collect::<Vec<_>>()
        .join("\n")
}
