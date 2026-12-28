//! The main window opens as large as the user left it. Wayland doesn't let a program choose the
//! place, only the size.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk::glib;

use crate::modules::preferences;

const SETTLES: Duration = Duration::from_millis(400);

pub fn install(window: &adw::ApplicationWindow) {
    let stored = preferences::load();
    let (width, height) = stored.window_size;
    window.set_default_size(width, height);
    if stored.is_maximized {
        window.maximize();
    }

    // The default size of GTK leaves out windows that were tiled, so the surface is asked.
    window.connect_realize(|window| {
        let Some(surface) = window.surface() else {
            return;
        };
        let is_waiting = Rc::new(Cell::new(false));
        let window = window.downgrade();
        surface.connect_layout(move |_, _, _| {
            if is_waiting.replace(true) {
                return;
            }
            let (is_waiting, window) = (is_waiting.clone(), window.clone());
            glib::timeout_add_local_once(SETTLES, move || {
                is_waiting.set(false);
                if let Some(window) = window.upgrade() {
                    remember(&window);
                }
            });
        });
    });
}

fn remember(window: &adw::ApplicationWindow) {
    if !window.is_mapped() || window.is_fullscreen() {
        return;
    }
    let stored = preferences::load();
    let is_maximized = window.is_maximized();
    // What it goes back to once it isn't maximized any more.
    let size = if is_maximized {
        stored.window_size
    } else {
        (window.width(), window.height())
    };
    if (size, is_maximized) != (stored.window_size, stored.is_maximized) {
        preferences::update(|stored| {
            stored.window_size = size;
            stored.is_maximized = is_maximized;
        });
    }
}
