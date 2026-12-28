//! The albums at the end of chats. Telegram sends only the last message of one along with the
//! chat; the caption and the first picture belong to the others.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

use relm4::gtk::glib;
use tdlib_rs::enums::{Messages, Update};
use tdlib_rs::functions;
use tdlib_rs::types::Message;

use super::store::SharedStore;
use crate::libs::tdlib::{self, TdError, call};

/// Telegram has no larger ones.
const MAX_MESSAGES: i32 = 10;
/// TDLib may answer with less than a whole album.
const MAX_REQUESTS: usize = 6;
/// Between two requests to Telegram's servers.
const PAUSE: Duration = Duration::from_millis(400);

/// What is known of them, by the id of the album, oldest message first.
#[derive(Default)]
pub struct Albums(HashMap<i64, Vec<Message>>);

impl Albums {
    /// The messages of the album that ends with `last`, or only itself.
    pub fn ending_with<'a>(&'a self, last: &'a Message) -> Vec<&'a Message> {
        let known = self.0.get(&last.media_album_id).into_iter().flatten();
        known
            .filter(|message| message.id < last.id)
            .chain([last])
            .collect()
    }

    fn set(&mut self, mut album: Vec<Message>) {
        let Some(chat_id) = album.first().map(|message| message.chat_id) else {
            return;
        };
        album.sort_unstable_by_key(|message| message.id);
        self.forget_older(chat_id, album[0].id);
        self.0.insert(album[0].media_album_id, album);
    }

    /// The topics of a group end with albums of their own, so some stay.
    fn forget_older(&mut self, chat_id: i64, than: i64) {
        const KEPT: usize = 30;
        let mut of_chat: Vec<(i64, i64)> = self
            .0
            .iter()
            .filter_map(|(id, album)| album.first().map(|first| (first, id)))
            .filter(|(first, _)| first.chat_id == chat_id && first.id < than)
            .map(|(first, id)| (first.id, *id))
            .collect();
        of_chat.sort_unstable();
        for (_, id) in of_chat.iter().rev().skip(KEPT) {
            self.0.remove(id);
        }
    }

    /// Returns the chat of a known album that changed.
    pub fn apply(&mut self, update: &Update) -> Option<i64> {
        match update {
            Update::MessageContent(u) => {
                let mut messages = self.0.values_mut().flatten();
                let message =
                    messages.find(|it| (it.chat_id, it.id) == (u.chat_id, u.message_id))?;
                message.content = u.new_content.clone();
                Some(u.chat_id)
            }
            Update::DeleteMessages(u) if u.is_permanent => {
                let mut is_changed = false;
                for album in self.0.values_mut() {
                    let before = album.len();
                    album.retain(|it| it.chat_id != u.chat_id || !u.message_ids.contains(&it.id));
                    is_changed |= album.len() != before;
                }
                self.0.retain(|_, album| !album.is_empty());
                is_changed.then_some(u.chat_id)
            }
            _ => None,
        }
    }
}

struct Wanted {
    client: i32,
    chat_id: i64,
    album_id: i64,
    last_id: i64,
    /// The higher ones go first.
    order: i64,
    on_found: Box<dyn FnOnce()>,
}

thread_local! {
    /// The client and the last message of each album that was asked for.
    static ASKED: RefCell<HashSet<(i32, i64, i64)>> = RefCell::default();
    static WAITING: RefCell<Vec<Wanted>> = RefCell::default();
    static IS_RUNNING: Cell<bool> = const { Cell::new(false) };
}

/// Fetches the rest of the album that ends with `last`, once. `order` is the place in the list.
pub fn ask(store: &SharedStore, last: &Message, order: i64, on_found: impl FnOnce() + 'static) {
    let client = tdlib::client_id();
    let key = (client, last.chat_id, last.id);
    if last.media_album_id == 0 || !ASKED.with_borrow_mut(|asked| asked.insert(key)) {
        return;
    }
    let wanted = Wanted {
        client,
        chat_id: last.chat_id,
        album_id: last.media_album_id,
        last_id: last.id,
        order,
        on_found: Box::new(on_found),
    };
    WAITING.with_borrow_mut(|waiting| waiting.push(wanted));
    if !IS_RUNNING.replace(true) {
        glib::spawn_future_local(work_through(store.clone()));
    }
}

