//! The still map of a message, drawn by Telegram's servers.

use std::cell::RefCell;
use std::collections::HashMap;

use relm4::gtk;
use relm4::gtk::prelude::*;
use tdlib_rs::functions;
use tdlib_rs::types::{File, Location};

use crate::features::media;
use crate::libs::tdlib;
use crate::libs::textures;

const ZOOM: i32 = 15;

type Size = (i32, i32);
type Key = (u64, u64, Size);

thread_local! {
    static FILES: RefCell<HashMap<Key, File>> = RefCell::default();
}

/// Shows the map around `location` once it is there; the picture keeps `size` until then.
pub fn show(picture: &gtk::Picture, location: &Location, size: Size, chat_id: i64) {
    let key = (
        location.latitude.to_bits(),
        location.longitude.to_bits(),
        size,
    );
    if picture.paintable().is_none() {
        picture.set_paintable(Some(&media::placeholder(size)));
    }
    if let Some(file) = FILES.with_borrow(|files| files.get(&key).cloned()) {
        show_file(picture, file, size);
        return;
    }

    let (picture, location) = (picture.downgrade(), location.clone());
    relm4::spawn_local(async move {
        let scale = (textures::pixel_ratio().ceil() as i32).clamp(1, 3);
        let id = tdlib::client_id();
        let map =
            functions::get_map_thumbnail_file(location, ZOOM, size.0, size.1, scale, chat_id, id);
        let Ok(tdlib_rs::enums::File::File(file)) = map.await else {
            return;
        };
        FILES.with_borrow_mut(|files| files.insert(key, file.clone()));
        if let Some(picture) = picture.upgrade() {
            show_file(&picture, file, size);
        }
    });
}

fn show_file(picture: &gtk::Picture, file: File, size: Size) {
    let (later, again) = (picture.downgrade(), file.clone());
    let texture = media::texture(&file, size, picture, move || {
        if let Some(picture) = later.upgrade()
            && let Some(texture) = media::ready_texture(&again, size)
        {
            picture.set_paintable(Some(&texture));
        }
    });
    if let Some(texture) = texture {
        picture.set_paintable(Some(&texture));
    }
}

/// The files belong to an account.
pub fn clear() {
    FILES.take();
}
