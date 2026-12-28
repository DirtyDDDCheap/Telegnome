//! A saved GIF with a caption, before it is sent.

use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::glib;
use relm4::{adw, gtk};
use tdlib_rs::types::{Animation, FormattedText};

use super::caption::Caption;
use super::send_menu::{self, Ways};
use crate::components::sticker_view::StickerView;
use crate::components::widgets::{ask_before_closing, icon_button, refit};
use crate::features::media;
use crate::features::message_effect::chooser::Offer;
use crate::modules::delivery::Delivery;

const WIDTH: i32 = 480;
const MAX_HEIGHT: i32 = 420;
const MARGIN: i32 = 16;

/// Enter sends it.
pub fn present(
    parent: &impl IsA<gtk::Widget>,
    gif: Animation,
    ways: Option<Ways>,
    on_send: impl Fn(&Animation, FormattedText, Delivery) + 'static,
) {
    let send = icon_button("ggram-send-symbolic", &gettext("Send"));
    send.add_css_class("circular");
    send.add_css_class("send-button");
    let enter = send.downgrade();
    let caption = Rc::new(Caption::new(move || {
        if let Some(send) = enter.upgrade() {
            send.emit_clicked();
        }
    }));
    let header = adw::HeaderBar::new();
    header.pack_end(&send);

    let view = StickerView::new();
    view.root.add_css_class("gif-to-send");
    view.root.set_overflow(gtk::Overflow::Hidden);
    let size = fitted((gif.width, gif.height));
    view.show(&media::animation_media(&gif), size);
    // On its own a picture asks for the height that it would have at the window's full width.
    let place = gtk::Overlay::builder()
        .width_request(size.0)
        .height_request(size.1)
        .halign(gtk::Align::Center)
        .build();
    place.add_overlay(&view.root);

    let group = adw::PreferencesGroup::new();
    group.add(&caption.row);
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .margin_top(MARGIN)
        .margin_bottom(MARGIN)
        .margin_start(MARGIN)
        .margin_end(MARGIN)
        .build();
    content.append(&place);
    content.append(&group);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&content));
    let dialog = adw::Dialog::builder()
        .title(gettext("Send GIF"))
        .content_width(WIDTH)
        .child(&toolbar)
        .default_widget(&send)
        .focus_widget(&caption.view)
        .build();
    caption.take_typing_of(&dialog);
    // The view holds the GIF's downloads; it goes with the window.
    dialog.connect_closed(move |_| view.clear());

    // The caption grows with its lines, and has its height only once it is laid out.
    let growing = dialog.downgrade();
    let fit = move || {
        let growing = growing.clone();
        glib::idle_add_local_full(glib::Priority::LOW, move || {
            if let Some(dialog) = growing.upgrade() {
                refit(&dialog);
            }
            glib::ControlFlow::Break
        });
    };
    let fitting = fit.clone();
    caption.view.connect_map(move |_| fitting());
    caption.text.buffer.connect_changed(move |_| fit());

    let (written, closing) = (Rc::downgrade(&caption), dialog.downgrade());
    let on_send = Rc::new(move |delivery| {
        if let (Some(caption), Some(dialog)) = (written.upgrade(), closing.upgrade()) {
            on_send(&gif, caption.text.get(), delivery);
            dialog.force_close();
        }
    });
    let effects = Offer::new(|_| {});
    let deliver = on_send.clone();
    send_menu::install(&send, effects, move || ways, move |it| deliver(it));
    send.connect_clicked(move |_| on_send(Delivery::Now));

    ask_before_closing(&dialog, move || {
        let question = || {
            (
                gettext("Discard Caption?"),
                gettext("The GIF won't be sent."),
            )
        };
        (!caption.text.is_empty()).then(question)
    });
    dialog.present(Some(parent));
}

/// As large as the window lets it be.
fn fitted((width, height): (i32, i32)) -> (i32, i32) {
    let (width, height) = (f64::from(width.max(1)), f64::from(height.max(1)));
    let room = f64::from(WIDTH - 2 * MARGIN);
    let scale = (room / width).min(f64::from(MAX_HEIGHT) / height);
    ((width * scale) as i32, (height * scale) as i32)
}
