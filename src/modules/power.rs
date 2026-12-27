//! What moves by itself, and saving power by letting it rest.

use std::cell::{Cell, RefCell};

use relm4::gtk;
use relm4::gtk::gio;
use relm4::gtk::prelude::*;

use crate::modules::preferences::Preferences;

const GTK_ANIMATIONS: &str = "gtk-enable-animations";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    ReactionEffects,
    Emoji,
    Stickers,
    Gifs,
    Videos,
    Interface,
}

impl Motion {
    pub const ALL: [Motion; 6] = [
        Motion::ReactionEffects,
        Motion::Emoji,
        Motion::Stickers,
        Motion::Gifs,
        Motion::Videos,
        Motion::Interface,
    ];
}

/// What may move, in the order of [`Motion::ALL`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PowerSaving {
    pub is_on: bool,
    /// Also on while the computer's own power saver is.
    pub follows_system: bool,
    pub moves: [bool; Motion::ALL.len()],
}

impl Default for PowerSaving {
    fn default() -> Self {
        Self {
            is_on: false,
            follows_system: true,
            moves: [true; Motion::ALL.len()],
        }
    }
}

impl PowerSaving {
    fn allows(&self, motion: Motion, is_low: bool) -> bool {
        let saves = self.is_on || (self.follows_system && is_low);
        !saves && self.moves[motion as usize]
    }
}

type OnChange = Box<dyn Fn()>;

thread_local! {
    static SETTINGS: Cell<PowerSaving> = Cell::default();
    static IS_LOW: Cell<bool> = const { Cell::new(false) };
    static ON_CHANGE: RefCell<Option<OnChange>> = const { RefCell::new(None) };
}

pub fn allows(motion: Motion) -> bool {
    SETTINGS.get().allows(motion, IS_LOW.get())
}

/// Whether the computer's power saver is why nothing moves.
pub fn is_forced() -> bool {
    let settings = SETTINGS.get();
    !settings.is_on && settings.follows_system && IS_LOW.get()
}

/// `on_change` starts again what has stopped.
pub fn start(preferences: &Preferences, on_change: impl Fn() + 'static) {
    let monitor = gio::PowerProfileMonitor::get_default();
    IS_LOW.set(monitor.is_power_saver_enabled());
    monitor.connect_power_saver_enabled_notify(|monitor| {
        IS_LOW.set(monitor.is_power_saver_enabled());
        refresh();
    });
    SETTINGS.set(preferences.power_saving);
    refresh();
    ON_CHANGE.set(Some(Box::new(on_change)));
}

pub fn apply(preferences: &Preferences) {
    SETTINGS.set(preferences.power_saving);
    refresh();
}

fn refresh() {
    if let Some(settings) = gtk::Settings::default() {
        if allows(Motion::Interface) {
            // Back to what the desktop says.
            settings.reset_property(GTK_ANIMATIONS);
        } else {
            settings.set_gtk_enable_animations(false);
        }
    }
    ON_CHANGE.with_borrow(|on_change| {
        if let Some(on_change) = on_change {
            on_change();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saving_stops_everything() {
        let mut settings = PowerSaving::default();
        settings.moves[Motion::Gifs as usize] = false;
        assert!(settings.allows(Motion::Emoji, false));
        assert!(!settings.allows(Motion::Gifs, false));
        assert!(!settings.allows(Motion::Emoji, true));
        settings.follows_system = false;
        assert!(settings.allows(Motion::Emoji, true));
        settings.is_on = true;
        assert!(!settings.allows(Motion::Emoji, false));
    }
}
