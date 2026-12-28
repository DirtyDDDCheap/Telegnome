//! New files on their way into messages that were sent before.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use tdlib_rs::enums::{InputFile, InputMessageContent, Message, MessageContent};
use tdlib_rs::functions;
use tdlib_rs::types::{
    Error, File, InputAnimation, InputAudio, InputDocument, InputFileId, InputMessageAnimation,
    InputMessageAudio, InputMessageDocument, InputMessagePhoto, InputMessageVideo, InputPhoto,
    InputVideo, Photo, PhotoSize,
};

use crate::libs::tdlib::client_id;

type Key = (i32, i64, i64);

/// The number of the edit that runs, by client, chat and message.
static RUNNING: Mutex<BTreeMap<Key, u64>> = Mutex::new(BTreeMap::new());

static NEXT: AtomicU64 = AtomicU64::new(0);

fn running<T>(read: impl FnOnce(&mut BTreeMap<Key, u64>) -> T) -> T {
    read(
        &mut RUNNING
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()),
    )
}

#[derive(Debug)]
pub struct Running {
    key: Key,
    number: u64,
}

impl Running {
    /// Whether it ran to its end: it may have been canceled, or replaced by a newer one.
    pub fn finish(self) -> bool {
        running(|all| {
            let is_current = all.get(&self.key) == Some(&self.number);
            if is_current {
                all.remove(&self.key);
            }
            is_current
        })
    }
}

pub fn begin(chat_id: i64, message_id: i64) -> Running {
    let key = (client_id(), chat_id, message_id);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    running(|all| all.insert(key, number));
    Running { key, number }
}

pub fn is_running(chat_id: i64, message_id: i64) -> bool {
    running(|all| all.contains_key(&(client_id(), chat_id, message_id)))
}

/// TDLib has no request for this, but a new edit cancels the one that runs. This one gives the
/// message the file that it has, which Telegram takes for no change.
pub async fn cancel(chat_id: i64, message_id: i64) -> Result<(), Error> {
    let client = client_id();
    running(|all| all.remove(&(client, chat_id, message_id)));
    let Message::Message(message) = functions::get_message(chat_id, message_id, client).await?;
    if let Some(content) = same_content(message.content) {
        functions::edit_message_media(chat_id, message_id, content, client).await?;
    }
    Ok(())
}

fn same_content(content: MessageContent) -> Option<InputMessageContent> {
    Some(match content {
        MessageContent::MessagePhoto(it) => {
            InputMessageContent::InputMessagePhoto(InputMessagePhoto {
                photo: same_photo(&it.photo)?,
                caption: Some(it.caption),
                show_caption_above_media: it.show_caption_above_media,
                self_destruct_type: None,
                has_spoiler: it.has_spoiler,
            })
        }
        MessageContent::MessageVideo(it) => {
            InputMessageContent::InputMessageVideo(InputMessageVideo {
                video: InputVideo {
                    video: same_file(&it.video.video),
                    thumbnail: None,
                    cover: it
                        .cover
                        .as_ref()
                        .and_then(biggest)
                        .map(|it| same_file(&it.photo)),
                    start_timestamp: it.start_timestamp,
                    added_sticker_file_ids: Vec::new(),
                    duration: it.video.duration,
                    width: it.video.width,
                    height: it.video.height,
                    supports_streaming: it.video.supports_streaming,
                },
                caption: Some(it.caption),
                show_caption_above_media: it.show_caption_above_media,
                self_destruct_type: None,
                has_spoiler: it.has_spoiler,
            })
        }
        MessageContent::MessageAnimation(it) => {
            InputMessageContent::InputMessageAnimation(InputMessageAnimation {
                animation: InputAnimation {
                    animation: same_file(&it.animation.animation),
                    thumbnail: None,
                    added_sticker_file_ids: Vec::new(),
                    duration: it.animation.duration,
                    width: it.animation.width,
                    height: it.animation.height,
                },
                caption: Some(it.caption),
                show_caption_above_media: it.show_caption_above_media,
                has_spoiler: it.has_spoiler,
            })
        }
        MessageContent::MessageDocument(it) => {
            InputMessageContent::InputMessageDocument(InputMessageDocument {
                document: InputDocument {
                    document: same_file(&it.document.document),
                    thumbnail: None,
                    disable_content_type_detection: true,
                },
                caption: Some(it.caption),
            })
        }
        MessageContent::MessageAudio(it) => {
            InputMessageContent::InputMessageAudio(InputMessageAudio {
                audio: InputAudio {
                    audio: same_file(&it.audio.audio),
                    album_cover_thumbnail: None,
                    duration: it.audio.duration,
                    title: it.audio.title,
                    performer: it.audio.performer,
                },
                caption: Some(it.caption),
            })
        }
        _ => return None,
    })
}

fn same_photo(photo: &Photo) -> Option<InputPhoto> {
    let size = biggest(photo)?;
    Some(InputPhoto {
        photo: same_file(&size.photo),
        thumbnail: None,
        video: None,
        added_sticker_file_ids: Vec::new(),
        width: size.width,
        height: size.height,
    })
}

fn biggest(photo: &Photo) -> Option<&PhotoSize> {
    let sizes = photo.sizes.iter();
    sizes.max_by_key(|size| size.width * size.height)
}

fn same_file(file: &File) -> InputFile {
    InputFile::Id(InputFileId { id: file.id })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_canceled_edit_does_not_finish() {
        let edit = begin(1, 10);
        assert!(is_running(1, 10));
        running(|all| all.remove(&edit.key));
        assert!(!is_running(1, 10));
        assert!(!edit.finish());
    }

    #[test]
    fn a_canceled_edit_leaves_the_next_one_alone() {
        let first = begin(1, 30);
        running(|all| all.remove(&first.key));
        let second = begin(1, 30);
        assert!(!first.finish());
        assert!(second.finish());
    }

    #[test]
    fn a_newer_edit_replaces_the_older() {
        let (older, newer) = (begin(1, 20), begin(1, 20));
        assert!(!older.finish());
        assert!(is_running(1, 20));
        assert!(newer.finish());
        assert!(!is_running(1, 20));
    }
}