/// One album after the other, those highest in the list first.
async fn work_through(store: SharedStore) {
    while let Some(wanted) = next() {
        // The store is that of the shown account.
        let is_shown = || tdlib::client_id() == wanted.client;
        let found = if is_shown() {
            fetch(&wanted).await
        } else {
            Err(TdError::NotFound)
        };
        match found {
            Ok(album) if is_shown() => {
                store.borrow_mut().albums.set(album);
                (wanted.on_found)();
            }
            // It is asked for again when its row is.
            Ok(_) | Err(_) => {
                let key = (wanted.client, wanted.chat_id, wanted.last_id);
                ASKED.with_borrow_mut(|asked| asked.remove(&key));
                if let Err(TdError::RateLimited { retry_after_s }) = found {
                    glib::timeout_future(Duration::from_secs(retry_after_s.into())).await;
                }
            }
        }
    }
    IS_RUNNING.set(false);
}

fn next() -> Option<Wanted> {
    WAITING.with_borrow_mut(|waiting| {
        let position = (0..waiting.len()).max_by_key(|&index| waiting[index].order)?;
        Some(waiting.swap_remove(position))
    })
}

/// From this computer as far as it has them, then from Telegram.
async fn fetch(wanted: &Wanted) -> Result<Vec<Message>, TdError> {
    let mut album = Vec::new();
    let mut from = wanted.last_id;
    let mut only_local = true;
    for _ in 0..MAX_REQUESTS {
        if !only_local {
            glib::timeout_future(PAUSE).await;
        }
        let (chat_id, client) = (wanted.chat_id, wanted.client);
        let older = functions::get_chat_history(chat_id, from, 0, MAX_MESSAGES, only_local, client);
        let Messages::Messages(page) = call(older).await?;
        let mut page: Vec<Message> = page.messages.into_iter().flatten().collect();
        page.retain(|message| message.id < from);
        match page.iter().map(|message| message.id).min() {
            Some(oldest) => from = oldest,
            None if only_local => {
                only_local = false;
                continue;
            }
            None => break,
        }
        let is_whole = page.iter().any(|it| it.media_album_id != wanted.album_id);
        page.retain(|message| message.media_album_id == wanted.album_id);
        album.append(&mut page);
        if is_whole || album.len() + 1 >= MAX_MESSAGES as usize {
            break;
        }
    }
    Ok(album)
}

#[cfg(all(test, feature = "bench"))]
mod tests {
    use tdlib_rs::types::UpdateDeleteMessages;

    use super::*;
    use crate::bench::fixtures;

    fn message(id: i64, album_id: i64) -> Message {
        let mut message = fixtures::message(1, id, "");
        message.media_album_id = album_id;
        message
    }

    fn ids(albums: &Albums, last: &Message) -> Vec<i64> {
        let album = albums.ending_with(last);
        album.iter().map(|message| message.id).collect()
    }

    #[test]
    fn an_album_is_in_order_and_ends_with_the_last_message() {
        let mut albums = Albums::default();
        albums.set(vec![message(12, 7), message(11, 7)]);
        assert_eq!(ids(&albums, &message(13, 7)), [11, 12, 13]);
        assert_eq!(ids(&albums, &message(20, 0)), [20]);
    }

    #[test]
    fn a_deleted_message_leaves_its_album() {
        let mut albums = Albums::default();
        albums.set(vec![message(11, 7), message(12, 7)]);
        let deletion = Update::DeleteMessages(UpdateDeleteMessages {
            chat_id: 1,
            message_ids: vec![11],
            is_permanent: true,
            from_cache: false,
        });
        assert_eq!(albums.apply(&deletion), Some(1));
        assert_eq!(albums.apply(&deletion), None);
        assert_eq!(ids(&albums, &message(13, 7)), [12, 13]);
    }
}
