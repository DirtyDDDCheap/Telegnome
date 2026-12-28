//! A look at a chat from the chat list: nothing in it is read, and nothing can be clicked.

use relm4::adw::prelude::*;
use relm4::{Component, ComponentController, Controller, adw, gtk};
use tdlib_rs::enums::Update;
use tdlib_rs::types::Chat;

use super::history::{HistoryMsg, MessageHistory};
use crate::components::classes::Classes;
use crate::features::wallpaper::{self, Backdrop, PaneColors};
use crate::modules::store::{SharedStore, Store};

const WIDTH: i32 = 440;
const HEIGHT: i32 = 560;

/// Messages on the wallpaper of their chat, in a dialog. Made once and used again and again:
/// answers and timers may reach its history long after it was closed.
pub struct SmallChat {
    pub ground: gtk::Overlay,
    pub history: Controller<MessageHistory>,
    backdrop: Backdrop,
    colors: PaneColors,
}

impl SmallChat {
    pub fn new(store: &SharedStore) -> Self {
        let history = MessageHistory::builder().launch(store.clone()).detach();
        let backdrop = Backdrop::new();
        let ground = gtk::Overlay::builder().child(backdrop.widget()).build();
        ground.add_overlay(history.widget());
        Self {
            ground,
            history,
            backdrop,
            colors: PaneColors::new(),
        }
    }

    pub fn show_look(&mut self, store: &Store, chat: &Chat) {
        let look = wallpaper::look_of(store, chat);
        self.colors.show(wallpaper::colors_of(store, chat));
        let mut classes = vec!["chat-ground", "chat-preview"];
        classes.extend(look.is_none().then_some("chat-wallpaper"));
        classes.extend(self.colors.class());
        self.ground.put_css_classes(&classes);
        self.backdrop.show(look);
    }

    pub fn close_with(&self, dialog: &adw::Dialog) {
        let input = self.history.sender().clone();
        dialog.connect_closed(move |_| input.emit(HistoryMsg::Close));
    }
}

pub struct ChatPreview {
    dialog: adw::Dialog,
    title: adw::WindowTitle,
    chat: SmallChat,
}

impl ChatPreview {
    pub fn new(store: &SharedStore) -> Self {
        let chat = SmallChat::new(store);
        chat.ground.add_controller(click_guard());
        let title = adw::WindowTitle::new("", "");
        let view = adw::ToolbarView::new();
        view.add_top_bar(&adw::HeaderBar::builder().title_widget(&title).build());
        view.set_content(Some(&chat.ground));
        let dialog = adw::Dialog::builder()
            .content_width(WIDTH)
            .content_height(HEIGHT)
            .child(&view)
            .build();
        chat.close_with(&dialog);
        Self {
            dialog,
            title,
            chat,
        }
    }

    pub fn present(&mut self, parent: &impl IsA<gtk::Widget>, store: &SharedStore, chat_id: i64) {
        let shown = store.borrow();
        let Some(chat) = shown.chats.get(&chat_id) else {
            return;
        };
        let title = shown.display_title(chat);
        self.dialog.set_title(&title);
        self.title.set_title(&title);
        self.title.set_subtitle(&shown.chat_subtitle(chat));
        self.chat.show_look(&shown, chat);
        drop(shown);

        self.chat.history.emit(HistoryMsg::Preview(chat_id));
        self.dialog.present(Some(parent));
    }

    pub fn update(&self, update: Update) {
        self.chat.history.emit(HistoryMsg::Td(Box::new(update)));
    }

    /// The account is gone, and its messages with it.
    pub fn reset(&self) {
        if self.dialog.root().is_some() {
            self.dialog.force_close();
        }
        self.chat.history.emit(HistoryMsg::Reset);
    }
}

/// Takes every click before the messages do. Scrolling goes on.
fn click_guard() -> gtk::GestureClick {
    let guard = gtk::GestureClick::builder()
        .button(0)
        .propagation_phase(gtk::PropagationPhase::Capture)
        .build();
    guard.connect_pressed(|guard, _, _, _| {
        guard.set_state(gtk::EventSequenceState::Claimed);
    });
    guard
}
