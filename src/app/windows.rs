//! The chats in windows of their own, beside the main one.

use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk::gio::prelude::ActionGroupExt;
use relm4::{Component, ComponentController, ComponentSender, Controller};

use tdlib_rs::enums::Update;

use super::chat_window::{ChatWindow, ChatWindowMsg, ChatWindowOutput, QUIT};
use super::{App, AppMsg};
use crate::features::chat::ChatPageMsg;
use crate::features::chat::preview::ChatPreview;
use crate::features::sidebar::SidebarMsg;

/// They are all kept, also those that are closed, so each one's number is its place.
pub struct OwnWindow {
    controller: Controller<ChatWindow>,
    chat_id: Option<i64>,
    /// Its draft is being stored.
    is_closing: bool,
}

impl OwnWindow {
    fn shown_chat(&self) -> Option<i64> {
        self.chat_id.filter(|_| !self.is_closing)
    }
}

impl App {
    fn window_of(&self, chat_id: i64) -> Option<&Controller<ChatWindow>> {
        let mut windows = self.chat_windows.iter();
        windows
            .find(|window| window.shown_chat() == Some(chat_id))
            .map(|window| &window.controller)
    }

    /// Every place that may show a chat.
    pub(super) fn tell_chats(&self, msg: impl Fn() -> ChatPageMsg) {
        self.chat_page.emit(msg());
        for window in &self.chat_windows {
            window.controller.emit(ChatWindowMsg::Page(msg()));
        }
    }

    /// News of messages.
    pub(super) fn tell_update(&self, update: Update) {
        if let Some(preview) = &self.preview {
            preview.update(update.clone());
        }
        self.tell_chats(|| ChatPageMsg::Td(Box::new(update.clone())));
    }

    pub(super) fn tell_window(&self, chat_id: i64, msg: ChatPageMsg) {
        if let Some(window) = self.window_of(chat_id) {
            window.emit(ChatWindowMsg::Page(msg));
        }
    }

    pub(super) fn open_window(&mut self, chat_id: i64, sender: &ComponentSender<Self>) {
        if self.present_window(chat_id) {
            return;
        }
        // The message box there stores its draft first, or this one would start without it.
        if self.open_chat == Some(chat_id) {
            self.awaited_window = Some(chat_id);
            self.chat_page.emit(ChatPageMsg::Leave);
            sender.input(AppMsg::CloseChat);
            return;
        }
        let mut windows = self.chat_windows.iter();
        let number = windows
            .position(|window| window.chat_id.is_none())
            .unwrap_or_else(|| self.add_window(sender));
        self.show_in_window(number, chat_id);
        self.withdraw_notification(chat_id);
    }

    fn add_window(&mut self, sender: &ComponentSender<Self>) -> usize {
        let number = self.chat_windows.len();
        let controller = ChatWindow::builder()
            .launch(self.store.clone())
            .forward(sender.input_sender(), move |output| {
                AppMsg::Window(number, output)
            });
        self.chat_windows.push(OwnWindow {
            controller,
            chat_id: None,
            is_closing: false,
        });
        number
    }

    fn show_in_window(&mut self, number: usize, chat_id: i64) {
        let window = &mut self.chat_windows[number];
        window.chat_id = Some(chat_id);
        window.controller.emit(ChatWindowMsg::Open(chat_id));
    }

    pub(super) fn on_window(
        &mut self,
        number: usize,
        output: ChatWindowOutput,
        root: &adw::ApplicationWindow,
        sender: &ComponentSender<Self>,
    ) {
        match output {
            ChatWindowOutput::Closing => self.chat_windows[number].is_closing = true,
            ChatWindowOutput::Closed => {
                let window = &mut self.chat_windows[number];
                window.chat_id = None;
                window.is_closing = false;
                self.on_draft_saved(root, sender);
            }
            ChatWindowOutput::OpenChat(chat_id) if self.present_window(chat_id) => {}
            ChatWindowOutput::OpenChat(chat_id) if self.open_chat == Some(chat_id) => {
                root.present();
            }
            ChatWindowOutput::OpenChat(chat_id) => self.show_in_window(number, chat_id),
            ChatWindowOutput::CreateGroup(user_id) => {
                root.present();
                sender.input(AppMsg::NewGroup(vec![user_id]));
            }
            ChatWindowOutput::OpenTopics(chat_id) => {
                root.present();
                sender.input(AppMsg::OpenTopics(chat_id));
            }
            ChatWindowOutput::OpenCommunity(id) => {
                root.present();
                sender.input(AppMsg::OpenCommunity(id));
            }
            ChatWindowOutput::SearchTag(tag, chat_id) => {
                root.present();
                super::search_tag(tag, chat_id, sender.input_sender().clone());
            }
            ChatWindowOutput::OpenMessage {
                chat_id,
                message_id,
            } => {
                if self.window_of(chat_id).is_none() {
                    root.present();
                }
                sender.input(AppMsg::OpenMessage {
                    chat_id,
                    message_id,
                });
            }
            ChatWindowOutput::Main(name) => {
                if name != QUIT {
                    root.present();
                }
                ActionGroupExt::activate_action(root, name, None);
            }
            // The main window has the Undo.
            ChatWindowOutput::Remove(removal) => {
                root.present();
                sender.input(AppMsg::RemoveChat(removal));
            }
        }
    }

    /// Whether the chat has a window, which comes to the front then.
    pub(super) fn present_window(&self, chat_id: i64) -> bool {
        let Some(window) = self.window_of(chat_id) else {
            return false;
        };
        window.widget().present();
        self.withdraw_notification(chat_id);
        // The click has picked the chat's row.
        self.sidebar.emit(match self.open_chat {
            Some(open) => SidebarMsg::Mark(open),
            None => SidebarMsg::Unselect,
        });
        true
    }

    pub(super) fn close_window(&self, chat_id: i64) {
        if let Some(window) = self.window_of(chat_id) {
            window.emit(ChatWindowMsg::Close);
        }
    }

    pub(super) fn close_windows(&self) {
        for window in &self.chat_windows {
            window.controller.emit(ChatWindowMsg::Close);
        }
    }

    /// Without storing anything: the account is gone.
    pub(super) fn drop_windows(&mut self) {
        for window in &mut self.chat_windows {
            window.chat_id = None;
            window.is_closing = false;
            window.controller.emit(ChatWindowMsg::Drop);
        }
    }

    /// Whether a window is open or still stores its draft.
    pub(super) fn has_windows(&self) -> bool {
        let mut windows = self.chat_windows.iter();
        windows.any(|window| window.chat_id.is_some())
    }

    pub(super) fn preview_chat(&mut self, chat_id: i64, root: &adw::ApplicationWindow) {
        let store = &self.store;
        let preview = self.preview.get_or_insert_with(|| ChatPreview::new(store));
        preview.present(root, store, chat_id);
    }

    /// They hide while the app is locked.
    pub(super) fn show_windows(&self, are_shown: bool) {
        let open = self.chat_windows.iter();
        for window in open.filter(|window| window.shown_chat().is_some()) {
            window.controller.widget().set_visible(are_shown);
        }
    }

    /// Whether the user looks at any of the app's windows.
    pub(super) fn is_active(&self, main: &adw::ApplicationWindow) -> bool {
        let mut windows = self.chat_windows.iter();
        main.is_active() || windows.any(|window| window.controller.widget().is_active())
    }
}
