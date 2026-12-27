//! The sound of a notification.

use std::cell::RefCell;
use std::path::PathBuf;

use relm4::gtk::gio::prelude::*;
use relm4::gtk::{gio, glib};
use tdlib_rs::enums::NotificationSound;
use tdlib_rs::functions;

use crate::features::media::downloads::download_now;
use crate::libs::sound::{Event, Pictures, Sound};
use crate::libs::tdlib::{call, client_id};
use crate::modules::store::DEFAULT_SOUND;

const NO_SOUND: i64 = 0;
/// From the sound theme that every desktop has.
const DEFAULT_FILE: &str = "sounds/freedesktop/stereo/message-new-instant.oga";

thread_local! {
    static PLAYING: RefCell<Option<Sound>> = const { RefCell::new(None) };
}

/// For a message that just came: silent while the desktop wants no notifications, and while
/// another one still sounds.
pub fn ring(sound_id: i64) {
    if !are_banners_off() && PLAYING.with_borrow(Option::is_none) {
        play(sound_id);
    }
}

/// `sound_id` is Telegram's.
pub fn play(sound_id: i64) {
    PLAYING.take();
    match sound_id {
        NO_SOUND => {}
        DEFAULT_SOUND => {
            if let Some(path) = default_file() {
                start(path);
            }
        }
        _ => {
            relm4::spawn_local(async move {
                if let Some(path) = file_of(sound_id).await.or_else(default_file) {
                    start(path);
                }
            });
        }
    }
}

fn default_file() -> Option<PathBuf> {
    let folders = glib::system_data_dirs().into_iter();
    let mut files = folders.map(|folder| folder.join(DEFAULT_FILE));
    files.find(|file| file.exists())
}

async fn file_of(sound_id: i64) -> Option<PathBuf> {
    let found = call(functions::get_saved_notification_sound(
        sound_id,
        client_id(),
    ))
    .await;
    let Ok(NotificationSound::NotificationSound(found)) = found else {
        return None;
    };
    download_now(found.sound.id).await.map(PathBuf::from)
}

fn start(path: PathBuf) {
    let on_event = |event| {
        if matches!(event, Event::Ended | Event::Failed) {
            // Not from inside its own event.
            glib::idle_add_local_once(|| drop(PLAYING.take()));
        }
    };
    if let Some(sound) = Sound::open(&path, 1.0, Pictures::None, on_event) {
        sound.set_playing(true);
        PLAYING.replace(Some(sound));
    }
}

/// GNOME's Do Not Disturb.
fn are_banners_off() -> bool {
    const SCHEMA: &str = "org.gnome.desktop.notifications";
    let source = gio::SettingsSchemaSource::default();
    let has_schema = source.is_some_and(|source| source.lookup(SCHEMA, true).is_some());
    has_schema && !gio::Settings::new(SCHEMA).boolean("show-banners")
}
