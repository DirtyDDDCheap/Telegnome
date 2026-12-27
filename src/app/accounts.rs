//! Several accounts at once: each has a TDLib client and a database of its own. One is shown;
//! the others only count what is unread and tell of new messages.

use std::path::PathBuf;

use relm4::gtk::glib::{KeyFile, KeyFileFlags};
use tdlib_rs::enums::{ChatList, Update};
use tdlib_rs::types::User;

use crate::features::settings::{ACCOUNT_LIMIT, AccountRow};
use crate::libs::paths::{account_directory, data_file, set_account};
use crate::libs::tdlib;
use crate::modules::store::{Store, user_name};

const GROUP: &str = "accounts";
const PHOTO_PRIORITY: i32 = 1;

pub struct Session {
    /// Names the account's directory.
    pub id: u32,
    /// Created when the account is shown or the app starts.
    pub client: Option<i32>,
    /// What is known of the chats while another account is shown.
    pub store: Store,
    /// In the list on disk: an account that isn't is forgotten when the user leaves its login.
    pub is_saved: bool,
    pub is_logged_in: bool,
    pub is_closed: bool,
    user_id: i64,
    pub name: String,
    photo_file: i32,
    photo: Option<PathBuf>,
    unread: i32,
}

impl Session {
    fn new(id: u32, is_saved: bool) -> Self {
        Self {
            id,
            client: None,
            store: Store::default(),
            is_saved,
            is_logged_in: false,
            is_closed: false,
            user_id: 0,
            name: String::new(),
            photo_file: 0,
            photo: None,
            unread: 0,
        }
    }

    pub fn set_user(&mut self, user: &User) {
        self.user_id = user.id;
        self.name = user_name(user);
        let photo = user.profile_photo.as_ref().map(|photo| &photo.small);
        self.photo_file = photo.map_or(0, |file| file.id);
        self.photo = photo
            .filter(|file| file.local.is_downloading_completed)
            .map(|file| PathBuf::from(&file.local.path));
        if self.photo_file != 0
            && self.photo.is_none()
            && let Some(client) = self.client
        {
            tdlib::fire(tdlib_rs::functions::download_file(
                self.photo_file,
                PHOTO_PRIORITY,
                0,
                0,
                false,
                client,
            ));
        }
    }

    /// Keeps what the list of accounts shows. Returns whether that changed.
    pub fn follow(&mut self, update: &Update) -> bool {
        match update {
            Update::User(u) if u.user.id == self.user_id => self.set_user(&u.user),
            Update::File(u)
                if u.file.id == self.photo_file && u.file.local.is_downloading_completed =>
            {
                self.photo = Some(PathBuf::from(&u.file.local.path));
            }
            Update::UnreadChatCount(u) if u.chat_list == ChatList::Main => {
                self.unread = u.unread_unmuted_count;
            }
            _ => return false,
        }
        true
    }
}

pub struct Accounts {
    sessions: Vec<Session>,
    current: u32,
}

impl Accounts {
    pub fn load() -> Self {
        let file = KeyFile::new();
        let _ = file.load_from_file(path(), KeyFileFlags::NONE);
        let ids = file.string(GROUP, "ids").unwrap_or_default();
        let current = file.integer(GROUP, "current").unwrap_or_default();
        let accounts = Self::of(&numbers_in(&ids), current);
        set_account(accounts.current);
        accounts
    }

    fn of(ids: &[i32], current: i32) -> Self {
        let mut known: Vec<u32> = Vec::new();
        for id in ids.iter().filter_map(|&id| u32::try_from(id).ok()) {
            if !known.contains(&id) {
                known.push(id);
            }
        }
        if known.is_empty() {
            known.push(0);
        }
        let current = u32::try_from(current)
            .ok()
            .filter(|id| known.contains(id))
            .unwrap_or(known[0]);
        Self {
            sessions: known.iter().map(|&id| Session::new(id, true)).collect(),
            current,
        }
    }

