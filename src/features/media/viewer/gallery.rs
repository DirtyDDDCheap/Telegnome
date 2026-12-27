//! What the viewer leafs through, and where the shown item stands in it.

use tdlib_rs::enums::{Count, FoundChatMessages, MessageSender, SearchMessagesFilter};
use tdlib_rs::functions;
use tdlib_rs::types::Message;

use crate::features::media::photos::Photos;
use crate::features::media::{self, Media};
use crate::libs::tdlib;
use crate::modules::message_body::MessageBody;

/// Photos and videos fetched on each side of the viewed one to find its neighbours.
const NEIGHBOUR_WINDOW: i32 = 5;

/// Where the viewed item's neighbours come from.
#[derive(Clone)]
pub enum Gallery {
    /// The photos and videos in a chat.
    Chat(i64),
    /// Profile photos: the older ones are on the right.
    Photos(Photos),
    /// What a web page shows, from its start: the later ones are on the right.
    Page(Vec<Item>),
}

/// A photo or video, as the gallery shows it.
#[derive(Clone)]
pub struct Item {
    /// Of the message, or of the profile photo.
    pub id: i64,
    pub media: Media,
    pub caption: String,
    /// Unix time, or 0.
    pub date: i32,
    pub sender: Option<MessageSender>,
    /// Some chats keep their media from being saved.
    pub can_save: bool,
}

/// The nearest items on the left and right of the viewed one: in a chat, the older and the
/// newer message.
pub struct Neighbours<T> {
    pub older: Option<T>,
    pub newer: Option<T>,
}

impl<T> Default for Neighbours<T> {
    fn default() -> Self {
        Self {
            older: None,
            newer: None,
        }
    }
}

pub struct Located {
    pub position: i32,
    pub total: i32,
    pub around: Neighbours<Item>,
    /// The viewed item with all that the message says about it.
    pub item: Option<Item>,
}

pub fn locate_photo(items: &[Item], id: i64) -> Option<Located> {
    let index = items.iter().position(|item| item.id == id)?;
    let left = index.checked_sub(1).and_then(|index| items.get(index));
    Some(Located {
        position: index as i32 + 1,
        total: items.len() as i32,
        item: None,
        around: Neighbours {
            older: left.cloned(),
            newer: items.get(index + 1).cloned(),
        },
    })
}

/// The viewed item's place among the chat's photos and videos, and its neighbours.
pub async fn fetch_located(chat_id: i64, message_id: i64) -> Option<Located> {
    let client_id = tdlib::client_id();
    let Count::Count(position) = functions::get_chat_message_position(
        chat_id,
        None,
        SearchMessagesFilter::PhotoAndVideo,
        message_id,
        client_id,
    )
    .await
    .ok()?;
    let FoundChatMessages::FoundChatMessages(found) = functions::search_chat_messages(
        chat_id,
        None,
        String::new(),
        None,
        message_id,
        -NEIGHBOUR_WINDOW,
        2 * NEIGHBOUR_WINDOW + 1,
        Some(SearchMessagesFilter::PhotoAndVideo),
        client_id,
    )
    .await
    .ok()?;

    let items: Vec<(i64, Item)> = found
        .messages
        .iter()
        .filter_map(|message| Some((message.id, item_of(message)?)))
        .collect();
    let viewed = items.iter().find(|(id, _)| *id == message_id);
    Some(Located {
        position: position.count,
        total: found.total_count,
        item: viewed.map(|(_, item)| item.clone()),
        around: neighbours(items, message_id),
    })
}

fn item_of(message: &Message) -> Option<Item> {
    Some(Item {
        id: message.id,
        media: media::media_of(&message.content)?,
        caption: MessageBody::of(&message.content)
            .caption()
            .map_or_else(String::new, |caption| caption.text.clone()),
        date: message.date,
        sender: Some(message.sender_id.clone()),
        can_save: message.can_be_saved,
    })
}

/// The items nearest to `message_id` on each side. `items` are (message id, item) pairs in
/// any order; the viewed message itself is not a neighbour.
fn neighbours<T>(mut items: Vec<(i64, T)>, message_id: i64) -> Neighbours<T> {
    items.retain(|(id, _)| *id != message_id);
    items.sort_by_key(|(id, _)| *id);
    let newer_start = items.partition_point(|(id, _)| *id < message_id);
    let newer = items.split_off(newer_start);
    Neighbours {
        older: items.pop().map(|(_, item)| item),
        newer: newer.into_iter().next().map(|(_, item)| item),
    }
}

#[cfg(test)]
mod tests {
    use super::neighbours;

    #[test]
    fn the_nearest_messages_are_the_neighbours() {
        let around = neighbours(vec![(9, 'd'), (2, 'a'), (5, 'x'), (4, 'b'), (7, 'c')], 5);
        assert_eq!((around.older, around.newer), (Some('b'), Some('c')));
        let around = neighbours(vec![(5, 'x')], 5);
        assert_eq!((around.older, around.newer), (None, None));
    }
}
