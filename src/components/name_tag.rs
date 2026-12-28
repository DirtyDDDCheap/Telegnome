//! What a widget of a long list stands for, for code that finds it later. Not its widget name:
//! that is part of the style, and rows with names of their own share none, so GTK worked out
//! every label and icon of each row that came into view anew.

use std::sync::LazyLock;

use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

static KEY: LazyLock<glib::Quark> = LazyLock::new(|| glib::Quark::from_str("ggram-name-tag"));

pub fn set(widget: &impl IsA<gtk::Widget>, name: String) {
    // SAFETY: only this module uses the key, always with a `String`.
    unsafe { widget.as_ref().set_qdata(*KEY, name) };
}

pub fn get(widget: &impl IsA<gtk::Widget>) -> Option<String> {
    // SAFETY: the value is a `String`, see `set`, and is cloned before anything can replace it.
    unsafe {
        let name = widget.as_ref().qdata::<String>(*KEY)?;
        Some(name.as_ref().clone())
    }
}

/// For rows whose name is an id.
pub fn id(widget: &impl IsA<gtk::Widget>) -> Option<i64> {
    get(widget)?.parse().ok()
}

pub fn is(widget: &impl IsA<gtk::Widget>, name: &str) -> bool {
    // SAFETY: as in `get`.
    unsafe {
        let own = widget.as_ref().qdata::<String>(*KEY);
        own.is_some_and(|own| own.as_ref() == name)
    }
}
