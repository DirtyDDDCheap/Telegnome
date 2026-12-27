//! What is downloaded and played in the open chat without a click.

use std::cell::Cell;

use tdlib_rs::types::File;

use super::downloads::{is_requested, latest};
use super::{Media, MediaKind};
use crate::libs::animation::Format;
use crate::modules::auto_download::{AutoDownload, Kind, Place};
use crate::modules::preferences::Preferences;

const VOICE_LIMIT: i64 = 1024 * 1024;

#[derive(Clone, Copy)]
struct Settings {
    downloads: AutoDownload,
    plays_gifs: bool,
    plays_videos: bool,
}

thread_local! {
    static SETTINGS: Cell<Option<Settings>> = const { Cell::new(None) };
    static PLACE: Cell<Place> = const { Cell::new(Place::PrivateChats) };
}

/// For the messages shown from now on.
pub fn apply(preferences: &Preferences) {
    SETTINGS.set(Some(Settings {
        downloads: preferences.auto_download,
        plays_gifs: preferences.autoplay_gifs,
        plays_videos: preferences.autoplay_videos,
    }));
}

/// The kind of the chat that is open.
pub fn enter(place: Place) {
    PLACE.set(place);
}

pub fn downloads(media: &Media) -> bool {
    let size = media.file.size.max(media.file.expected_size);
    match media.kind {
        MediaKind::VoiceNote => {
            size <= VOICE_LIMIT && SETTINGS.get().is_none_or(|it| it.downloads.is_on)
        }
        MediaKind::Video | MediaKind::Animation | MediaKind::VideoNote => {
            allows(Kind::Videos, size)
        }
        MediaKind::Document | MediaKind::Audio => allows(Kind::Files, size),
        // The photo in the chat is another size of it than the one to open.
        MediaKind::Photo | MediaKind::Sticker | MediaKind::Embed => false,
    }
}

/// Whether the picture of a photo waits for a click.
pub fn waits(media: &Media) -> bool {
    let Some(image) = media
        .image
        .as_ref()
        .filter(|_| media.kind == MediaKind::Photo)
    else {
        return false;
    };
    let size = image.size.max(image.expected_size);
    !latest(image).local.is_downloading_completed
        && !is_requested(image)
        && !allows(Kind::Photos, size)
}

fn allows(kind: Kind, size: i64) -> bool {
    SETTINGS
        .get()
        .is_none_or(|settings| settings.downloads.allows(PLACE.get(), kind, size))
}

/// What plays in place of the picture, silently and over and over.
pub fn plays(media: &Media, file: &File) -> Option<Format> {
    let is_on = |is_on: fn(&Settings) -> bool| SETTINGS.get().as_ref().is_none_or(is_on);
    let is_welcome = match media.kind {
        MediaKind::Animation => is_on(|settings| settings.plays_gifs),
        MediaKind::Video => is_on(|settings| settings.plays_videos),
        MediaKind::Sticker => return media.motion,
        _ => true,
    };
    let is_here = file.local.is_downloading_completed || downloads(media);
    media.motion.filter(|_| is_welcome && is_here)
}
