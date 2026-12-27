//! "Save As": copies a photo, video or file out of Telegram's folder.

use std::path::{Path, PathBuf};

use gettextrs::gettext;
use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::{gio, glib};

use super::downloads::{download_now, latest};
use super::{Media, MediaKind};

/// Asks for a place, and downloads the file first where needed. `on_end` gets what to tell the
/// user.
pub fn save_as(
    parent: &impl IsA<gtk::Widget>,
    media: &Media,
    date: i32,
    on_end: impl FnOnce(String) + 'static,
) {
    let window = parent.root().and_downcast::<gtk::Window>();
    let dialog = gtk::FileDialog::builder()
        .title(gettext("Save As"))
        .initial_name(file_name(media, date))
        .build();
    let file_id = media.file.id;
    let known = latest(&media.file).local;
    relm4::spawn_local(async move {
        let Some(to) = dialog.save_future(window.as_ref()).await.ok() else {
            return;
        };
        let Some(to) = to.path() else {
            return on_end(gettext("Files can only be saved on this computer"));
        };
        let from = if known.is_downloading_completed {
            Some(known.path)
        } else {
            download_now(file_id).await
        };
        let is_saved = match from {
            Some(from) => copy(PathBuf::from(from), to.clone()).await,
            None => false,
        };
        let name = to.file_name().unwrap_or_default().to_string_lossy();
        on_end(if is_saved {
            gettext("Saved “{name}”").replace("{name}", &name)
        } else {
            gettext("Could not save “{name}”").replace("{name}", &name)
        });
    });
}

async fn copy(from: PathBuf, to: PathBuf) -> bool {
    let copied = gio::spawn_blocking(move || std::fs::copy(from, to)).await;
    matches!(copied, Ok(Ok(_)))
}

fn file_name(media: &Media, date: i32) -> String {
    let stamp = glib::DateTime::from_unix_local(date.into())
        .and_then(|date| date.format("%Y-%m-%d_%H-%M-%S"))
        .unwrap_or_default();
    match media.kind {
        MediaKind::Photo => format!("photo_{stamp}.jpg"),
        MediaKind::Video | MediaKind::Animation | MediaKind::VideoNote => {
            format!("video_{stamp}.mp4")
        }
        MediaKind::VoiceNote => format!("voice_{stamp}.ogg"),
        MediaKind::Document if !media.title.is_empty() => media.title.clone(),
        _ => {
            let path = latest(&media.file).local.path;
            let extension = Path::new(&path).extension().unwrap_or_default();
            let extension = match extension.to_string_lossy() {
                known if known.is_empty() => "mp3".into(),
                known => known,
            };
            format!("{}.{extension}", media.title.replace('/', "-"))
        }
    }
}
