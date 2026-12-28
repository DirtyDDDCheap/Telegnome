//! What is known of Saved Messages: the chats that the messages came from, and the tags on them.

use std::cmp::Reverse;
use std::collections::HashMap;

use gettextrs::gettext;
use tdlib_rs::enums::{ReactionType, SavedMessagesTopicType as Source};
use tdlib_rs::types::{Chat, SavedMessagesTag, SavedMessagesTopic};

use super::identity::Special;
use super::store::Store;

#[derive(Default)]
pub struct Saved {
    chats: HashMap<i64, SavedMessagesTopic>,
    tags: Vec<SavedMessagesTag>,
}

impl Saved {
    pub fn set_chat(&mut self, chat: SavedMessagesTopic) {
        self.chats.insert(chat.id, chat);
    }

    pub fn chat(&self, id: i64) -> Option<&SavedMessagesTopic> {
        self.chats.get(&id)
    }

    /// Those with something in them; the higher the order, the further up.
    pub fn chats(&self) -> impl Iterator<Item = &SavedMessagesTopic> {
        self.chats
            .values()
            .filter(|chat| chat.order != 0 && chat.last_message.is_some())
    }

    /// From the top down.
    pub fn pinned(&self) -> Vec<i64> {
        let mut chats: Vec<_> = self.chats().filter(|chat| chat.is_pinned).collect();
        chats.sort_by_key(|chat| Reverse(chat.order));
        chats.iter().map(|chat| chat.id).collect()
    }

    pub fn set_tags(&mut self, tags: Vec<SavedMessagesTag>) {
        self.tags = tags;
    }

    /// The name that the user gave a tag.
    pub fn tag_name(&self, tag: &ReactionType) -> Option<&str> {
        self.tags
            .iter()
            .find(|known| known.tag == *tag)
            .map(|known| known.label.as_str())
            .filter(|name| !name.is_empty())
    }
}

/// How a saved chat is called, and the mark it has in place of a photo.
pub fn identity(store: &Store, source: &Source) -> (String, Option<Special>) {
    let special = match source {
        Source::MyNotes => Special::MyNotes,
        Source::AuthorHidden => Special::AuthorHidden,
        Source::SavedFromChat(from) => {
            let chat = store.chats.get(&from.chat_id);
            let name = chat.map(|chat| store.display_title(chat));
            return (
                name.unwrap_or_else(|| gettext("Unknown")),
                chat.and_then(|chat| store.special(chat)),
            );
        }
    };
    (special.name(), Some(special))
}

/// The chat that the messages came from.
pub fn source_chat<'a>(store: &'a Store, source: &Source) -> Option<&'a Chat> {
    match source {
        Source::SavedFromChat(from) => store.chats.get(&from.chat_id),
        Source::MyNotes | Source::AuthorHidden => None,
    }
}

#[cfg(all(test, feature = "bench"))]
mod tests {
    use super::*;
    use crate::bench::fixtures;
    use tdlib_rs::types::ReactionTypeEmoji;

    fn saved_chat(id: i64, order: i64) -> SavedMessagesTopic {
        SavedMessagesTopic {
            id,
            r#type: Source::MyNotes,
            is_pinned: false,
            order,
            last_message: Some(fixtures::message(1, id, "note")),
            draft_message: None,
        }
    }

    #[test]
    fn emptied_chats_are_left_out() {
        let mut saved = Saved::default();
        saved.set_chat(saved_chat(1, 10));
        saved.set_chat(saved_chat(2, 20));
        saved.set_chat(SavedMessagesTopic {
            order: 0,
            last_message: None,
            ..saved_chat(1, 0)
        });
        let ids: Vec<i64> = saved.chats().map(|chat| chat.id).collect();
        assert_eq!(ids, [2]);
    }

    #[test]
    fn only_named_tags_have_a_name() {
        let tag = |emoji: &str| {
            ReactionType::Emoji(ReactionTypeEmoji {
                emoji: emoji.into(),
            })
        };
        let mut saved = Saved::default();
        saved.set_tags(vec![
            SavedMessagesTag {
                tag: tag("❤"),
                label: "Trips".into(),
                count: 2,
            },
            SavedMessagesTag {
                tag: tag("👍"),
                label: String::new(),
                count: 1,
            },
        ]);
        assert_eq!(saved.tag_name(&tag("❤")), Some("Trips"));
        assert_eq!(saved.tag_name(&tag("👍")), None);
        assert_eq!(saved.tag_name(&tag("🔥")), None);
    }
}
