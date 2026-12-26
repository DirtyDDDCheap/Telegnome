//! The emoji that stands beside the user's own name.

use gettextrs::gettext;
use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use tdlib_rs::enums::EmojiStatusType;
use tdlib_rs::functions;
use tdlib_rs::types::{EmojiStatus, EmojiStatusTypeCustomEmoji};

use super::EMOJI;
use super::board::{Board, Icon, Item, SCROLLBAR, Section};
use super::load;
use crate::components::custom_emoji;
use crate::libs::tdlib::client_id;

const HEIGHT: i32 = 340;

pub fn popover(on_error: impl Fn(String) + Clone + 'static) -> gtk::Popover {
    let popover = gtk::Popover::builder().css_classes(["picker"]).build();
    let set = {
        let weak = popover.downgrade();
        move |id: Option<i64>| {
            if let Some(popover) = weak.upgrade() {
                popover.popdown();
            }
            let on_error = on_error.clone();
            glib::spawn_future_local(async move {
                if let Err(error) = functions::set_emoji_status(id.map(status), client_id()).await {
                    on_error(error.message);
                }
            });
        }
    };

    let pick = set.clone();
    let board = Board::new(
        EMOJI,
        &gettext("No Emoji Found"),
        move |item, _| {
            let id = match item {
                Item::Custom(id) => Some(*id),
                Item::Sticker(sticker) => custom_emoji::id_of(sticker),
                _ => None,
            };
            if id.is_some() {
                pick(id);
            }
        },
        |_, _| {},
    );
    board
        .root
        .set_size_request(EMOJI.cell * EMOJI.columns as i32 + SCROLLBAR, HEIGHT);
    let remove = gtk::Button::builder()
        .label(gettext("Remove Status"))
        .css_classes(["flat"])
        .build();
    remove.connect_clicked(move |_| set(None));
    let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
    content.append(&board.root);
    content.append(&remove);
    popover.set_child(Some(&content));

    popover.connect_map(move |_| {
        let board = board.clone();
        glib::spawn_future_local(async move {
            let ids = load::statuses().await;
            let suggested = Section {
                id: 0,
                title: gettext("Emoji Status"),
                icon: Icon::Named("ggram-star-symbolic"),
                count: ids.len(),
                items: ids.into_iter().map(Item::Custom).collect(),
            };
            let sets = load::installed_emoji().await;
            board.set([suggested].into_iter().chain(sets).collect());
        });
    });
    popover
}

/// Stays until it is changed.
fn status(custom_emoji_id: i64) -> EmojiStatus {
    EmojiStatus {
        r#type: EmojiStatusType::CustomEmoji(EmojiStatusTypeCustomEmoji { custom_emoji_id }),
        expiration_date: 0,
    }
}
