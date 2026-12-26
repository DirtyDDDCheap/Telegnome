//! A sticker set, opened from one of its stickers in a chat: look through it, add it, remove
//! it, or send a sticker of it.

use std::cell::Cell;
use std::rc::Rc;

use gettextrs::{gettext, ngettext};
use relm4::adw::prelude::*;
use relm4::gtk::glib;
use relm4::{adw, gtk};
use tdlib_rs::enums::InputMessageContent;
use tdlib_rs::functions;

use super::board::{Board, Icon, Item, Section, Shape};
use super::{content_of, load};
use crate::libs::tdlib::client_id;

const WIDTH: i32 = 400;
const HEIGHT: i32 = 480;
const SHAPE: Shape = Shape {
    columns: 4,
    cell: 92,
    picture: 80,
    grows: false,
};

pub fn present(
    parent: &impl IsA<gtk::Widget>,
    set_id: i64,
    on_send: impl Fn(InputMessageContent) + 'static,
    on_error: impl Fn(String) + 'static,
) {
    let parent = parent.clone().upcast::<gtk::Widget>();
    glib::spawn_future_local(async move {
        match load::set(set_id).await {
            Ok(set) => show(&parent, set, on_send, on_error),
            Err(error) => on_error(error.to_string()),
        }
    });
}

fn show(
    parent: &gtk::Widget,
    set: tdlib_rs::types::StickerSet,
    on_send: impl Fn(InputMessageContent) + 'static,
    on_error: impl Fn(String) + 'static,
) {
    let count = set.stickers.len();
    let subtitle = ngettext("{count} sticker", "{count} stickers", count as u32)
        .replace("{count}", &count.to_string());
    let header = adw::HeaderBar::builder()
        .title_widget(&adw::WindowTitle::new(&set.title, &subtitle))
        .build();
    let button = gtk::Button::builder()
        .css_classes(["pill"])
        .halign(gtk::Align::Center)
        .margin_top(12)
        .margin_bottom(12)
        .build();
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.add_bottom_bar(&button);
    let dialog = adw::Dialog::builder()
        .title(&set.title)
        .content_width(WIDTH)
        .content_height(HEIGHT)
        .child(&view)
        .build();

    let weak = dialog.downgrade();
    let board = Board::new(
        SHAPE,
        "",
        move |item, _| {
            if let Some(content) = content_of(item) {
                on_send(content);
            }
            if let Some(dialog) = weak.upgrade() {
                dialog.close();
            }
        },
        |_, _| {},
    );
    board.set(vec![Section {
        id: 0,
        title: String::new(),
        icon: Icon::Named("ggram-emoji-symbolic"),
        count,
        items: set.stickers.into_iter().map(Item::sticker).collect(),
    }]);
    board.root.set_halign(gtk::Align::Center);
    view.set_content(Some(&board.root));

    let is_installed = Rc::new(Cell::new(set.is_installed && !set.is_archived));
    show_state(&button, is_installed.get());
    let on_error = Rc::new(on_error);
    button.connect_clicked(move |button| {
        let (button, is_installed) = (button.clone(), is_installed.clone());
        let on_error = on_error.clone();
        button.set_sensitive(false);
        glib::spawn_future_local(async move {
            let install = !is_installed.get();
            match functions::change_sticker_set(set.id, install, false, client_id()).await {
                Ok(()) => is_installed.set(install),
                Err(error) => on_error(error.message),
            }
            show_state(&button, is_installed.get());
            button.set_sensitive(true);
        });
    });
    dialog.present(Some(parent));
}

fn show_state(button: &gtk::Button, is_installed: bool) {
    if is_installed {
        button.set_label(&gettext("Remove Stickers"));
        button.remove_css_class("suggested-action");
    } else {
        button.set_label(&gettext("Add Stickers"));
        button.add_css_class("suggested-action");
    }
}
