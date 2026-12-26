//! Every reaction that a message takes.

use gettextrs::gettext;
use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

use super::EMOJI;
use super::board::{Board, Icon, Item, Section};
use super::load;
use crate::components::custom_emoji;
use crate::features::reactions::Symbol;

const HEIGHT: i32 = 300;
/// The popover's edges and the scrollbar.
const MARGINS: i32 = 12;

/// `has_sets` adds all of the user's custom emoji.
pub fn popover(
    symbols: Vec<Symbol>,
    has_sets: bool,
    on_pick: impl Fn(&gtk::Popover, Symbol) + 'static,
) -> gtk::Popover {
    let popover = gtk::Popover::builder().css_classes(["picker"]).build();
    let weak = popover.downgrade();
    let board = Board::new(
        EMOJI,
        &gettext("No Reactions"),
        move |item, _| {
            if let (Some(symbol), Some(popover)) = (symbol_of(item), weak.upgrade()) {
                on_pick(&popover, symbol);
            }
        },
        |_, _| {},
    );
    let rows = symbols.len().div_ceil(EMOJI.columns) as i32;
    let height = if has_sets {
        HEIGHT
    } else {
        HEIGHT.min(rows * EMOJI.cell)
    };
    board
        .root
        .set_size_request(EMOJI.cell * EMOJI.columns as i32 + MARGINS, height);
    popover.set_child(Some(&board.root));

    popover.connect_map(move |_| {
        board.set(vec![section(&symbols)]);
        if !has_sets {
            return;
        }
        let (board, first) = (board.clone(), section(&symbols));
        glib::spawn_future_local(async move {
            let sets = load::installed_emoji().await;
            board.set([first].into_iter().chain(sets).collect());
        });
    });
    popover
}

fn section(symbols: &[Symbol]) -> Section {
    let items = symbols.iter().map(|symbol| match symbol {
        Symbol::Emoji(emoji) => Item::Emoji(emoji.clone(), None),
        Symbol::Custom(id) => Item::Custom(*id),
    });
    Section {
        id: 0,
        title: String::new(),
        icon: Icon::Named("ggram-emoji-symbolic"),
        count: symbols.len(),
        items: items.collect(),
    }
}

fn symbol_of(item: &Item) -> Option<Symbol> {
    match item {
        Item::Emoji(text, _) => Some(Symbol::Emoji(text.clone())),
        Item::Custom(id) => Some(Symbol::Custom(*id)),
        Item::Sticker(sticker) => custom_emoji::id_of(sticker).map(Symbol::Custom),
        Item::Gif(_) => None,
    }
}
