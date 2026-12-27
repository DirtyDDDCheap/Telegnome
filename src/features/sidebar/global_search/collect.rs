use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use tdlib_rs::enums::{self, ChatList as TdChatList};
use tdlib_rs::functions;

use crate::libs::{keyboard_layout, tdlib};
use crate::modules::store;
use crate::modules::store::Store;

const SECTION_LIMIT: usize = 50;
const SEARCH_LIMIT: i32 = 50;
/// Chats found on Telegram that show before a click on "Show More".
const GLOBAL_SHORT: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Chats,
    Global,
    /// Found before, or opened lately in the quick switcher.
    Recent,
    Popular,
    /// The rows below all others.
    Messages,
}

/// One result row. A contact without a chat has only a user id.
#[derive(Clone, Copy)]
pub struct Found {
    pub id: i64,
    pub is_user: bool,
    pub section: Section,
}

pub type Entries = Rc<RefCell<Vec<Found>>>;

/// The requests of a chat search; they are sent together and answer one by one.
#[derive(Clone, Copy, Debug)]
pub enum Kind {
    Known,
    Server,
    Public,
    Contacts,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Known, Kind::Server, Kind::Public, Kind::Contacts];
}

pub async fn request(kind: Kind, query: String) -> Vec<i64> {
    let client_id = tdlib::client_id();
    let chats = match kind {
        Kind::Known => functions::search_chats(query, None, SEARCH_LIMIT, client_id).await,
        Kind::Server => {
            functions::search_chats_on_server(query, None, SEARCH_LIMIT, client_id).await
        }
        Kind::Public => functions::search_public_chats(query, None, client_id).await,
        Kind::Contacts => {
            let users = functions::search_contacts(query, SEARCH_LIMIT, client_id).await;
            return users.map_or_else(|_| Vec::new(), |enums::Users::Users(u)| u.user_ids);
        }
    };
    chats.map_or_else(|_| Vec::new(), |enums::Chats::Chats(c)| c.chat_ids)
}

/// Chats of the lists whose title has the query, also when it was typed in the wrong layout.
pub fn local_matches(store: &Store, lists: &[TdChatList], query: &str) -> Vec<i64> {
    let queries = keyboard_layout::variants(query);
    let order = |chat| {
        lists
            .iter()
            .map(|list| store::list_order(chat, list))
            .max()
            .unwrap_or_default()
    };
    let mut local: Vec<_> = store
        .chats
        .values()
        .filter(|chat| {
            let title = store.display_title(chat).to_lowercase();
            order(chat) != 0 && queries.iter().any(|query| title.contains(query))
        })
        .collect();
    local.sort_by_key(|chat| std::cmp::Reverse(order(chat)));
    local.iter().map(|chat| chat.id).collect()
}

/// What shows of `found`, and whether that is all of the global section: nothing when it is
/// short anyway.
pub fn shorten(mut found: Vec<Found>, shows_all: Option<bool>) -> (Vec<Found>, Option<bool>) {
    let is_global = |item: &Found| item.section == Section::Global;
    let start = found.iter().position(is_global).unwrap_or(found.len());
    if found.len() - start <= GLOBAL_SHORT {
        return (found, None);
    }
    let shows_all = shows_all.unwrap_or_default();
    if !shows_all {
        found.truncate(start + GLOBAL_SHORT);
    }
    (found, Some(shows_all))
}

#[derive(Default)]
pub struct Answers {
    pub local: Vec<i64>,
    known: Vec<i64>,
    server: Vec<i64>,
    public: Vec<i64>,
    contacts: Vec<i64>,
}

impl Answers {
    pub fn put(&mut self, kind: Kind, ids: Vec<i64>) {
        *match kind {
            Kind::Known => &mut self.known,
            Kind::Server => &mut self.server,
            Kind::Public => &mut self.public,
            Kind::Contacts => &mut self.contacts,
        } = ids;
    }

    /// "Chats": local matches, then what TDLib and the server know. "Global Search": public
    /// chats, then contacts, without anything already shown. A contact without a chat becomes
    /// a user row.
    pub fn collect(&self, store: &Store) -> Vec<Found> {
        let has_chat = |id: i64| store.chats.contains_key(&id);
        let mut seen = HashSet::new();
        let chats: Vec<_> = self
            .local
            .iter()
            .chain(&self.known)
            .chain(&self.server)
            .copied()
            .filter(|&id| has_chat(id) && seen.insert(id))
            .take(SECTION_LIMIT)
            .map(|id| Found {
                id,
                is_user: false,
                section: Section::Chats,
            })
            .collect();

        let global = self
            .public
            .iter()
            .copied()
            .filter(|&id| has_chat(id))
            .map(|id| (id, false))
            .chain(self.contacts.iter().map(|&id| (id, !has_chat(id))))
            .filter(|&(id, _)| seen.insert(id))
            .take(SECTION_LIMIT)
            .map(|(id, is_user)| Found {
                id,
                is_user,
                section: Section::Global,
            });

        chats.into_iter().chain(global).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(chats: usize, global: usize) -> Vec<Found> {
        let item = |section| Found {
            id: 1,
            is_user: false,
            section,
        };
        let chats = std::iter::repeat_n(item(Section::Chats), chats);
        chats
            .chain(std::iter::repeat_n(item(Section::Global), global))
            .collect()
    }

    #[test]
    fn only_a_long_global_section_is_shortened() {
        let (shown, shows_all) = shorten(found(9, 5), None);
        assert_eq!((shown.len(), shows_all), (14, None));
        let (shown, shows_all) = shorten(found(9, 6), None);
        assert_eq!((shown.len(), shows_all), (14, Some(false)));
        let (shown, shows_all) = shorten(found(9, 6), Some(true));
        assert_eq!((shown.len(), shows_all), (15, Some(true)));
    }
}
