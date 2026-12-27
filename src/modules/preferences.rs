use std::path::PathBuf;

use gettextrs::gettext;
use relm4::gtk::glib::{KeyFile, KeyFileFlags};

use crate::libs::paths::data_file;
use crate::modules::auto_download::{self, AutoDownload};

const APPEARANCE: &str = "appearance";
const NOTIFICATIONS: &str = "notifications";
const WINDOW: &str = "window";
const PLAYER: &str = "player";
const DATA: &str = "data";
pub const SIDEBAR_WIDTH: i32 = 392;
/// Nine emoji in a row.
pub const PICKER_WIDTH: i32 = SIDEBAR_WIDTH;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    System,
    Light,
    Dark,
    /// Dark on pure black, for OLED screens.
    Black,
}

impl Theme {
    pub const ALL: [Theme; 4] = [Theme::System, Theme::Light, Theme::Dark, Theme::Black];

    pub fn key(self) -> &'static str {
        match self {
            Theme::System => "system",
            Theme::Light => "light",
            Theme::Dark => "dark",
            Theme::Black => "black",
        }
    }

    fn from_key(key: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|theme| theme.key() == key)
            .unwrap_or(Theme::System)
    }
}

/// The accent theme: the design's five palettes, or the desktop's accent color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Accent {
    Blue,
    Teal,
    Purple,
    Pink,
    Orange,
    System,
}

impl Accent {
    pub const ALL: [Accent; 6] = [
        Accent::Blue,
        Accent::Teal,
        Accent::Purple,
        Accent::Pink,
        Accent::Orange,
        Accent::System,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Accent::Blue => "blue",
            Accent::Teal => "teal",
            Accent::Purple => "purple",
            Accent::Pink => "pink",
            Accent::Orange => "orange",
            Accent::System => "system",
        }
    }

    fn from_key(key: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|accent| accent.key() == key)
            .unwrap_or(Accent::System)
    }
}

/// The interface language. `System` leaves the choice to the environment's locale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    System,
    English,
    Ukrainian,
}

impl Language {
    pub const ALL: [Language; 3] = [Language::System, Language::English, Language::Ukrainian];

    pub(crate) fn key(self) -> &'static str {
        match self {
            Language::System => "system",
            Language::English => "en",
            Language::Ukrainian => "uk",
        }
    }

    pub(crate) fn from_key(key: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|language| language.key() == key)
            .unwrap_or(Language::System)
    }

    pub fn label(self) -> String {
        match self {
            Language::System => gettext("System"),
            Language::English => "English".to_owned(),
            Language::Ukrainian => "Українська".to_owned(),
        }
    }

    /// The `LANGUAGE` value gettext reads before the locale; `None` keeps the environment's.
    pub fn gettext_language(self) -> Option<&'static str> {
        match self {
            Language::System => None,
            Language::English => Some("en"),
            Language::Ukrainian => Some("uk"),
        }
    }

    /// A real locale for the messages of the chosen language. gettext ignores `LANGUAGE`
    /// under the C locale, which a host locale missing from the system (en_US.UTF-8 in the
    /// container) falls back to; the catalog is then never read.
    pub fn messages_locale(self) -> Option<&'static str> {
        match self {
            Language::System | Language::English => None,
            Language::Ukrainian => Some("uk_UA.UTF-8"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preferences {
    pub theme: Theme,
    pub accent: Accent,
    pub wallpaper: bool,
    /// Off: the chat is a plain list with everybody on the left.
    pub bubbles: bool,
    pub show_notifications: bool,
    pub show_preview: bool,
    pub language: Language,
    /// The chat list's width in a window wide enough for two panes.
    pub sidebar_width: i32,
    pub picker_width: i32,
    /// Emoji, stickers and GIFs stay open beside the chat.
    pub picker_panel: bool,
    /// The button of the empty message box records video messages and no voice messages.
    pub records_video: bool,
    /// The speeds and the volume of the player, in percent.
    pub music_rate: i32,
    pub voice_rate: i32,
    pub video_rate: i32,
    pub volume: i32,
    pub autoplay_gifs: bool,
    pub autoplay_videos: bool,
    pub auto_download: AutoDownload,
    /// Where messages are translated to: a code of Telegram's, empty for the app's language.
    pub translate_to: String,
    /// The languages that need no translation; `None` until the user picks them.
    pub kept_languages: Option<Vec<String>>,
    /// The chats that are shown translated.
    pub translated_chats: Vec<i64>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            accent: Accent::System,
            wallpaper: true,
            bubbles: true,
            show_notifications: true,
            show_preview: true,
            language: Language::Ukrainian,
            sidebar_width: SIDEBAR_WIDTH,
            picker_width: PICKER_WIDTH,
            picker_panel: false,
            records_video: false,
            music_rate: 100,
            voice_rate: 100,
            video_rate: 100,
            volume: 100,
            autoplay_gifs: true,
            autoplay_videos: true,
            auto_download: AutoDownload::default(),
            translate_to: String::new(),
            kept_languages: None,
            translated_chats: Vec::new(),
        }
    }
}

fn listed(text: &str) -> impl Iterator<Item = &str> {
    text.split(',').filter(|part| !part.is_empty())
}

/// In the order of `auto_download::Place`.
const DOWNLOAD_KEYS: [&str; 3] = [
    "auto-download-private-chats",
    "auto-download-groups",
    "auto-download-channels",
];

