//! The profile photos of a person or chat, from the newest to the oldest, in the viewer.

use std::cell::RefCell;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::prelude::*;
use tdlib_rs::enums::{
    BasicGroupFullInfo, ChatPhotos, ChatType, FoundChatMessages, MessageContent,
    SearchMessagesFilter, SupergroupFullInfo, UserFullInfo,
};
use tdlib_rs::functions;
use tdlib_rs::types::{Chat, ChatPhoto};

use super::sizes::{media_size, natural_size, photo_size_for};
use super::viewer::{self, Gallery, Item};
use super::{Media, MediaKind, base, mini};
use crate::libs::tdlib::{self, TdError, call};

/// TDLib's largest page.
const PAGE: i32 = 100;
/// Enough for any real history, and few enough requests.
const MAX_PHOTOS: usize = 500;

#[derive(Clone, Debug, PartialEq)]
pub enum Owner {
    User { id: i64, is_me: bool },
    BasicGroup { chat_id: i64, id: i64 },
    Supergroup { chat_id: i64, id: i64 },
}

impl Owner {
    pub fn of(chat: &Chat, is_me: bool) -> Self {
        let chat_id = chat.id;
        match &chat.r#type {
            ChatType::Private(t) => Self::User {
                id: t.user_id,
                is_me,
            },
            ChatType::Secret(t) => Self::User {
                id: t.user_id,
                is_me: false,
            },
            ChatType::BasicGroup(t) => Self::BasicGroup {
                chat_id,
                id: t.basic_group_id,
            },
            ChatType::Supergroup(t) => Self::Supergroup {
                chat_id,
                id: t.supergroup_id,
            },
        }
    }
}

/// The photos behind the viewer; the user's own can be changed there.
#[derive(Clone)]
pub(super) struct Photos {
    pub items: Rc<RefCell<Vec<Item>>>,
    pub is_mine: bool,
}

/// Opens the newest photo. The clicked `button` takes no second click until then.
pub fn present(button: &gtk::Button, owner: Owner, on_error: impl FnOnce(TdError) + 'static) {
    button.set_can_target(false);
    let button = button.clone();
    relm4::spawn_local(async move {
        let photos = fetch(&owner).await;
        button.set_can_target(true);
        let items: Vec<Item> = match photos {
            Ok(photos) => photos.iter().filter_map(item).collect(),
            Err(error) => return on_error(error),
        };
        let Some(newest) = items.first().cloned() else {
            return;
        };
        let photos = Photos {
            items: Rc::new(RefCell::new(items)),
            is_mine: matches!(owner, Owner::User { is_me: true, .. }),
        };
        viewer::open(&button, Gallery::Photos(photos), newest);
    });
}

async fn fetch(owner: &Owner) -> Result<Vec<ChatPhoto>, TdError> {
    let mut photos = match *owner {
        Owner::User { id, .. } => of_user(id).await?,
        Owner::BasicGroup { chat_id, id } => {
            let BasicGroupFullInfo::BasicGroupFullInfo(info) =
                call(functions::get_basic_group_full_info(id, tdlib::client_id())).await?;
            with_history(info.photo, chat_id).await
        }
        Owner::Supergroup { chat_id, id } => {
            let SupergroupFullInfo::SupergroupFullInfo(info) =
                call(functions::get_supergroup_full_info(id, tdlib::client_id())).await?;
            with_history(info.photo, chat_id).await
        }
    };
    drop_repeated(&mut photos, |photo| photo.id);
    Ok(photos)
}

/// The photo set for this user by the contact's owner, the person's own, then the one for
/// people who may not see those.
async fn of_user(user_id: i64) -> Result<Vec<ChatPhoto>, TdError> {
    let client_id = tdlib::client_id();
    let UserFullInfo::UserFullInfo(info) =
        call(functions::get_user_full_info(user_id, client_id)).await?;

    let mut own = Vec::new();
    while own.len() < MAX_PHOTOS {
        let offset = own.len() as i32;
        let page = call(functions::get_user_profile_photos(
            user_id, offset, PAGE, client_id,
        ))
        .await;
        let page = match page {
            Ok(ChatPhotos::ChatPhotos(page)) => page,
            // What is known already is better than an error.
            Err(_) => break,
        };
        let is_last = page.photos.is_empty();
        own.extend(page.photos);
        if is_last || own.len() >= page.total_count as usize {
            break;
        }
    }
    let first = info.personal_photo.into_iter().chain(info.photo);
    Ok(first.chain(own).chain(info.public_photo).collect())
}

/// Earlier photos of a group are in the messages about their change.
async fn with_history(current: Option<ChatPhoto>, chat_id: i64) -> Vec<ChatPhoto> {
    let found = functions::search_chat_messages(
        chat_id,
        None,
        String::new(),
        None,
        0,
        0,
        PAGE,
        Some(SearchMessagesFilter::ChatPhoto),
        tdlib::client_id(),
    )
    .await;
    let messages = match found {
        Ok(FoundChatMessages::FoundChatMessages(found)) => found.messages,
        Err(_) => Vec::new(),
    };
    let earlier = messages
        .into_iter()
        .filter_map(|message| match message.content {
            MessageContent::MessageChatChangePhoto(change) => Some(change.photo),
            _ => None,
        });
    current.into_iter().chain(earlier).collect()
}

fn drop_repeated<T>(photos: &mut Vec<T>, id: impl Fn(&T) -> i64) {
    let mut seen = Vec::new();
    photos.retain(|photo| {
        let is_new = !seen.contains(&id(photo));
        seen.push(id(photo));
        is_new
    });
}

fn item(photo: &ChatPhoto) -> Option<Item> {
    Some(Item {
        id: photo.id,
        media: media(photo)?,
        caption: String::new(),
        date: photo.added_date,
        sender: None,
        can_save: true,
    })
}

pub fn media(photo: &ChatPhoto) -> Option<Media> {
    let biggest = photo.sizes.last()?;
    let natural = natural_size(&photo.sizes, photo.minithumbnail.as_ref());
    let size = media_size(natural.0, natural.1);
    let (kind, file) = match &photo.animation {
        Some(animation) => (MediaKind::Animation, &animation.file),
        None => (MediaKind::Photo, &biggest.photo),
    };
    Some(Media {
        image: photo_size_for(&photo.sizes, size.0).map(|size| size.photo.clone()),
        mini: mini(photo.minithumbnail.as_ref()),
        natural,
        ..base(kind, size, file)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_photo_is_listed_once() {
        let mut photos = vec![3, 3, 2, 1, 2];
        drop_repeated(&mut photos, |id| *id);
        assert_eq!(photos, [3, 2, 1]);
    }
}
