//! A look at a chat from the chat list: nothing in it is read, and nothing can be clicked.

use relm4::adw::prelude::*;
use relm4::{Component, ComponentController, Controller, adw, gtk};
use tdlib_rs::enums::Update;

use super::history::{HistoryMsg, MessageHistory};
use crate::features::wallpaper::{self, Backdrop, PaneColors};
use crate::modules::store::SharedStore;

const WIDTH: i32 = 440;
const HEIGHT: i32 = 560;

/// Made once and used for every preview: answers and timers may reach its history long after it
/// was closed.
pub struct ChatPreview {
    dialog: adw::Dialog,
    title: adw::WindowTitle,
    ground: gtk::Overlay,
    backdrop: Backdrop,
    history: Controller<MessageHistory>,
    colors: PaneColors,
}

impl ChatPreview {
    pub fn new(store: &SharedStore) -> Self {
        let history = MessageHistory::builder().launch(store.clone()).detach();
        let backdrop = Backdrop::new();
        let ground = gtk::Overlay::builder().child(backdrop.widget()).build();
        ground.add_overlay(history.widget());
        ground.add_controller(click_guard());

        let title = adw::WindowTitle::new("", "");
        let view = adw::ToolbarView::new();
        view.add_top_bar(&adw::HeaderBar::builder().title_widget(&title).build());
        view.set_content(Some(&ground));
        let dialog = adw::Dialog::builder()
            .content_width(WIDTH)
            .content_height(HEIGHT)
            .child(&view)
            .build();
        let input = history.sender().clone();
        dialog.connect_closed(move |_| input.emit(HistoryMsg::Close));
        Self {
            dialog,
            title,
            ground,
            backdrop,
            history,
            colors: PaneColors::new(),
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
        let look = wallpaper::look_of(&shown, chat);
        self.colors.show(wallpaper::colors_of(&shown, chat));
        drop(shown);

        let mut classes = vec!["chat-ground", "chat-preview"];
        classes.extend(look.is_none().then_some("chat-wallpaper"));
        classes.extend(self.colors.class());
        self.ground.set_css_classes(&classes);
        self.backdrop.show(look);
        self.history.emit(HistoryMsg::Preview(chat_id));
        self.dialog.present(Some(parent));
    }

    pub fn update(&self, update: Update) {
        self.history.emit(HistoryMsg::Td(Box::new(update)));
    }

    /// The account is gone, and its messages with it.
    pub fn reset(&self) {
        if self.dialog.root().is_some() {
            self.dialog.force_close();
        }
        self.history.emit(HistoryMsg::Reset);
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
