//! Which bots may know where the user is. Each asks once, when the user first asks it something.

use std::cell::Cell;
use std::path::PathBuf;

use gettextrs::gettext;
use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk::{self, glib};

use crate::libs::paths::account_file;

const GROUP: &str = "location";

fn path() -> PathBuf {
    account_file("bots.ini")
}

fn load() -> glib::KeyFile {
    let file = glib::KeyFile::new();
    // There is none before the first answer.
    let _ = file.load_from_file(path(), glib::KeyFileFlags::NONE);
    file
}

/// `None` before the user was asked.
pub fn of(bot_id: i64) -> Option<bool> {
    load().boolean(GROUP, &bot_id.to_string()).ok()
}

pub fn set(bot_id: i64, is_allowed: bool) {
    let file = load();
    file.set_boolean(GROUP, &bot_id.to_string(), is_allowed);
    if let Err(error) = file.save_to_file(path()) {
        glib::g_warning!("ggram", "Can't save what a bot may know: {error}");
    }
}

pub fn forget_all() {
    let _ = std::fs::remove_file(path());
}

/// Closing the question is a no for now: the bot asks again another time.
pub fn ask(
    parent: &impl IsA<gtk::Widget>,
    bot_id: i64,
    name: &str,
    on_answer: impl Fn(bool) + 'static,
) {
    let body = gettext("{name} would like to know your location each time you ask it something, for example to find places near you. You can change this in its profile.")
        .replace("{name}", name);
    let dialog = adw::AlertDialog::new(Some(&gettext("Share Your Location?")), Some(&body));
    dialog.add_responses(&[
        ("later", &gettext("_Not Now")),
        ("deny", &gettext("_Don't Allow")),
        ("allow", &gettext("_Allow")),
    ]);
    dialog.set_response_appearance("allow", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("later"));
    dialog.set_close_response("later");
    let is_answered = Cell::new(false);
    dialog.connect_response(None, move |_, response| {
        if is_answered.replace(true) {
            return;
        }
        if response != "later" {
            set(bot_id, response == "allow");
        }
        on_answer(response == "allow");
    });
    dialog.present(Some(parent));
}
