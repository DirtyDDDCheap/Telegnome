//! The keyboard of answers that a bot shows below the message box.

use relm4::gtk::{self, prelude::*};
use tdlib_rs::enums::{Message as MessageEnum, ReplyMarkup};
use tdlib_rs::functions;
use tdlib_rs::types::{KeyboardButton, Message};

use super::style_class;
use crate::libs::tdlib::{self, TdError, call};

const GAP: i32 = 4;
const MAX_HEIGHT: i32 = 220;

/// What the bot's last message asks for.
#[derive(Debug)]
pub enum Request {
    Keyboard(Keyboard),
    /// An answer to that message.
    Reply(Box<Message>),
}

#[derive(Debug)]
pub struct Keyboard {
    pub message_id: i64,
    /// It goes once an answer was sent.
    pub is_one_time: bool,
    pub placeholder: String,
    pub rows: Vec<Vec<KeyboardButton>>,
}

pub async fn load(chat_id: i64, message_id: i64) -> Option<Request> {
    let message = functions::get_message(chat_id, message_id, tdlib::client_id());
    let MessageEnum::Message(mut message) = message.await.ok()?;
    match message.reply_markup.take()? {
        ReplyMarkup::ShowKeyboard(keyboard) => Some(Request::Keyboard(Keyboard {
            message_id,
            is_one_time: keyboard.one_time,
            placeholder: keyboard.input_field_placeholder,
            rows: keyboard.rows,
        })),
        ReplyMarkup::ForceReply(_) => Some(Request::Reply(Box::new(message))),
        ReplyMarkup::RemoveKeyboard(_) | ReplyMarkup::InlineKeyboard(_) => None,
    }
}

/// Tells Telegram that the keyboard or the asked reply was used, so other devices drop it too.
pub async fn finish(chat_id: i64, message_id: i64) -> Result<(), TdError> {
    let request = functions::delete_chat_reply_markup(chat_id, message_id, tdlib::client_id());
    call(request).await
}

pub struct KeyboardView {
    pub root: gtk::ScrolledWindow,
    rows: gtk::Box,
}

impl KeyboardView {
    pub fn new() -> Self {
        let rows = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["reply-keyboard"])
            .spacing(GAP)
            .build();
        let root = gtk::ScrolledWindow::builder()
            .child(&rows)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(MAX_HEIGHT)
            .build();
        Self { root, rows }
    }

    pub fn show(&self, keyboard: &Keyboard, on_press: impl Fn(KeyboardButton) + Clone + 'static) {
        while let Some(row) = self.rows.first_child() {
            self.rows.remove(&row);
        }
        for buttons in &keyboard.rows {
            let line = gtk::Box::builder().homogeneous(true).spacing(GAP).build();
            for button in buttons {
                let label = gtk::Label::builder()
                    .label(&button.text)
                    .ellipsize(gtk::pango::EllipsizeMode::End)
                    .single_line_mode(true)
                    .build();
                let widget = gtk::Button::builder()
                    .child(&label)
                    .tooltip_text(&button.text)
                    .css_classes(["bot-button"])
                    .build();
                if let Some(class) = style_class(&button.style) {
                    widget.add_css_class(class);
                }
                let (button, on_press) = (button.clone(), on_press.clone());
                widget.connect_clicked(move |_| on_press(button.clone()));
                line.append(&widget);
            }
            self.rows.append(&line);
        }
        self.root.vadjustment().set_value(0.0);
    }
}