    pub fn save(&self) {
        let ids: Vec<String> = self
            .sessions
            .iter()
            .filter(|session| session.is_saved)
            .map(|session| session.id.to_string())
            .collect();
        let file = KeyFile::new();
        file.set_string(GROUP, "ids", &ids.join(" "));
        file.set_integer(GROUP, "current", self.current as i32);
        if let Err(error) = file.save_to_file(path()) {
            eprintln!("Can't save the list of accounts: {error}");
        }
    }

    pub fn current(&self) -> u32 {
        self.current
    }

    pub fn len(&self) -> usize {
        self.sessions.len()
    }

    pub fn show(&mut self, id: u32) {
        self.current = id;
        set_account(id);
    }

    pub fn get(&mut self, id: u32) -> Option<&mut Session> {
        self.sessions.iter_mut().find(|session| session.id == id)
    }

    pub fn shown(&mut self) -> Option<&mut Session> {
        self.get(self.current)
    }

    pub fn of_client(&mut self, client: i32) -> Option<&mut Session> {
        self.sessions
            .iter_mut()
            .find(|session| session.client == Some(client))
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Session> {
        self.sessions.iter_mut()
    }

    pub fn at(&self, position: usize) -> Option<u32> {
        self.sessions.get(position).map(|session| session.id)
    }

    /// Another account to go to when `id` goes away.
    pub fn other_than(&self, id: u32) -> Option<u32> {
        self.sessions
            .iter()
            .map(|session| session.id)
            .find(|&other| other != id)
    }

    /// Room for one more account, with the smallest number that is free.
    pub fn add(&mut self) -> Option<u32> {
        if self.sessions.len() >= ACCOUNT_LIMIT {
            return None;
        }
        let id = (0..).find(|id| self.sessions.iter().all(|session| session.id != *id))?;
        self.sessions.push(Session::new(id, false));
        Some(id)
    }

    pub fn remove(&mut self, id: u32) {
        self.sessions.retain(|session| session.id != id);
    }

    pub fn rows(&self) -> Vec<AccountRow> {
        self.sessions
            .iter()
            .map(|session| AccountRow {
                name: session.name.clone(),
                photo: session.photo.clone(),
                unread: session.unread,
                is_shown: session.id == self.current,
            })
            .collect()
    }
}

/// Deletes what is left of an account that logged out. The first one's directory holds the
/// settings of the app too, and TDLib has emptied its part.
pub fn forget_directory(id: u32) {
    if id == 0 {
        return;
    }
    if let Err(error) = std::fs::remove_dir_all(account_directory(id)) {
        eprintln!("Can't delete the directory of account {id}: {error}");
    }
}

fn numbers_in(text: &str) -> Vec<i32> {
    text.split_whitespace()
        .filter_map(|number| number.parse().ok())
        .collect()
}

fn path() -> PathBuf {
    data_file("accounts.ini")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(accounts: &Accounts) -> Vec<u32> {
        accounts.sessions.iter().map(|session| session.id).collect()
    }

    #[test]
    fn the_first_account_needs_no_file() {
        let accounts = Accounts::of(&[], 0);
        assert_eq!((ids(&accounts), accounts.current), (vec![0], 0));
    }

    #[test]
    fn damaged_lists_still_open_an_account() {
        let accounts = Accounts::of(&numbers_in("2 -1 x 2 1"), 7);
        assert_eq!((ids(&accounts), accounts.current), (vec![2, 1], 2));
    }

    #[test]
    fn a_new_account_takes_the_free_number() {
        let mut accounts = Accounts::of(&[0, 2], 0);
        assert_eq!(accounts.add(), Some(1));
        assert_eq!(accounts.add(), Some(3));
        assert_eq!(accounts.add(), None);
        accounts.remove(0);
        assert_eq!(accounts.other_than(2), Some(1));
        assert_eq!(accounts.add(), Some(0));
    }
}
