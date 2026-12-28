//! Which account the window shows, and what happens as accounts come and go.

use relm4::adw::prelude::*;
use relm4::{ComponentController, ComponentSender, adw};
use tdlib_rs::enums::{AuthorizationState, ChatList, Update, Updates};
use tdlib_rs::functions;

use super::accounts;
use super::{App, AppMsg, last_chat};
use crate::components::{avatar, custom_emoji};
use crate::features::auth::AuthMsg;
use crate::features::bot::location_access;
use crate::features::chat::ChatPageMsg;
use crate::features::language;
use crate::features::media::{self, viewer};
use crate::features::settings::{ACCOUNT_LIMIT, SettingsMsg};
use crate::features::sidebar::SidebarMsg;
use crate::features::{location, player, proxy, transcript};
use crate::libs::paths::account_directory;
use crate::libs::tdlib::{self, call, fire};
use crate::libs::{database, frame_log, keyring};
use crate::modules::store::Store;

const FIRST_CHATS: i32 = 100;

/// What an account's client says while the state it was in is asked for.
pub struct Replay {
    client: i32,
    since: Vec<Update>,
}

impl App {
    pub(super) fn start_clients(&mut self) {
        let shown = self.accounts.current();
        for session in self.accounts.iter_mut() {
            let client = tdlib::create_client(session.id);
            session.client = Some(client);
            if session.id == shown {
                tdlib::set_client(client);
            }
        }
        self.show_accounts();
    }

    /// An update of any account.
    pub(super) fn receive(
        &mut self,
        client: i32,
        update: Update,
        window: &adw::ApplicationWindow,
        sender: &ComponentSender<Self>,
    ) {
        let shown = self.accounts.current();
        let Some(session) = self.accounts.of_client(client) else {
            return;
        };
        let (id, is_changed) = (session.id, session.follow(&update));
        if is_changed {
            self.show_accounts();
        }
        if let Update::AuthorizationState(u) = &update {
            match u.authorization_state {
                AuthorizationState::Ready => {
                    if let Some(session) = self.accounts.get(id) {
                        session.is_logged_in = true;
                    }
                    ask_for_user(id, client, sender);
                    if id == shown {
                        language::refresh();
                    }
                }
                AuthorizationState::Closed => {
                    tdlib::forget_client(client);
                    self.on_closed(id, sender);
                    return;
                }
                _ => {}
            }
        }
        if id != shown {
            self.follow_quietly(id, client, update);
        } else if let Some(replay) = self.replay.as_mut().filter(|it| it.client == client) {
            replay.since.push(update);
        } else {
            self.route(update, window, sender);
        }
    }

    fn follow_quietly(&mut self, id: u32, client: i32, update: Update) {
        if let Update::NewMessage(u) = &update {
            self.notify_of(id, &u.message);
            return;
        }
        let Some(session) = self.accounts.get(id) else {
            return;
        };
        match update {
            Update::AuthorizationState(u) => {
                if u.authorization_state == AuthorizationState::Ready {
                    // Fails once all chats are loaded.
                    relm4::spawn(async move {
                        let list = Some(ChatList::Main);
                        let _ = functions::load_chats(list, FIRST_CHATS, client).await;
                    });
                }
            }
            Update::ScopeNotificationSettings(u) => {
                session.store.set_default_notifications(u);
            }
            update => {
                session.store.apply(update);
            }
        }
    }

    fn on_closed(&mut self, id: u32, sender: &ComponentSender<Self>) {
        let Some(session) = self.accounts.get(id) else {
            return;
        };
        if self.is_quitting {
            session.is_closed = true;
            if self.accounts.iter_mut().all(|session| session.is_closed) {
                self.drop_unfinished();
                relm4::main_application().quit();
            }
            return;
        }
        let was_logged_in = std::mem::take(&mut session.is_logged_in);
        let is_shown = id == self.accounts.current();
        match self.accounts.other_than(id) {
            Some(other) if was_logged_in || !is_shown => {
                if is_shown {
                    last_chat::forget();
                    location_access::forget_all();
                    self.show_account(other, sender);
                }
                self.forget_account(id);
            }
            // The login starts over: the QR code and the phone number swap this way.
            _ => {
                last_chat::forget();
                location_access::forget_all();
                self.reset_session();
                if was_logged_in {
                    self.auth.emit(AuthMsg::Reset);
                }
                self.start_client(id);
            }
        }
    }

