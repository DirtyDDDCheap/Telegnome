//! The mark that says what became of a message the user sent. An icon and not a character:
//! few fonts have ✓, and two of them side by side stand as far apart as the font wants.

use gettextrs::gettext;
use relm4::gtk;
use relm4::gtk::prelude::*;

use crate::modules::message_body::Receipt;

const SIZE: i32 = 16;

pub fn image() -> gtk::Image {
    gtk::Image::builder()
        .pixel_size(SIZE)
        .visible(false)
        .build()
}

pub fn show(image: &gtk::Image, receipt: Receipt) {
    let (icon, label) = match receipt {
        Receipt::None => (None, String::new()),
        Receipt::Pending => (Some("ggram-clock-symbolic"), gettext("Sending")),
        Receipt::Sent => (Some("ggram-check-symbolic"), gettext("Sent")),
        Receipt::Read => (Some("ggram-double-check-symbolic"), gettext("Seen")),
        Receipt::Failed => (Some("ggram-error-symbolic"), gettext("Not sent")),
    };
    image.set_icon_name(icon);
    image.set_visible(icon.is_some());
    image.update_property(&[gtk::accessible::Property::Label(&label)]);
}
