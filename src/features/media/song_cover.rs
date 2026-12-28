//! Covers that Telegram doesn't know: many songs have theirs inside the file.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use gstreamer as gst;
use gstreamer::prelude::*;
use relm4::gtk::{gio, glib};
use tdlib_rs::types::{File, LocalFile, RemoteFile};

use super::latest;
use crate::libs::paths;

pub const DIRECTORY: &str = "song-covers";
/// A song that tells nothing for this long has no cover.
const TIMEOUT: gst::ClockTime = gst::ClockTime::from_seconds(5);

thread_local! {
    /// By the song's file id; nothing for a song without a cover.
    static COVERS: RefCell<HashMap<i32, Option<File>>> = RefCell::default();
}

/// The cover inside a song that is downloaded, if it was looked for already. Else looks for it
/// and calls `on_found`, unless there is none.
pub fn find(song: &File, on_found: impl FnOnce(&File) + 'static) -> Option<File> {
    let song = latest(song);
    if !song.local.is_downloading_completed {
        return None;
    }
    if let Some(known) = COVERS.with_borrow(|covers| covers.get(&song.id).cloned()) {
        return known;
    }

    glib::spawn_future_local(async move {
        let (path, name) = (song.local.path.clone(), song.remote.unique_id.clone());
        let saved = gio::spawn_blocking(move || save(Path::new(&path), &name)).await;
        let cover = saved.ok().flatten().map(|path| as_file(song.id, &path));
        COVERS.with_borrow_mut(|covers| covers.insert(song.id, cover.clone()));
        if let Some(cover) = cover {
            on_found(&cover);
        }
    });
    None
}

/// File ids are another account's from now on.
pub fn clear() {
    COVERS.with_borrow_mut(HashMap::clear);
}

/// Everything that shows pictures takes files of TDLib, whose ids are positive.
fn as_file(song_id: i32, path: &Path) -> File {
    File {
        id: -1 - song_id,
        size: 0,
        expected_size: 0,
        local: LocalFile {
            path: path.to_string_lossy().into_owned(),
            can_be_downloaded: false,
            can_be_deleted: false,
            is_downloading_active: false,
            is_downloading_completed: true,
            download_offset: 0,
            downloaded_prefix_size: 0,
            downloaded_size: 0,
        },
        remote: RemoteFile {
            id: String::new(),
            unique_id: String::new(),
            is_uploading_active: false,
            is_uploading_completed: false,
            uploaded_size: 0,
        },
    }
}

fn save(song: &Path, name: &str) -> Option<PathBuf> {
    let path = paths::cache_file(DIRECTORY, name).ok()?;
    if !name.is_empty() && path.exists() {
        return Some(path);
    }
    let image = read(song)?;
    // Two places may look for it at once: neither sees half a file.
    let new = paths::new_cache_file(DIRECTORY, "image").ok()?;
    std::fs::write(&new, image).ok()?;
    if name.is_empty() {
        return Some(new);
    }
    std::fs::rename(new, &path).ok()?;
    Some(path)
}

/// The picture in the tags of a song.
fn read(song: &Path) -> Option<Vec<u8>> {
    gst::init().ok()?;
    let uri = glib::filename_to_uri(song, None).ok()?;
    let player = gst::ElementFactory::make("playbin").build().ok()?;
    for sink in ["audio-sink", "video-sink"] {
        let silent = gst::ElementFactory::make("fakesink").build().ok()?;
        player.set_property(sink, silent);
    }
    player.set_property_from_str("flags", "audio");
    player.set_property("uri", uri.as_str());
    let image = player.bus().and_then(|bus| {
        player.set_state(gst::State::Paused).ok()?;
        let wanted = [
            gst::MessageType::Tag,
            gst::MessageType::AsyncDone,
            gst::MessageType::Error,
        ];
        std::iter::from_fn(|| bus.timed_pop_filtered(TIMEOUT, &wanted))
            .take_while(|message| message.type_() == gst::MessageType::Tag)
            .find_map(|message| match message.view() {
                gst::MessageView::Tag(tag) => image_of(&tag.tags()),
                _ => None,
            })
    });
    let _ = player.set_state(gst::State::Null);
    image
}

fn image_of(tags: &gst::TagList) -> Option<Vec<u8>> {
    let image = tags
        .index::<gst::tags::Image>(0)
        .map(|image| image.get())
        .or_else(|| {
            let small = tags.index::<gst::tags::PreviewImage>(0)?;
            Some(small.get())
        })?;
    let bytes = image.buffer()?.map_readable().ok()?;
    Some(bytes.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An empty ID3 tag but for its picture, then silence as MP3 frames.
    fn song(picture: &[u8]) -> Vec<u8> {
        let mut frame = b"\0image/png\0\x03\0".to_vec();
        frame.extend(picture);
        let mut tag = b"APIC".to_vec();
        tag.extend((frame.len() as u32).to_be_bytes());
        tag.extend([0, 0]);
        tag.extend(frame);
        let size = tag.len() as u32;
        let mut song = b"ID3\x03\0\0".to_vec();
        song.extend([21, 14, 7, 0].map(|shift| (size >> shift & 0x7f) as u8));
        song.extend(tag);
        for _ in 0..40 {
            song.extend([0xff, 0xfb, 0x90, 0xc4]);
            song.resize(song.len() + 413, 0);
        }
        song
    }

    #[test]
    fn finds_the_cover_in_a_song() {
        let picture = b"\x89PNG\r\n\x1a\nnot really a picture";
        let path = std::env::temp_dir().join(format!("ggram-song-{}.mp3", std::process::id()));
        std::fs::write(&path, song(picture)).unwrap();
        let found = read(&path);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(found.as_deref(), Some(&picture[..]));
    }
}