    fn start_client(&mut self, id: u32) {
        let other = tdlib::clients().first().copied();
        let client = tdlib::create_client(id);
        tdlib::set_client(client);
        if let Some(other) = other {
            relm4::spawn_local(proxy::copy(other, client));
        }
        if let Some(session) = self.accounts.get(id) {
            session.client = Some(client);
        }
    }

    fn forget_account(&mut self, id: u32) {
        self.accounts.remove(id);
        self.accounts.save();
        self.show_accounts();
        accounts::forget_directory(id);
        let directory = account_directory(id).to_string_lossy().into_owned();
        relm4::spawn_local(async move { keyring::delete_database_key(&directory).await });
    }

    /// Accounts that the app quits in the middle of logging in to.
    fn drop_unfinished(&mut self) {
        let ids: Vec<u32> = self
            .accounts
            .iter_mut()
            .filter(|session| !session.is_saved)
            .map(|session| session.id)
            .collect();
        ids.into_iter().for_each(accounts::forget_directory);
    }

    pub(super) fn log_out_everywhere(&mut self) {
        for client in self
            .accounts
            .iter_mut()
            .filter_map(|session| session.client)
        {
            fire(functions::log_out(client));
        }
    }

    pub(super) fn add_account(&mut self, sender: &ComponentSender<Self>) {
        if self.accounts.len() < ACCOUNT_LIMIT && self.switching.is_none() {
            // It exists only once nothing of the shown one is left to store.
            self.switching = Some(Target::New);
            self.leave_account(sender);
        }
    }

    pub(super) fn switch_account(&mut self, id: u32, sender: &ComponentSender<Self>) {
        if self.switching.is_none() && id != self.accounts.current() {
            self.switching = Some(Target::Known(id));
            self.leave_account(sender);
        }
    }

    /// Stores what is unfinished; `DraftSaved` follows.
    pub(super) fn leave_account(&mut self, sender: &ComponentSender<Self>) {
        player::stop();
        self.dismiss_delete_toast();
        let chat_ids: Vec<i64> = self.removals.iter().map(|(r, _)| r.chat_id).collect();
        for chat_id in chat_ids {
            self.finish_removal(chat_id, sender);
        }
        self.is_draft_saved = false;
        self.close_windows();
        self.chat_page.emit(if self.is_quitting {
            ChatPageMsg::FlushDraft
        } else {
            ChatPageMsg::Leave
        });
    }

    pub(super) fn on_draft_saved(
        &mut self,
        window: &adw::ApplicationWindow,
        sender: &ComponentSender<Self>,
    ) {
        // The other windows have drafts of their own.
        if !self.is_draft_saved || self.has_windows() {
            return;
        }
        self.is_draft_saved = false;
        if self.is_quitting {
            for client in self
                .accounts
                .iter_mut()
                .filter_map(|session| session.client)
            {
                fire(functions::close(client));
            }
            return;
        }
        let id = match self.switching.take() {
            Some(Target::Known(id)) => Some(id),
            Some(Target::New) => self.accounts.add(),
            None => None,
        };
        if let Some(id) = id {
            while let Some(dialog) = window.visible_dialog() {
                dialog.force_close();
            }
            self.show_account(id, sender);
        }
    }

    /// Back to an account from logging in to another.
    pub(super) fn cancel_login(&mut self, sender: &ComponentSender<Self>) {
        let id = self.accounts.current();
        if let Some(other) = self.accounts.other_than(id) {
            self.show_account(other, sender);
        }
    }

