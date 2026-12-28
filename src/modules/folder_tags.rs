//! The names of a chat's folders on its row, for users who turned them on.

use tdlib_rs::enums::ChatList;
use tdlib_rs::types::{Chat, ChatListFolder};

use crate::modules::store::{Store, list_order};

#[derive(Clone, Debug, PartialEq)]
pub struct FolderTag {
    pub name: String,
    /// One of the base name colors.
    pub color: i32,
    folder_id: i32,
}

/// Of all folders that have a color.
pub fn all(store: &Store) -> Vec<FolderTag> {
    if !store.are_folder_tags_shown {
        return Vec::new();
    }
    let folders = store.chat_folders.iter();
    folders
        .filter(|folder| folder.color_id >= 0)
        .map(|folder| FolderTag {
            name: folder.name.text.text.to_uppercase(),
            color: folder.color_id,
            folder_id: folder.id,
        })
        .collect()
}

/// The folder whose list is shown needs no tag.
pub fn of(store: &Store, chat: &Chat, shown: &ChatList) -> Vec<FolderTag> {
    let mut tags = all(store);
    tags.retain(|tag| {
        let list = ChatList::Folder(ChatListFolder {
            chat_folder_id: tag.folder_id,
        });
        list != *shown && list_order(chat, &list) != 0
    });
    tags
}

#[cfg(all(test, feature = "bench"))]
mod tests {
    use tdlib_rs::types::{ChatFolderInfo, ChatPosition};

    use super::*;
    use crate::bench::fixtures;

    fn in_folder(id: i32) -> ChatPosition {
        ChatPosition {
            list: ChatList::Folder(ChatListFolder { chat_folder_id: id }),
            order: 1,
            is_pinned: false,
            source: None,
        }
    }

    #[test]
    fn a_chat_has_the_tags_of_its_other_folders() {
        let folder = |id, color_id| ChatFolderInfo {
            id,
            color_id,
            ..ChatFolderInfo::default()
        };
        let mut store = Store::default();
        store.chat_folders = vec![folder(1, 4), folder(2, -1), folder(3, 0), folder(4, 2)];
        let chat = Chat {
            positions: vec![in_folder(1), in_folder(2), in_folder(3)],
            ..fixtures::private_chat(1)
        };
        assert!(of(&store, &chat, &ChatList::Main).is_empty());

        store.are_folder_tags_shown = true;
        let ids = |list: &ChatList| -> Vec<i32> {
            let tags = of(&store, &chat, list);
            tags.iter().map(|tag| tag.folder_id).collect()
        };
        assert_eq!(ids(&ChatList::Main), [1, 3]);
        assert_eq!(ids(&in_folder(3).list), [1]);
    }
}
