//! The buttons under a bot's message.

use std::cell::RefCell;
use std::rc::Rc;

use relm4::gtk::{self, prelude::*};
use tdlib_rs::enums::{InlineKeyboardButtonType as Kind, ReplyMarkup};
use tdlib_rs::types::InlineKeyboardButton;

use super::style_class;
use crate::components::custom_emoji::{CustomEmoji, SIDE};

/// `(message, row, column)` of the pressed button.
pub const PRESS_ACTION: &str = "msg.press-button";
pub type Place = (i64, i32, i32);

const GAP: i32 = 4;

pub type Rows = Rc<Vec<Vec<InlineKeyboardButton>>>;

pub fn rows_of(markup: Option<&ReplyMarkup>) -> Rows {
    match markup {
        Some(ReplyMarkup::InlineKeyboard(keyboard)) => Rc::new(keyboard.rows.clone()),
        _ => Rows::default(),
    }
}

/// As wide as the bubble above it, or wider.
pub struct InlineKeyboard {
    pub root: gtk::Box,
    shown: RefCell<(i64, Rows)>,
}

impl InlineKeyboard {
    pub fn new() -> Self {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["inline-keyboard"])
            .spacing(GAP)
            .margin_top(GAP)
            .visible(false)
            .build();
        Self {
            root,
            shown: RefCell::default(),
        }
    }

    pub fn bind(&self, message_id: i64, rows: &Rows) {
        let is_same = {
            let (id, shown) = &*self.shown.borrow();
            *id == message_id && (Rc::ptr_eq(shown, rows) || shown == rows)
        };
        if is_same {
            return;
        }
        while let Some(row) = self.root.first_child() {
            self.root.remove(&row);
        }
        for (row, buttons) in (0..).zip(rows.iter()) {
            let line = gtk::Box::builder().homogeneous(true).spacing(GAP).build();
            for (column, button) in (0..).zip(buttons) {
                line.append(&widget(button, (message_id, row, column)));
            }
            self.root.append(&line);
        }
        self.root.set_visible(!rows.is_empty());
        self.shown.replace((message_id, rows.clone()));
    }
}

fn widget(button: &InlineKeyboardButton, place: Place) -> gtk::Button {
    let label = gtk::Label::builder()
        .label(&button.text)
        .ellipsize(gtk::pango::EllipsizeMode::Middle)
        .single_line_mode(true)
        .build();
    let content = gtk::Box::builder()
        .spacing(4)
        .halign(gtk::Align::Center)
        .build();
    if button.icon_custom_emoji_id != 0 {
        let emoji = CustomEmoji::new(SIDE);
        emoji.show(button.icon_custom_emoji_id);
        content.append(emoji.root());
        // The picture keeps its emoji alive.
        let emoji = RefCell::new(Some(emoji));
        content.connect_destroy(move |_| drop(emoji.take()));
    }
    content.append(&label);

    let overlay = gtk::Overlay::builder().child(&content).build();
    if let Some(icon) = corner_icon(&button.r#type) {
        let icon = gtk::Image::builder()
            .icon_name(icon)
            .pixel_size(10)
            .css_classes(["corner"])
            .halign(gtk::Align::End)
            .valign(gtk::Align::Start)
            .can_target(false)
            .build();
        overlay.add_overlay(&icon);
    }

    let widget = gtk::Button::builder()
        .child(&overlay)
        .tooltip_text(&button.text)
        .sensitive(!matches!(button.r#type, Kind::Disabled))
        .css_classes(["bot-button"])
        .build();
    widget.update_property(&[gtk::accessible::Property::Label(&button.text)]);
    if let Some(class) = style_class(&button.style) {
        widget.add_css_class(class);
    }
    widget.set_action_target_value(Some(&place.to_variant()));
    widget.set_action_name(Some(PRESS_ACTION));
    widget
}

/// Tells what happens after a press when that is not an answer of the bot.
fn corner_icon(kind: &Kind) -> Option<&'static str> {
    match kind {
        Kind::Url(_) | Kind::LoginUrl(_) => Some("ggram-link-out-symbolic"),
        Kind::WebApp(_) => Some("ggram-globe-symbolic"),
        Kind::SwitchInline(_) => Some("ggram-forward-symbolic"),
        Kind::User(_) => Some("ggram-person-symbolic"),
        Kind::CopyText(_) => Some("ggram-copy-symbolic"),
        _ => None,
    }
}
