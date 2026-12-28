use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use gettextrs::gettext;
use relm4::gtk::glib::{self, KeyFile, KeyFileFlags};

use crate::libs::paths::data_file;
use crate::modules::auto_download::{self, AutoDownload};
use crate::modules::language_pack;
use crate::modules::power::PowerSaving;
use crate::modules::shortcuts::Changed;

const APPEARANCE: &str = "appearance";
const NOTIFICATIONS: &str = "notifications";
const WINDOW: &str = "window";
const PLAYER: &str = "player";
const DATA: &str = "data";
const INPUT: &str = "input";
const POWER: &str = "power";
const SHORTCUTS: &str = "shortcuts";
const COLOR_THEME_KEYS: [&str; 2] = ["light-colors", "dark-colors"];
pub const TEXT_SIZE: i32 = 15;
const WINDOW_SIZE: (i32, i32) = (1024, 600);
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
    /// `Preferences::own_accent`.
    Own,
}

impl Accent {
    pub const ALL: [Accent; 7] = [
        Accent::Blue,
        Accent::Teal,
        Accent::Purple,
        Accent::Pink,
        Accent::Orange,
        Accent::System,
        Accent::Own,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Accent::Blue => "blue",
            Accent::Teal => "teal",
            Accent::Purple => "purple",
            Accent::Pink => "pink",
            Accent::Orange => "orange",
            Accent::System => "system",
            Accent::Own => "own",
        }
    }

    fn from_key(key: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|accent| accent.key() == key)
            .unwrap_or(Accent::System)
    }
}

/// What one of Telegram's ready-made themes changes, apart from the wallpaper.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColorTheme {
    /// An emoji, as Telegram names them.
    pub name: String,
    pub accent: i32,
    pub bubble: Option<i32>,
}

impl ColorTheme {
    fn from_text(text: &str) -> Option<Self> {
        let mut parts = text.split(',');
        Some(Self {
            name: parts.next().filter(|name| !name.is_empty())?.to_owned(),
            accent: parts.next()?.parse().ok()?,
            bubble: parts.next().and_then(|color| color.parse().ok()),
        })
    }

    fn to_text(&self) -> String {
        let bubble = self.bubble.map(|color| color.to_string());
        let bubble = bubble.unwrap_or_default();
        format!("{},{},{bubble}", self.name, self.accent)
    }
}

/// When the app turns dark by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoNight {
    Off,
    /// From `night_from` until `night_to`.
    Hours,
    /// From sunset until sunrise at `place`.
    Sun,
}

impl AutoNight {
    pub const ALL: [AutoNight; 3] = [AutoNight::Off, AutoNight::Hours, AutoNight::Sun];

    fn key(self) -> &'static str {
        match self {
            AutoNight::Off => "off",
            AutoNight::Hours => "hours",
            AutoNight::Sun => "sun",
        }
    }

    fn from_key(key: &str) -> Self {
        let mut all = Self::ALL.into_iter();
        all.find(|night| night.key() == key)
            .unwrap_or(AutoNight::Off)
    }
}

/// What a double click beside a message does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoubleClick {
    Reply,
    Edit,
    Forward,
    React,
}

impl DoubleClick {
    pub const ALL: [DoubleClick; 4] = [
        DoubleClick::Reply,
        DoubleClick::Edit,
        DoubleClick::Forward,
        DoubleClick::React,
    ];

