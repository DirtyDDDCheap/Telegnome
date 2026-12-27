//! A link as a code to scan.

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::{adw, gtk};

use super::row::copy;
use crate::features::members::Frame;
use crate::libs::qr;

const SIDE: i32 = 240;

pub(super) fn present(frame: &Frame, link: &str) {
    let Some(parent) = frame.navigation() else {
        return;
    };
    let code = gtk::DrawingArea::builder()
        .content_width(SIDE)
        .content_height(SIDE)
        .build();
    qr::show(&code, link);
    // Scanners want dark ink on a light ground, in a dark window too.
    let plate = gtk::Box::builder()
        .halign(gtk::Align::Center)
        .css_classes(["qr-plate"])
        .build();
    plate.append(&code);
    let info = if frame.group.is_channel {
        gettext("Everyone on Telegram can scan this code to join your channel.")
    } else {
        gettext("Everyone on Telegram can scan this code to join your group.")
    };
    let info = gtk::Label::builder()
        .label(info)
        .css_classes(["dim-label"])
        .wrap(true)
        .justify(gtk::Justification::Center)
        .build();
    let button = gtk::Button::builder()
        .label(gettext("Copy Link"))
        .css_classes(["pill"])
        .halign(gtk::Align::Center)
        .build();
    let (shown, url) = (frame.clone(), link.to_owned());
    let dialog = adw::Dialog::builder()
        .title(gettext("Invite by QR Code"))
        .content_width(340)
        .build();
    let closed = dialog.downgrade();
    button.connect_clicked(move |button| {
        copy(button, &url);
        shown.toast(&gettext("Link copied"));
        if let Some(dialog) = closed.upgrade() {
            dialog.close();
        }
    });

    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(18)
        .margin_top(6)
        .margin_bottom(24)
        .margin_start(24)
        .margin_end(24)
        .build();
    content.append(&plate);
    content.append(&info);
    content.append(&button);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&content));
    dialog.set_child(Some(&view));
    dialog.present(Some(&parent));
}
