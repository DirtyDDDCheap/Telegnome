//! Games and invoices of bots inside a bubble: a picture, a name and what it is about. What to
//! do with them are the buttons below the message.

use gettextrs::gettext;
use relm4::gtk;
use relm4::gtk::prelude::*;
use tdlib_rs::enums::MessageContent;
use tdlib_rs::types::{FormattedText, MessageInvoice, Photo};

use super::card::label;
use crate::components::links;
use crate::features::media::{self, Media};
use crate::libs::format::{STARS, format_price};
use crate::modules::{markup, message_body};

/// No wider than the picture.
const TEXT_CHARS: i32 = 32;
/// As in Telegram for macOS.
const MAX_PICTURE_HEIGHT: i32 = 200;

#[derive(Clone)]
pub struct Offer {
    photo: Option<Photo>,
    title: String,
    /// What it costs.
    price: Option<String>,
    text: FormattedText,
    /// What the bot calls its game.
    pub game: Option<String>,
}

impl Offer {
    pub fn of(content: &MessageContent) -> Option<Self> {
        match content {
            MessageContent::MessageGame(m) => {
                let game = &m.game;
                let text = if game.text.text.is_empty() {
                    message_body::plain(game.description.clone())
                } else {
                    game.text.clone()
                };
                Some(Self {
                    photo: Some(game.photo.clone()),
                    title: game.title.clone(),
                    price: None,
                    text,
                    game: Some(game.short_name.clone()),
                })
            }
            MessageContent::MessageInvoice(m) => Some(Self {
                photo: m.product_info.photo.clone(),
                title: m.product_info.title.clone(),
                price: price_line(m),
                text: m.product_info.description.clone(),
                game: None,
            }),
            _ => None,
        }
    }
}

/// "$12.50 INVOICE", and "RECEIPT" once it is paid.
fn price_line(invoice: &MessageInvoice) -> Option<String> {
    let mut line = if invoice.receipt_message_id != 0 {
        gettext("RECEIPT")
    } else if invoice.currency == STARS {
        return None;
    } else {
        let price = format_price(invoice.total_amount, &invoice.currency);
        format!("{price} {}", gettext("INVOICE"))
    };
    if invoice.is_test {
        line.push_str(" (Test)");
    }
    Some(line)
}

pub fn fill(root: &gtk::Box, offer: &Offer, width: i32) {
    let label = |text: &str, classes: &[&str]| {
        let label = label(text, classes);
        label.set_max_width_chars(TEXT_CHARS);
        label
    };
    if let Some(media) = offer.photo.as_ref().and_then(media::photo_media) {
        root.append(&picture(&media, width));
    }
    root.append(&label(&offer.title, &["heading"]));
    if let Some(price) = &offer.price {
        root.append(&label(price, &["caption-heading", "numeric"]));
    }
    if !offer.text.text.is_empty() {
        let text = label("", &[]);
        text.set_markup(&markup::formatted(&offer.text));
        text.connect_activate_link(|text, uri| {
            links::open(text, uri);
            gtk::glib::Propagation::Stop
        });
        root.append(&text);
    }
}

fn picture(media: &Media, width: i32) -> gtk::Picture {
    let (across, down) = media.natural;
    let height = width * down.max(1) / across.max(1);
    let size = (width, height.clamp(1, MAX_PICTURE_HEIGHT));
    let picture = gtk::Picture::builder()
        .can_shrink(false)
        .content_fit(gtk::ContentFit::Cover)
        .css_classes(["map-snapshot"])
        .overflow(gtk::Overflow::Hidden)
        .paintable(&media::placeholder(size))
        .build();
    let Some(image) = media.image.clone() else {
        return picture;
    };
    let ready = media::texture(&image, size, &picture, {
        let (picture, image) = (picture.downgrade(), image.clone());
        move || {
            if let Some(picture) = picture.upgrade() {
                picture.set_paintable(media::ready_texture(&image, size).as_ref());
            }
        }
    });
    if ready.is_some() {
        picture.set_paintable(ready.as_ref());
    }
    picture
}