    fn key(self) -> &'static str {
        match self {
            DoubleClick::Reply => "reply",
            DoubleClick::Edit => "edit",
            DoubleClick::Forward => "forward",
            DoubleClick::React => "react",
        }
    }

    fn from_key(key: &str) -> Self {
        let mut all = Self::ALL.into_iter();
        all.find(|click| click.key() == key)
            .unwrap_or(DoubleClick::Reply)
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

/// What the number of unread chats or messages counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnreadBadge {
    pub is_on: bool,
    pub counts_muted: bool,
    /// Messages, not the chats they are in.
    pub counts_messages: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Preferences {
    pub theme: Theme,
    /// Which dark theme the system's setting and the night turn on.
    pub prefers_black: bool,
    pub auto_night: AutoNight,
    /// Minutes after midnight.
    pub night_from: i32,
    pub night_to: i32,
    /// Latitude and longitude, for the sunset. Never leaves this computer.
    pub place: Option<(f64, f64)>,
    pub accent: Accent,
    pub own_accent: i32,
    /// In place of the accent, for the light and the dark theme.
    pub color_themes: [Option<ColorTheme>; 2],
    /// The text of messages in pixels.
    pub text_size: i32,
    pub big_emoji: bool,
    pub wallpaper: bool,
    /// Off: the chat is a plain list with everybody on the left.
    pub bubbles: bool,
    pub show_notifications: bool,
    pub show_preview: bool,
    /// Also while the window is the active one.
    pub notifies_in_focus: bool,
    /// Also for the accounts that aren't shown.
    pub notifies_all_accounts: bool,
    pub unread_badge: UnreadBadge,
    pub language: Language,
    /// The chat list's width in a window wide enough for two panes.
    /// Of the main window when it isn't maximized.
    pub window_size: (i32, i32),
    pub is_maximized: bool,
    pub sidebar_width: i32,
    pub picker_width: i32,
    /// Only the main menu leads to the archive then.
    pub hides_archive: bool,
    /// Emoji, stickers and GIFs stay open beside the chat.
    pub picker_panel: bool,
    /// The button of the empty message box records video messages and no voice messages.
    pub records_video: bool,
    /// The speeds and the volume of the player, in percent.
    pub music_rate: i32,
    pub voice_rate: i32,
    pub video_rate: i32,
    pub volume: i32,
    pub power_saving: PowerSaving,
    /// Enter then begins a new line.
    pub sends_with_ctrl: bool,
    /// ":)" becomes an emoji while it is typed.
    pub replaces_emoticons: bool,
    /// Lists emoji after ":".
    pub suggests_emoji: bool,
    pub double_click: DoubleClick,
    pub shortcuts: Changed,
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
            prefers_black: false,
            auto_night: AutoNight::Off,
            night_from: 22 * 60,
            night_to: 8 * 60,
            place: None,
            accent: Accent::System,
            own_accent: 0x33_90_ec,
            color_themes: [None, None],
            text_size: TEXT_SIZE,
            big_emoji: true,
            wallpaper: true,
            bubbles: true,
            show_notifications: true,
            show_preview: true,
            notifies_in_focus: false,
            notifies_all_accounts: true,
            unread_badge: UnreadBadge {
                is_on: true,
                counts_muted: true,
                counts_messages: false,
            },
            language: Language::Ukrainian,
            window_size: WINDOW_SIZE,
            is_maximized: false,
            sidebar_width: SIDEBAR_WIDTH,
            picker_width: PICKER_WIDTH,
            picker_panel: false,
            hides_archive: false,
            records_video: false,
            music_rate: 100,
            voice_rate: 100,
            video_rate: 100,
            volume: 100,
            power_saving: PowerSaving::default(),
            sends_with_ctrl: false,
            replaces_emoticons: true,
            suggests_emoji: true,
            double_click: DoubleClick::Reply,
            shortcuts: Changed::new(),
            auto_download: AutoDownload::default(),
            translate_to: String::new(),
            kept_languages: None,
            translated_chats: Vec::new(),
        }
    }
}

