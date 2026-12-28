//! Every effect that a message can be sent with.

use std::cell::RefCell;
use std::future::Future;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use tdlib_rs::enums::MessageEffectType;

use super::EMOJI;
use super::board::{Board, Icon, Item, Section};
use crate::features::message_effect::SharedEffect;
use crate::features::message_effect::chooser::Effects;

const HEIGHT: i32 = 300;

/// Asks for the `effects` when it is opened.
pub fn popover(
    effects: impl Future<Output = Effects> + 'static,
    on_pick: impl Fn(SharedEffect) + 'static,
) -> gtk::Popover {
    let popover = gtk::Popover::builder().css_classes(["picker"]).build();
    let shown = Rc::new(RefCell::new(Effects::default()));
    let (weak, known) = (popover.downgrade(), shown.clone());
    let board = Board::new(
        EMOJI,
        &gettext("No Effects"),
        move |item, _| {
            let effect = effect_of(&known.borrow(), item);
            if let (Some(effect), Some(popover)) = (effect, weak.upgrade()) {
                popover.popdown();
                on_pick(effect);
            }
        },
        |_, _, _| {},
    );
    board.hide_strip();
    let width = EMOJI.cell * EMOJI.columns as i32;
    board.root.set_size_request(width, HEIGHT);
    popover.set_child(Some(&board.root));

    let effects = RefCell::new(Some(effects));
    popover.connect_map(move |_| {
        let Some(effects) = effects.take() else {
            return;
        };
        let (board, shown) = (board.clone(), shown.clone());
        glib::spawn_future_local(async move {
            let effects = effects.await;
            board.set(sections(&effects));
            shown.replace(effects);
        });
    });
    popover
}

fn sections(effects: &Effects) -> Vec<Section> {
    let reactions = effects
        .reactions
        .iter()
        .map(|effect| Item::Emoji(effect.emoji.clone(), None));
    let stickers = effects.stickers.iter().filter_map(|effect| {
        let MessageEffectType::PremiumSticker(it) = &effect.r#type else {
            return None;
        };
        Some(Item::sticker(it.sticker.clone()))
    });
    let section = |id, title: String, items: Vec<Item>| Section {
        id,
        title,
        icon: Icon::Named("ggram-emoji-symbolic"),
        count: items.len(),
        items,
    };
    [
        section(0, gettext("Message Effects"), reactions.collect()),
        section(1, gettext("Stickers"), stickers.collect()),
    ]
    .into_iter()
    .filter(|section| section.count > 0)
    .collect()
}

fn effect_of(effects: &Effects, item: &Item) -> Option<SharedEffect> {
    let found = match item {
        Item::Emoji(text, _) => effects
            .reactions
            .iter()
            .find(|effect| effect.emoji == *text),
        Item::Sticker(sticker) => effects.stickers.iter().find(|effect| {
            matches!(&effect.r#type, MessageEffectType::PremiumSticker(it) if it.sticker.id == sticker.id)
        }),
        Item::Custom(_) | Item::Gif(_) => None,
    };
    found.cloned()
}
