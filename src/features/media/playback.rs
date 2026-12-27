use gettextrs::gettext;
use relm4::gtk::{self, gio, prelude::*};

use crate::components::widgets::confirm;

const RISKY_EXTENSIONS: [&str; 40] = [
    "desktop",
    "sh",
    "bash",
    "zsh",
    "fish",
    "csh",
    "run",
    "bin",
    "appimage",
    "flatpak",
    "flatpakref",
    "flatpakrepo",
    "snap",
    "deb",
    "rpm",
    "jar",
    "py",
    "pyc",
    "pyw",
    "pyz",
    "pyzw",
    "pl",
    "rb",
    "php",
    "js",
    "mjs",
    "vbs",
    "ps1",
    "exe",
    "msi",
    "bat",
    "cmd",
    "com",
    "scr",
    "lnk",
    "apk",
    "html",
    "htm",
    "xhtml",
    "command",
];

/// Files that can run programs (no extension, or a script, installer or web page) ask first.
pub fn open_file(parent: &impl IsA<gtk::Widget>, path: &str) {
    let window = parent.root().and_downcast::<gtk::Window>();
    let file = gio::File::for_path(path);
    let launch = move || {
        gtk::FileLauncher::new(Some(&file)).launch(window.as_ref(), gio::Cancellable::NONE, |_| {});
    };
    let path = std::path::Path::new(path);
    let is_risky = path.extension().is_none_or(|extension| {
        RISKY_EXTENSIONS.contains(&extension.to_string_lossy().to_lowercase().as_str())
    });
    if !is_risky {
        return launch();
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let body = gettext(
        "“{name}” can run programs on this computer. Open it only if you trust the sender.",
    )
    .replace("{name}", &name);
    confirm(
        parent,
        &gettext("Open This File?"),
        &body,
        &gettext("_Open"),
        launch,
    );
}
