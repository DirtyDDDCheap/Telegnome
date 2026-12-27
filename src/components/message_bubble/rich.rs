//! A rich message in its bubble: headings, lists, tables, formulas and pictures in a text.

use std::cell::RefCell;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use tdlib_rs::enums::{MessageContent, RichMessage as Answer};
use tdlib_rs::functions;
use tdlib_rs::types::RichMessage;

use super::{MessageRow, text_selection};
use crate::components::new_row::part;
use crate::components::page::{self, Builder, Shown};
use crate::libs::tdlib::{call, client_id};

/// A row's message. The full one, once it is asked for, is shared with the row on screen.
#[derive(Clone)]
pub struct Rich {
    message: Rc<RichMessage>,
    full: Rc<RefCell<Option<Rc<RichMessage>>>>,
}

impl Rich {
    pub fn of(content: &MessageContent) -> Option<Self> {
        let MessageContent::MessageRichMessage(content) = content else {
            return None;
        };
        Some(Self {
            message: Rc::new(content.message.clone()),
            full: Rc::default(),
        })
    }

    pub fn shown(&self) -> Rc<RichMessage> {
        let full = self.full.borrow().clone();
        full.unwrap_or_else(|| self.message.clone())
    }
}

#[derive(Clone)]
pub struct RichView {
    pub root: gtk::Box,
    shown: Rc<RefCell<Shown>>,
    /// Goes to the labels, whose selections belong to its message.
    row: Rc<RefCell<Option<MessageRow>>>,
}

impl RichView {
    pub fn new(row: Rc<RefCell<Option<MessageRow>>>) -> Self {
        let root = part()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["rich-message"])
            .visible(false)
            .build();
        Self {
            root,
            shown: Rc::default(),
            row,
        }
    }

    pub fn bind(&self, chat_id: i64, message_id: i64, rich: Option<&Rich>) {
        self.unbind();
        self.root.set_visible(rich.is_some());
        let Some(rich) = rich else { return };

        let message = rich.shown();
        let content = part().orientation(gtk::Orientation::Vertical).build();
        if message.is_rtl {
            content.set_direction(gtk::TextDirection::Rtl);
        }
        let (root, row) = (self.root.downgrade(), self.row.clone());
        let mut builder = Builder {
            shown: Shown::default(),
            // On the outer box: the inner one has the actions for its own pictures.
            open: Rc::new(move |uri| {
                if let Some(root) = root.upgrade() {
                    let _ = root.activate_action("msg.link", Some(&uri.to_variant()));
                }
            }),
            on_label: Some(Rc::new(move |label| {
                text_selection::install(label, row.clone());
            })),
        };
        builder.fill(&content, &message.blocks);
        self.shown.replace(builder.shown);

        let (shown, root) = (self.shown.clone(), self.root.downgrade());
        page::add_media_actions(&content, move |index, opens_viewer| {
            if let Some(root) = root.upgrade() {
                let link = shown.borrow().open(index, opens_viewer, root.upcast_ref());
                if let Some(link) = link {
                    let _ = root.activate_action("msg.link", Some(&link.to_variant()));
                }
            }
        });
        self.root.append(&content);
        if !message.is_full {
            self.add_more_button(chat_id, message_id, rich);
        }
    }

    fn add_more_button(&self, chat_id: i64, message_id: i64, rich: &Rich) {
        let button = gtk::Button::builder()
            .label(gettext("Show More"))
            .css_classes(["flat", "page-quote-button"])
            .halign(gtk::Align::Start)
            .margin_top(4)
            .build();
        let (view, rich) = (self.clone(), rich.clone());
        button.connect_clicked(move |button| {
            button.set_sensitive(false);
            let (view, rich, button) = (view.clone(), rich.clone(), button.downgrade());
            glib::spawn_future_local(async move {
                let request = functions::get_full_rich_message(chat_id, message_id, client_id());
                let full = call(request).await;
                let button = button.upgrade();
                match full {
                    Ok(Answer::RichMessage(full)) => {
                        rich.full.replace(Some(Rc::new(full)));
                        // The row may show another message by now.
                        if button.is_some_and(|button| button.parent().is_some()) {
                            view.bind(chat_id, message_id, Some(&rich));
                        }
                    }
                    Err(_) => {
                        if let Some(button) = button {
                            button.set_sensitive(true);
                        }
                    }
                }
            });
        });
        self.root.append(&button);
    }

    pub fn unbind(&self) {
        self.shown.take().clear();
        while let Some(child) = self.root.first_child() {
            self.root.remove(&child);
        }
    }
}
