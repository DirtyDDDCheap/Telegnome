//! The window opens with its pictures in place: they load while it isn't there yet.

use std::cell::{Cell, RefCell};
use std::time::Duration;

use relm4::gtk::prelude::*;
use relm4::{adw, gtk};

use crate::libs::turns;

/// The window opens after this, whatever is missing.
const LIMIT: Duration = Duration::from_millis(900);
/// The open chat comes a moment after the list of chats.
const CALM: Duration = Duration::from_millis(50);

thread_local! {
    static HELD: RefCell<Option<gtk::glib::WeakRef<adw::ApplicationWindow>>> =
        const { RefCell::new(None) };
    static WAITS_FOR_PICTURES: Cell<bool> = const { Cell::new(false) };
}

/// Shows the window again when the app is started a second time. `RelmApp` would also show it
/// at the first start, so it has to leave that to this.
pub fn follow_starts() {
    relm4::main_application().connect_activate(|app| {
        let is_held = HELD.with_borrow(Option::is_some);
        if let Some(window) = app.active_window().filter(|_| !is_held) {
            window.set_visible(true);
        }
    });
}

pub fn hold(window: &adw::ApplicationWindow) {
    HELD.replace(Some(window.downgrade()));
    gtk::glib::timeout_add_local_once(LIMIT, release);
}

/// The chats are known: only their pictures are missing.
pub fn release_with_pictures() {
    if HELD.with_borrow(Option::is_some) && !WAITS_FOR_PICTURES.replace(true) {
        look_again();
    }
}

fn look_again() {
    let before = turns::decoded();
    gtk::glib::timeout_add_local_once(CALM, move || {
        if turns::decoded() == before && before > 0 && !turns::is_decoding() {
            release();
        } else if HELD.with_borrow(Option::is_some) {
            look_again();
        }
    });
}

pub fn release() {
    if let Some(window) = HELD.take().and_then(|window| window.upgrade()) {
        window.present();
    }
}
