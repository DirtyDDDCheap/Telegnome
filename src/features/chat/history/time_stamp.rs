//! Times in a text, such as 1:23: they play the video or song that the text is about.

use std::time::Duration;

use super::*;
use crate::components::links;
use crate::features::media::viewer;
use crate::features::player::{self, Origin};
use crate::modules::message_body::MessageBody;

/// The id of the message with the text, and the seconds.
pub(super) type Stamp = (i64, i32);

fn is_playable(media: &Media) -> bool {
    matches!(
        media.kind,
        MediaKind::Video | MediaKind::Audio | MediaKind::VoiceNote | MediaKind::VideoNote
    )
}

impl MessageHistory {
    /// The message's own media comes first, then that of its link, then that of the message it
    /// replies to.
    pub(super) fn play_at(
        &self,
        (message_id, seconds): Stamp,
        root: &gtk::Overlay,
        sender: &ComponentSender<Self>,
    ) {
        let start = Duration::from_secs(u64::try_from(seconds).unwrap_or(0));
        let own = self.album_rows(message_id).into_iter().find_map(|row| {
            let media = row.media.filter(is_playable)?;
            Some((row.chat_id, row.id, media, row.plain))
        });
        if let Some((chat_id, id, media, caption)) = own {
            return self.play_media(chat_id, id, &media, &caption, start, root);
        }
        let Some((_, row)) = self.find_row(message_id) else {
            return;
        };
        if let Some(link) = row.link {
            match &link.media {
                Some(media) if media.kind == MediaKind::Video => {
                    return viewer::present_page_at(root, media.clone(), start);
                }
                Some(media) if media.kind == MediaKind::Embed => {
                    let url = links::at_time(&link.url, seconds);
                    return if link.skips_question {
                        links::launch(root, &url);
                    } else {
                        links::ask_to_open(root, &url);
                    };
                }
                _ => {}
            }
        }
        if let Some(reply) = row.reply {
            let request =
                functions::get_message(reply.chat_id, reply.message_id, tdlib::client_id());
            sender.oneshot_command(async move {
                match call(request).await {
                    Ok(enums::Message::Message(message)) => HistoryCmd::PlayAt {
                        message: Box::new(message),
                        start,
                    },
                    Err(_) => HistoryCmd::Done,
                }
            });
        }
    }

    pub(super) fn play_message_at(&self, message: &Message, start: Duration, root: &gtk::Overlay) {
        let media = media::media_of(&message.content).filter(is_playable);
        if let Some(media) = media {
            let caption = MessageBody::of(&message.content).caption_text();
            let caption = caption.unwrap_or_default();
            self.play_media(message.chat_id, message.id, &media, &caption, start, root);
        }
    }

    fn play_media(
        &self,
        chat_id: i64,
        message_id: i64,
        media: &Media,
        caption: &str,
        start: Duration,
        root: &gtk::Overlay,
    ) {
        if media.kind == MediaKind::Video {
            return viewer::present_at(root, chat_id, message_id, media, caption, Some(start));
        }
        let origin = Origin {
            chat_id,
            message_id,
            topic: self.thread.as_ref().map(|thread| thread.topic()),
        };
        player::play_at(media, Some(origin), start);
    }
}
