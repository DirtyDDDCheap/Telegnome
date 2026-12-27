//! A sticker set in a list: its picture, name and size.

use gettextrs::ngettext;
use relm4::adw::prelude::*;
use relm4::{Sender, adw, gtk};
use tdlib_rs::enums::StickerType;
use tdlib_rs::types::StickerSetInfo;

use super::SettingsMsg;
use crate::components::custom_emoji;
use crate::components::sticker_view::StickerView;
use crate::features::media::{self, Media};
use crate::features::picker::set_dialog;

const SIDE: i32 = 36;

/// A click opens the set.
pub fn row(set: &StickerSetInfo, toast: &Sender<SettingsMsg>) -> adw::ActionRow {
    let count = if set.sticker_type == StickerType::CustomEmoji {
        ngettext("{count} emoji", "{count} emoji", set.size as u32)
    } else {
        ngettext("{count} sticker", "{count} stickers", set.size as u32)
    };
    let row = adw::ActionRow::builder()
        .title(&set.title)
        .use_markup(false)
        .subtitle(count.replace("{count}", &set.size.to_string()))
        .title_lines(1)
        .activatable(true)
        .build();
    let place = gtk::Box::builder()
        .width_request(SIDE)
        .height_request(SIDE)
        .valign(gtk::Align::Center)
        .hexpand(false)
        .build();
    if let Some(cover) = set.covers.first() {
        let picture = StickerView::new();
        if custom_emoji::takes_text_color(cover) {
            picture.root.add_css_class("text-colored");
        }
        // A list may have hundreds: none of them moves.
        let media = Media {
            motion: None,
            ..media::sticker_media(cover, SIDE)
        };
        picture.show(&media, media.size);
        picture.root.set_hexpand(true);
        place.append(&picture.root);
        // The picture's downloads go with the row.
        row.connect_destroy(move |_| picture.clear());
    }
    row.add_prefix(&place);
    let (set_id, toast) = (set.id, toast.clone());
    row.connect_activated(move |row| {
        let toast = toast.clone();
        set_dialog::present(
            row,
            set_id,
            None,
            std::rc::Rc::new(move |error| toast.emit(SettingsMsg::Toast(error))),
        );
    });
    row
}
