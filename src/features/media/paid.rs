//! Photos and videos that a channel or bot sells.

use gettextrs::gettext;
use tdlib_rs::enums::{MessageContent, PaidMedia};
use tdlib_rs::types::File;

use super::sizes::media_size;
use super::{Media, MediaKind, base, mini, photo_media, video_media};
use crate::libs::format::{STARS, format_price};

/// For what comes without a size.
const UNKNOWN_SIZE: (i32, i32) = (320, 320);

/// Empty for other messages. What isn't bought yet is a [`MediaKind::Locked`].
pub fn media_in(content: &MessageContent) -> Vec<Media> {
    match content {
        MessageContent::MessagePaidMedia(m) => m.media.iter().filter_map(media_of).collect(),
        _ => Vec::new(),
    }
}

fn media_of(paid: &PaidMedia) -> Option<Media> {
    match paid {
        PaidMedia::Photo(it) => photo_media(&it.photo),
        PaidMedia::Video(it) => {
            let cover = it.cover.as_ref().and_then(photo_media);
            let mut media = video_media(&it.video);
            if let Some(cover) = cover {
                (media.image, media.mini) = (cover.image, cover.mini);
            }
            Some(media)
        }
        PaidMedia::Preview(it) => {
            let has_size = it.width > 0 && it.height > 0;
            let (width, height) = if has_size {
                (it.width, it.height)
            } else {
                UNKNOWN_SIZE
            };
            let size = media_size(width, height);
            Some(Media {
                mini: mini(it.minithumbnail.as_ref()),
                duration: it.duration,
                ..base(MediaKind::Locked, size, &File::default())
            })
        }
        PaidMedia::Unsupported => None,
    }
}

/// Puts on the first one what they cost, or that they are bought. `is_seller` when the user's
/// channel sells them.
pub fn mark(media: &mut [Media], content: &MessageContent, is_seller: bool) {
    let (Some(first), MessageContent::MessagePaidMedia(paid)) = (media.first_mut(), content) else {
        return;
    };
    first.badge = if first.kind == MediaKind::Locked || is_seller {
        format_price(paid.star_count, STARS)
    } else {
        gettext("Purchased")
    };
}

pub fn unavailable() -> String {
    gettext("Telegnome doesn't support payments. Please use an official Telegram app.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tdlib_rs::types::{FormattedText, MessagePaidMedia, PaidMediaPreview};

    fn locked(duration: i32) -> PaidMedia {
        PaidMedia::Preview(PaidMediaPreview {
            width: 0,
            height: 0,
            duration,
            minithumbnail: None,
        })
    }

    #[test]
    fn what_is_not_bought_is_locked_and_has_a_price() {
        let content = MessageContent::MessagePaidMedia(MessagePaidMedia {
            star_count: 50,
            media: vec![locked(0), locked(15), PaidMedia::Unsupported],
            caption: FormattedText::default(),
            show_caption_above_media: false,
        });
        let mut media = media_in(&content);
        mark(&mut media, &content, false);
        assert_eq!(media.len(), 2);
        assert!(media.iter().all(|it| it.kind == MediaKind::Locked));
        assert!(media.iter().all(|it| it.size.0 > 0 && it.size.1 > 0));
        assert_eq!(media[0].badge, "50 Stars");
        assert!(media[1].badge.is_empty());
    }
}