fn load_auto_download(file: &KeyFile) -> AutoDownload {
    let mut settings = AutoDownload::default();
    if let Ok(is_on) = file.boolean(DATA, "auto-download") {
        settings.is_on = is_on;
    }
    for (key, rules) in DOWNLOAD_KEYS.iter().zip(&mut settings.rules) {
        let saved = file.string(DATA, key).ok();
        if let Some(saved) = saved.and_then(|text| auto_download::from_text(&text)) {
            *rules = saved;
        }
    }
    settings
}

fn path() -> PathBuf {
    data_file("preferences.ini")
}

pub fn load() -> Preferences {
    let file = KeyFile::new();
    let _ = file.load_from_file(path(), KeyFileFlags::NONE);
    let defaults = Preferences::default();

    Preferences {
        theme: file
            .string(APPEARANCE, "theme")
            .map_or(defaults.theme, |key| Theme::from_key(&key)),
        accent: file
            .string(APPEARANCE, "accent")
            .map_or(defaults.accent, |key| Accent::from_key(&key)),
        wallpaper: file
            .boolean(APPEARANCE, "wallpaper")
            .unwrap_or(defaults.wallpaper),
        bubbles: file
            .boolean(APPEARANCE, "bubbles")
            .unwrap_or(defaults.bubbles),
        show_notifications: file
            .boolean(NOTIFICATIONS, "show")
            .unwrap_or(defaults.show_notifications),
        show_preview: file
            .boolean(NOTIFICATIONS, "preview")
            .unwrap_or(defaults.show_preview),
        language: file
            .string(APPEARANCE, "language")
            .map_or(defaults.language, |key| Language::from_key(&key)),
        sidebar_width: file
            .integer(WINDOW, "sidebar-width")
            .unwrap_or(defaults.sidebar_width),
        picker_width: file
            .integer(WINDOW, "picker-width")
            .unwrap_or(defaults.picker_width),
        picker_panel: file
            .boolean(WINDOW, "picker-panel")
            .unwrap_or(defaults.picker_panel),
        records_video: file
            .boolean(WINDOW, "records-video")
            .unwrap_or(defaults.records_video),
        music_rate: file
            .integer(PLAYER, "music-rate")
            .unwrap_or(defaults.music_rate),
        voice_rate: file
            .integer(PLAYER, "voice-rate")
            .unwrap_or(defaults.voice_rate),
        video_rate: file
            .integer(PLAYER, "video-rate")
            .unwrap_or(defaults.video_rate),
        volume: file.integer(PLAYER, "volume").unwrap_or(defaults.volume),
        autoplay_gifs: file
            .boolean(DATA, "autoplay-gifs")
            .unwrap_or(defaults.autoplay_gifs),
        autoplay_videos: file
            .boolean(DATA, "autoplay-videos")
            .unwrap_or(defaults.autoplay_videos),
        auto_download: load_auto_download(&file),
        translate_to: file
            .string(DATA, "translate-to")
            .map_or(defaults.translate_to, |code| code.to_string()),
        kept_languages: file
            .string(DATA, "kept-languages")
            .ok()
            .map(|codes| listed(&codes).map(str::to_owned).collect()),
        translated_chats: file
            .string(DATA, "translated-chats")
            .map_or(defaults.translated_chats, |ids| {
                listed(&ids).filter_map(|id| id.parse().ok()).collect()
            }),
    }
}

/// Loads, changes and saves the preferences; returns the stored result.
pub fn update(change: impl FnOnce(&mut Preferences)) -> Preferences {
    let mut preferences = load();
    change(&mut preferences);
    save(&preferences);
    preferences
}

pub fn save(preferences: &Preferences) {
    let file = KeyFile::new();
    file.set_string(APPEARANCE, "theme", preferences.theme.key());
    file.set_string(APPEARANCE, "accent", preferences.accent.key());
    file.set_boolean(APPEARANCE, "wallpaper", preferences.wallpaper);
    file.set_boolean(APPEARANCE, "bubbles", preferences.bubbles);
    file.set_boolean(NOTIFICATIONS, "show", preferences.show_notifications);
    file.set_boolean(NOTIFICATIONS, "preview", preferences.show_preview);
    file.set_string(APPEARANCE, "language", preferences.language.key());
    file.set_integer(WINDOW, "sidebar-width", preferences.sidebar_width);
    file.set_integer(WINDOW, "picker-width", preferences.picker_width);
    file.set_boolean(WINDOW, "picker-panel", preferences.picker_panel);
    file.set_boolean(WINDOW, "records-video", preferences.records_video);
    file.set_integer(PLAYER, "music-rate", preferences.music_rate);
    file.set_integer(PLAYER, "voice-rate", preferences.voice_rate);
    file.set_integer(PLAYER, "video-rate", preferences.video_rate);
    file.set_integer(PLAYER, "volume", preferences.volume);
    file.set_boolean(DATA, "autoplay-gifs", preferences.autoplay_gifs);
    file.set_boolean(DATA, "autoplay-videos", preferences.autoplay_videos);
    file.set_boolean(DATA, "auto-download", preferences.auto_download.is_on);
    for (key, rules) in DOWNLOAD_KEYS.iter().zip(&preferences.auto_download.rules) {
        file.set_string(DATA, key, &auto_download::to_text(rules));
    }
    file.set_string(DATA, "translate-to", &preferences.translate_to);
    if let Some(kept) = &preferences.kept_languages {
        file.set_string(DATA, "kept-languages", &kept.join(","));
    }
    let chats: Vec<String> = preferences
        .translated_chats
        .iter()
        .map(i64::to_string)
        .collect();
    file.set_string(DATA, "translated-chats", &chats.join(","));
    let _ = file.save_to_file(path());
}