    fn show_account(&mut self, id: u32, sender: &ComponentSender<Self>) {
        let left = std::mem::take(&mut *self.store.borrow_mut());
        if let Some(session) = self.accounts.shown() {
            session.store = left;
            // Nobody logged in there: the account goes once the client is closed.
            if let Some(client) = session.client.filter(|_| !session.is_saved) {
                fire(functions::close(client));
            }
        }
        self.reset_session();
        // The list takes the place of the chat in a narrow window.
        sender.input(AppMsg::CloseChat);
        self.chat_page.emit(ChatPageMsg::LookChanged);
        self.accounts.show(id);
        self.accounts.save();
        self.auth.emit(AuthMsg::Reset);
        let client = self.accounts.get(id).and_then(|session| {
            session.store = Store::default();
            session.client
        });
        match client {
            Some(client) => {
                tdlib::set_client(client);
                self.replay = Some(Replay {
                    client,
                    since: Vec::new(),
                });
                ask_for_state(client, sender);
            }
            None => self.start_client(id),
        }
        self.show_accounts();
    }

    /// Everything that the shown account knows, then what came in since it was asked.
    pub(super) fn replay(
        &mut self,
        client: i32,
        updates: Vec<Update>,
        window: &adw::ApplicationWindow,
        sender: &ComponentSender<Self>,
    ) {
        let Some(replay) = self.replay.take_if(|replay| replay.client == client) else {
            return;
        };
        for update in updates.into_iter().chain(replay.since) {
            self.route(update, window, sender);
        }
        if let Some(chat_id) = self.pending_chat.take() {
            sender.input(AppMsg::ShowChat(chat_id));
        }
    }

    pub(super) fn show_accounts(&self) {
        let rows = self.accounts.rows();
        self.sidebar.emit(SidebarMsg::Accounts(
            rows.iter().map(|it| it.name.clone()).collect(),
        ));
        self.auth.emit(AuthMsg::CanCancel(rows.len() > 1));
        self.settings.emit(SettingsMsg::Accounts(rows));
    }

    /// Everything on screen that belongs to an account.
    fn reset_session(&mut self) {
        viewer::dismiss();
        viewer::pip::close();
        self.drop_windows();
        if let Some(preview) = &self.preview {
            preview.reset();
        }
        self.is_ready = false;
        self.open_chat = None;
        self.shows_chat = false;
        self.replay = None;
        *self.store.borrow_mut() = Store::default();
        self.scheduled.clear();
        player::stop();
        avatar::clear();
        media::clear();
        custom_emoji::clear();
        transcript::reset();
        location::snapshot::clear();
        self.chat_page.emit(ChatPageMsg::Reset);
        self.sidebar.emit(SidebarMsg::Clear);
    }
}

/// The account to show once the shown one is left.
#[derive(Clone, Copy)]
pub enum Target {
    Known(u32),
    New,
}

/// Runs where the updates come in: the window is still being drawn when TDLib asks for its
/// database, and reading that takes just as long.
pub fn open_database(client: i32, input: relm4::Sender<AppMsg>) {
    let Some(id) = tdlib::account_of(client) else {
        return;
    };
    relm4::spawn(async move {
        if let Err(error) =
            database::open(&account_directory(id), language::start_options(), client).await
        {
            input.emit(AppMsg::Toast(error.to_string()));
        }
        frame_log::milestone("database", "");
    });
}

fn ask_for_user(id: u32, client: i32, sender: &ComponentSender<App>) {
    let input = sender.input_sender().clone();
    relm4::spawn_local(async move {
        match call(functions::get_me(client)).await {
            Ok(tdlib_rs::enums::User::User(user)) => {
                input.emit(AppMsg::LoggedIn(id, Box::new(user)))
            }
            Err(error) => eprintln!("Can't load the user of account {id}: {error}"),
        }
    });
}

fn ask_for_state(client: i32, sender: &ComponentSender<App>) {
    let input = sender.input_sender().clone();
    relm4::spawn_local(async move {
        let updates = match call(functions::get_current_state(client)).await {
            Ok(Updates::Updates(state)) => state.updates,
            Err(error) => {
                input.emit(AppMsg::Toast(error.to_string()));
                Vec::new()
            }
        };
        input.emit(AppMsg::Replay(client, updates));
    });
}