/// The code of the language that the app is shown in.
pub fn app_language() -> String {
    if let Some(language) = language_pack::shown_language() {
        return language.to_owned();
    }
    let chosen = load().language.gettext_language();
    let system = || {
        let names = glib::language_names();
        let name = names.first().map_or("en", |name| name.as_str());
        name.split(['_', '.', '@'])
            .next()
            .unwrap_or("en")
            .to_owned()
    };
    chosen.map_or_else(system, str::to_owned)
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

/// In the order of `Motion::ALL`; two of them are older than the page.
const MOTION_KEYS: [(&str, &str); 6] = [
    (POWER, "reaction-effects"),
    (POWER, "emoji"),
    (POWER, "stickers"),
    (DATA, "autoplay-gifs"),
    (DATA, "autoplay-videos"),
    (POWER, "interface"),
];

fn load_power_saving(file: &KeyFile) -> PowerSaving {
    let defaults = PowerSaving::default();
    PowerSaving {
        is_on: file.boolean(POWER, "saving").unwrap_or(defaults.is_on),
        follows_system: file
            .boolean(POWER, "follow-system")
            .unwrap_or(defaults.follows_system),
        moves: MOTION_KEYS.map(|(group, key)| file.boolean(group, key).unwrap_or(true)),
    }
}

fn load_shortcuts(file: &KeyFile) -> Changed {
    let Ok(names) = file.keys(SHORTCUTS) else {
        return Changed::new();
    };
    let names = names.iter().map(|name| name.to_string());
    names
        .filter_map(|name| {
            let keys = file.string(SHORTCUTS, &name).ok()?;
            Some((name, keys.to_string()))
        })
        .collect()
}

fn path() -> PathBuf {
    data_file("preferences.ini")
}

/// What the file holds, read once: some of it is asked for with every update of a chat.
static CURRENT: Mutex<Option<Preferences>> = Mutex::new(None);

pub fn load() -> Preferences {
    let mut current = CURRENT.lock().unwrap_or_else(PoisonError::into_inner);
    current.get_or_insert_with(read).clone()
}

fn read() -> Preferences {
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
        prefers_black: file
            .boolean(APPEARANCE, "prefers-black")
            .unwrap_or(defaults.prefers_black),
        auto_night: file
            .string(APPEARANCE, "auto-night")
            .map_or(defaults.auto_night, |key| AutoNight::from_key(&key)),
        night_from: file
            .integer(APPEARANCE, "night-from")
            .unwrap_or(defaults.night_from),
        night_to: file
            .integer(APPEARANCE, "night-to")
            .unwrap_or(defaults.night_to),
        place: file
            .double(APPEARANCE, "latitude")
            .ok()
            .zip(file.double(APPEARANCE, "longitude").ok()),
        own_accent: file
            .integer(APPEARANCE, "own-accent")
            .unwrap_or(defaults.own_accent),
        color_themes: COLOR_THEME_KEYS.map(|key| {
            let saved = file.string(APPEARANCE, key).ok()?;
            ColorTheme::from_text(&saved)
        }),
        text_size: file
            .integer(APPEARANCE, "text-size")
            .unwrap_or(defaults.text_size)
            .clamp(8, 40),
        big_emoji: file
            .boolean(APPEARANCE, "big-emoji")
            .unwrap_or(defaults.big_emoji),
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
        notifies_in_focus: file
            .boolean(NOTIFICATIONS, "in-focus")
            .unwrap_or(defaults.notifies_in_focus),
        notifies_all_accounts: file
            .boolean(NOTIFICATIONS, "all-accounts")
            .unwrap_or(defaults.notifies_all_accounts),
        unread_badge: UnreadBadge {
            is_on: file
                .boolean(NOTIFICATIONS, "badge")
                .unwrap_or(defaults.unread_badge.is_on),
            counts_muted: file
                .boolean(NOTIFICATIONS, "badge-muted")
                .unwrap_or(defaults.unread_badge.counts_muted),
            counts_messages: file
                .boolean(NOTIFICATIONS, "badge-messages")
                .unwrap_or(defaults.unread_badge.counts_messages),
        },
        language: file
            .string(APPEARANCE, "language")
            .map_or(defaults.language, |key| Language::from_key(&key)),
        window_size: (
            file.integer(WINDOW, "width")
                .unwrap_or(defaults.window_size.0),
            file.integer(WINDOW, "height")
                .unwrap_or(defaults.window_size.1),
        ),
        is_maximized: file
            .boolean(WINDOW, "maximized")
            .unwrap_or(defaults.is_maximized),
        sidebar_width: file
            .integer(WINDOW, "sidebar-width")
            .unwrap_or(defaults.sidebar_width),
        picker_width: file
            .integer(WINDOW, "picker-width")
            .unwrap_or(defaults.picker_width),
        picker_panel: file
            .boolean(WINDOW, "picker-panel")
            .unwrap_or(defaults.picker_panel),
        hides_archive: file
            .boolean(WINDOW, "hides-archive")
            .unwrap_or(defaults.hides_archive),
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
        power_saving: load_power_saving(&file),
        sends_with_ctrl: file
            .boolean(INPUT, "send-with-ctrl")
            .unwrap_or(defaults.sends_with_ctrl),
        replaces_emoticons: file
            .boolean(INPUT, "replace-emoticons")
            .unwrap_or(defaults.replaces_emoticons),
        suggests_emoji: file
            .boolean(INPUT, "suggest-emoji")
            .unwrap_or(defaults.suggests_emoji),
        double_click: file
            .string(INPUT, "double-click")
            .map_or(defaults.double_click, |key| DoubleClick::from_key(&key)),
        shortcuts: load_shortcuts(&file),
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
    file.set_boolean(APPEARANCE, "prefers-black", preferences.prefers_black);
    file.set_string(APPEARANCE, "auto-night", preferences.auto_night.key());
    file.set_integer(APPEARANCE, "night-from", preferences.night_from);
    file.set_integer(APPEARANCE, "night-to", preferences.night_to);
    if let Some((latitude, longitude)) = preferences.place {
        file.set_double(APPEARANCE, "latitude", latitude);
        file.set_double(APPEARANCE, "longitude", longitude);
    }
    file.set_integer(APPEARANCE, "own-accent", preferences.own_accent);
    for (key, theme) in COLOR_THEME_KEYS.iter().zip(&preferences.color_themes) {
        if let Some(theme) = theme {
            file.set_string(APPEARANCE, key, &theme.to_text());
        }
    }
    file.set_integer(APPEARANCE, "text-size", preferences.text_size);
    file.set_boolean(APPEARANCE, "big-emoji", preferences.big_emoji);
    file.set_boolean(APPEARANCE, "wallpaper", preferences.wallpaper);
    file.set_boolean(APPEARANCE, "bubbles", preferences.bubbles);
    file.set_boolean(NOTIFICATIONS, "show", preferences.show_notifications);
    file.set_boolean(NOTIFICATIONS, "preview", preferences.show_preview);
    file.set_boolean(NOTIFICATIONS, "in-focus", preferences.notifies_in_focus);
    file.set_boolean(
        NOTIFICATIONS,
        "all-accounts",
        preferences.notifies_all_accounts,
    );
    let badge = preferences.unread_badge;
    file.set_boolean(NOTIFICATIONS, "badge", badge.is_on);
    file.set_boolean(NOTIFICATIONS, "badge-muted", badge.counts_muted);
    file.set_boolean(NOTIFICATIONS, "badge-messages", badge.counts_messages);
    file.set_string(APPEARANCE, "language", preferences.language.key());
    file.set_integer(WINDOW, "width", preferences.window_size.0);
    file.set_integer(WINDOW, "height", preferences.window_size.1);
    file.set_boolean(WINDOW, "maximized", preferences.is_maximized);
    file.set_integer(WINDOW, "sidebar-width", preferences.sidebar_width);
    file.set_integer(WINDOW, "picker-width", preferences.picker_width);
    file.set_boolean(WINDOW, "picker-panel", preferences.picker_panel);
    file.set_boolean(WINDOW, "hides-archive", preferences.hides_archive);
    file.set_boolean(WINDOW, "records-video", preferences.records_video);
    file.set_integer(PLAYER, "music-rate", preferences.music_rate);
    file.set_integer(PLAYER, "voice-rate", preferences.voice_rate);
    file.set_integer(PLAYER, "video-rate", preferences.video_rate);
    file.set_integer(PLAYER, "volume", preferences.volume);
    let power = preferences.power_saving;
    file.set_boolean(POWER, "saving", power.is_on);
    file.set_boolean(POWER, "follow-system", power.follows_system);
    for ((group, key), moves) in MOTION_KEYS.iter().zip(power.moves) {
        file.set_boolean(group, key, moves);
    }
    file.set_boolean(INPUT, "send-with-ctrl", preferences.sends_with_ctrl);
    file.set_boolean(INPUT, "replace-emoticons", preferences.replaces_emoticons);
    file.set_boolean(INPUT, "suggest-emoji", preferences.suggests_emoji);
    file.set_string(INPUT, "double-click", preferences.double_click.key());
    for (name, keys) in &preferences.shortcuts {
        file.set_string(SHORTCUTS, name, keys);
    }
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
    let mut current = CURRENT.lock().unwrap_or_else(PoisonError::into_inner);
    *current = Some(preferences.clone());
}
