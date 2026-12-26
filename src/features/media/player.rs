use std::cell::RefCell;

use relm4::gtk::{self, prelude::*};
use tdlib_rs::types::File;

use super::downloads::{latest, notify};
use super::playback::open_stream;

thread_local! {
    static PLAYER: RefCell<Option<(File, gtk::MediaFile)>> = const { RefCell::new(None) };
}

pub fn is_playing(file: &File) -> bool {
    PLAYER.with_borrow(|player| {
        player
            .as_ref()
            .is_some_and(|(playing, stream)| playing.id == file.id && stream.is_playing())
    })
}

/// Plays the local file, or pauses it when it is the one playing. Starting another one
/// stops the first; `parent` hosts the dialog of a failed risky file. Returns the files whose rows
/// need a refresh.
pub fn toggle_play(file: &File, parent: &impl IsA<gtk::Widget>) -> Vec<File> {
    let file = latest(file);
    let mut changed = vec![file.clone()];

    // Not borrowed while a stream starts or stops: it tells the rows at once, and they ask
    // `is_playing`.
    let current = PLAYER.with_borrow(Clone::clone);
    if let Some((playing, stream)) = &current
        && playing.id == file.id
    {
        stream.set_playing(!stream.is_playing());
        return changed;
    }

    if let Some((previous, stream)) = current {
        PLAYER.set(None);
        stream.set_playing(false);
        changed.push(previous);
    }
    let notified = file.clone();
    let failed = file.clone();
    let stream = open_stream(&file.local.path, parent, move || notify(&latest(&failed)));
    // The end of the track pauses it: its row goes back to the play icon.
    stream.connect_playing_notify(move |_| notify(&latest(&notified)));
    PLAYER.set(Some((file, stream.clone())));
    stream.set_playing(true);
    changed
}
