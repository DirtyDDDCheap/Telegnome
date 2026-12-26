//! Copied messages keep their formatting: ggram reads it back as it was, other apps get HTML.

use relm4::gtk::prelude::*;
use relm4::gtk::{gdk, glib};
use tdlib_rs::types::FormattedText;

use crate::modules::markup;

pub fn copy(clipboard: &gdk::Clipboard, text: FormattedText) {
    if text.entities.is_empty() {
        clipboard.set_text(&text.text);
        return;
    }
    let plain = gdk::ContentProvider::for_value(&text.text.to_value());
    let html = glib::Bytes::from_owned(markup::html(&text));
    let html = gdk::ContentProvider::for_bytes("text/html", &html);
    let formatted = gdk::ContentProvider::for_value(&glib::BoxedAnyObject::new(text).to_value());
    let content = gdk::ContentProvider::new_union(&[formatted, plain, html]);
    // Fails only once the clipboard is gone.
    let _ = clipboard.set_content(Some(&content));
}

/// The formatted text that ggram itself copied last.
pub fn formatted(clipboard: &gdk::Clipboard) -> Option<FormattedText> {
    let content = clipboard.content()?;
    let value = content.value(glib::BoxedAnyObject::static_type()).ok()?;
    let text = value.get::<glib::BoxedAnyObject>().ok()?;
    let text = text.try_borrow::<FormattedText>().ok()?;
    Some(text.clone())
}
