//! `tg:` links from other apps: GNOME starts the app with them, or hands them to the one that
//! runs already.

use relm4::gtk::gio::ApplicationFlags;
use relm4::gtk::prelude::*;

use crate::components::links;

/// Has to run before the app does.
pub fn accept() {
    let app = relm4::main_application();
    app.set_flags(app.flags() | ApplicationFlags::HANDLES_OPEN);
    app.connect_open(|app, files, _| {
        app.activate();
        for uri in files.iter().map(|file| plain(&file.uri())) {
            if links::is_telegram(&uri) {
                let uri = uri.to_variant();
                // Only the main window has the action.
                app.windows().iter().any(|window| {
                    window
                        .activate_action(links::TELEGRAM_ACTION, Some(&uri))
                        .is_ok()
                });
            }
        }
    });
}

/// GIO writes `tg://resolve?domain=a` as `tg://resolve/?domain=a`, and `tg:resolve` as
/// `tg:///resolve`.
fn plain(uri: &str) -> String {
    match uri.strip_prefix("tg:") {
        Some(rest) => {
            let rest = rest.trim_start_matches('/').replacen("/?", "?", 1);
            format!("tg://{}", rest.trim_end_matches('/'))
        }
        None => uri.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_as_they_were_written() {
        for (uri, expected) in [
            (
                "tg://resolve/?domain=durov&post=12",
                "tg://resolve?domain=durov&post=12",
            ),
            ("tg:///resolve?domain=durov", "tg://resolve?domain=durov"),
            ("tg://user/?id=42", "tg://user?id=42"),
            ("tg://settings/", "tg://settings"),
            ("https://t.me/+Ab_-c", "https://t.me/+Ab_-c"),
        ] {
            assert_eq!(plain(uri), expected);
        }
    }
}
