use relm4::adw::prelude::*;
use relm4::{ComponentController, adw};

use super::{App, last_chat};
use crate::components::avatar;
use crate::features::chat::ChatPageMsg;
use crate::features::media::{self, viewer};
use crate::features::sidebar::SidebarMsg;
use crate::features::{location, player};
use crate::libs::tdlib;
use crate::modules::store;

impl App {
    pub(super) fn reset_session(&mut self, window: &adw::ApplicationWindow) {
        viewer::dismiss();
        self.is_ready = false;
        self.open_chat = None;
        *self.store.borrow_mut() = store::Store::default();
        self.scheduled.clear();
        player::stop();
        avatar::clear();
        media::clear();
        location::snapshot::clear();
        last_chat::forget();
        self.chat_page.emit(ChatPageMsg::Reset);
        self.sidebar.emit(SidebarMsg::Clear);
        window.change_action_state("archived", &false.to_variant());
        tdlib::create_client();
    }
}
