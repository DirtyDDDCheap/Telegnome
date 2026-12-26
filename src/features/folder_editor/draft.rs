//! Changes to a folder before they are sent. The rest of the folder, such as its icon, stays.

use gettextrs::gettext;
use tdlib_rs::types::{ChatFolder, ChatFolderName, FormattedText};

/// TDLib refuses longer names.
pub const NAME_MAX: i32 = 12;

/// Kinds of chats that a folder takes in or leaves out as a whole.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Contacts,
    NonContacts,
    Groups,
    Channels,
    Bots,
    Muted,
    Read,
    Archived,
}

impl Kind {
    pub const INCLUDED: [Kind; 5] = [
        Kind::Contacts,
        Kind::NonContacts,
        Kind::Groups,
        Kind::Channels,
        Kind::Bots,
    ];
    pub const EXCLUDED: [Kind; 3] = [Kind::Muted, Kind::Read, Kind::Archived];

    pub fn label(self) -> String {
        match self {
            Kind::Contacts => gettext("Contacts"),
            Kind::NonContacts => gettext("Non-Contacts"),
            Kind::Groups => gettext("Groups"),
            Kind::Channels => gettext("Channels"),
            Kind::Bots => gettext("Bots"),
            Kind::Muted => gettext("Muted"),
            Kind::Read => gettext("Read"),
            Kind::Archived => gettext("Archived"),
        }
    }

    pub fn flag(self, folder: &mut ChatFolder) -> &mut bool {
        match self {
            Kind::Contacts => &mut folder.include_contacts,
            Kind::NonContacts => &mut folder.include_non_contacts,
            Kind::Groups => &mut folder.include_groups,
            Kind::Channels => &mut folder.include_channels,
            Kind::Bots => &mut folder.include_bots,
            Kind::Muted => &mut folder.exclude_muted,
            Kind::Read => &mut folder.exclude_read,
            Kind::Archived => &mut folder.exclude_archived,
        }
    }

    pub fn is_on(self, folder: &ChatFolder) -> bool {
        *self.flag(&mut folder.clone())
    }
}

pub fn new_folder(chat_ids: Vec<i64>) -> ChatFolder {
    ChatFolder {
        name: ChatFolderName {
            animate_custom_emoji: true,
            ..ChatFolderName::default()
        },
        color_id: -1,
        included_chat_ids: chat_ids,
        ..ChatFolder::default()
    }
}

/// A name may have custom emoji, which survive only as long as its text does.
pub fn set_name(folder: &mut ChatFolder, name: &str) {
    if folder.name.text.text != name {
        folder.name.text = FormattedText {
            text: name.to_owned(),
            entities: Vec::new(),
        };
    }
}

/// The chats that are always in the folder, the pinned ones first.
pub fn included(folder: &ChatFolder) -> Vec<i64> {
    let pinned = folder.pinned_chat_ids.iter();
    pinned.chain(&folder.included_chat_ids).copied().collect()
}

/// Chats that were pinned stay so.
pub fn set_included(folder: &mut ChatFolder, chat_ids: &[i64]) {
    folder.pinned_chat_ids.retain(|id| chat_ids.contains(id));
    folder.excluded_chat_ids.retain(|id| !chat_ids.contains(id));
    folder.included_chat_ids = chat_ids
        .iter()
        .filter(|id| !folder.pinned_chat_ids.contains(id))
        .copied()
        .collect();
}

pub fn set_excluded(folder: &mut ChatFolder, chat_ids: &[i64]) {
    folder.pinned_chat_ids.retain(|id| !chat_ids.contains(id));
    folder.included_chat_ids.retain(|id| !chat_ids.contains(id));
    folder.excluded_chat_ids = chat_ids.to_vec();
}

pub fn add_chat(folder: &mut ChatFolder, chat_id: i64) {
    let mut chat_ids = included(folder);
    if !chat_ids.contains(&chat_id) {
        chat_ids.push(chat_id);
    }
    set_included(folder, &chat_ids);
}

/// A chat that the folder may take in by its kind has to be left out by name.
pub fn remove_chat(folder: &mut ChatFolder, chat_id: i64) {
    let mut excluded = folder.excluded_chat_ids.clone();
    excluded.retain(|id| *id != chat_id);
    excluded.push(chat_id);
    set_excluded(folder, &excluded);
    if !has_included_kind(folder) {
        folder.excluded_chat_ids.retain(|id| *id != chat_id);
    }
}

fn has_included_kind(folder: &ChatFolder) -> bool {
    Kind::INCLUDED.iter().any(|kind| kind.is_on(folder))
}

/// Links work only for folders that are a plain list of chats.
pub fn can_have_links(folder: &ChatFolder) -> bool {
    !has_included_kind(folder)
        && !Kind::EXCLUDED.iter().any(|kind| kind.is_on(folder))
        && folder.excluded_chat_ids.is_empty()
}

/// Why Telegram wouldn't take the folder.
pub fn problem(folder: &ChatFolder) -> Option<String> {
    if !has_included_kind(folder) && included(folder).is_empty() {
        return Some(gettext(
            "Please add some chats or chat types to the folder.",
        ));
    }

    let has_all = Kind::INCLUDED.iter().all(|kind| kind.is_on(folder))
        && !Kind::EXCLUDED.iter().any(|kind| kind.is_on(folder))
        && folder.excluded_chat_ids.is_empty();
    has_all.then(|| gettext("Can’t create a folder that includes all your chats."))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> ChatFolder {
        let mut folder = new_folder(vec![3, 4]);
        folder.pinned_chat_ids = vec![1, 2];
        folder.excluded_chat_ids = vec![5];
        folder
    }

    #[test]
    fn pinned_chats_stay_pinned() {
        let mut folder = folder();
        set_included(&mut folder, &[2, 4, 5]);
        assert_eq!(folder.pinned_chat_ids, [2]);
        assert_eq!(folder.included_chat_ids, [4, 5]);
        assert!(folder.excluded_chat_ids.is_empty());
    }

    #[test]
    fn an_excluded_chat_is_not_included() {
        let mut folder = folder();
        set_excluded(&mut folder, &[1, 3]);
        assert_eq!(included(&folder), [2, 4]);
        assert_eq!(folder.excluded_chat_ids, [1, 3]);
    }

    #[test]
    fn a_removed_chat_is_excluded_only_from_kinds() {
        let mut folder = folder();
        remove_chat(&mut folder, 1);
        assert_eq!(folder.excluded_chat_ids, [5]);
        folder.include_groups = true;
        remove_chat(&mut folder, 3);
        assert_eq!(folder.excluded_chat_ids, [5, 3]);
        assert_eq!(included(&folder), [2, 4]);

        add_chat(&mut folder, 3);
        assert_eq!(folder.excluded_chat_ids, [5]);
        assert_eq!(included(&folder), [2, 4, 3]);
    }

    #[test]
    fn empty_and_full_folders_are_refused() {
        let mut folder = new_folder(Vec::new());
        assert!(problem(&folder).is_some());
        for kind in Kind::INCLUDED {
            *kind.flag(&mut folder) = true;
        }
        assert!(problem(&folder).is_some());
        folder.exclude_read = true;
        assert!(problem(&folder).is_none());
    }

    #[test]
    fn only_plain_lists_have_links() {
        let mut folder = new_folder(vec![1]);
        assert!(can_have_links(&folder));
        folder.exclude_muted = true;
        assert!(!can_have_links(&folder));
    }
}
