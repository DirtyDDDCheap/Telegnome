//! Which stickers are the user's favorites, for menus that open at once.

use std::cell::RefCell;
use std::collections::HashSet;

use tdlib_rs::functions;
use tdlib_rs::types::{Error, File};

use super::{input, load};
use crate::libs::tdlib::client_id;

thread_local! {
    static IDS: RefCell<HashSet<i32>> = RefCell::default();
}

/// The files of all favorite stickers.
pub fn set(ids: impl IntoIterator<Item = i32>) {
    IDS.set(ids.into_iter().collect());
}

/// Of the account that is shown. Later changes come as updates.
pub async fn fetch() {
    set(load::favorites().await.iter().map(|it| it.sticker.id));
}

pub fn contains(file: &File) -> bool {
    IDS.with_borrow(|ids| ids.contains(&file.id))
}

/// Adds the sticker, or removes it if it is one. Gives whether it is one now.
pub async fn toggle(file: File) -> Result<bool, Error> {
    let (file, is_favorite) = (input(&file), contains(&file));
    if is_favorite {
        functions::remove_favorite_sticker(file, client_id()).await?;
    } else {
        functions::add_favorite_sticker(file, client_id()).await?;
    }
    Ok(!is_favorite)
}
