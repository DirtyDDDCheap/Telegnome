//! Changing a sent message: its text, or its caption and its file.

use std::path::PathBuf;

use relm4::gtk::gio;
use tdlib_rs::functions;
use tdlib_rs::types::{Error, FormattedText, RichMessage};

use super::attach::{file_content, is_photo, is_video, unreadable};
use super::drafts::parse_markdown;
use super::text_content;
use crate::features::media::Preview;
use crate::modules::media_edits::{self, Running};

/// The message to edit, as the history knows it.
#[derive(Clone, Debug)]
pub struct EditTarget {
    pub message_id: i64,
    /// The text or the caption.
    pub text: FormattedText,
    pub summary: String,
    pub image: Option<Preview>,
    pub is_caption: bool,
    /// Whether the text stands above the media, where it can.
    pub is_text_above: Option<bool>,
    /// `None` when Telegram doesn't let the file change.
    pub media: Option<MediaTarget>,
    /// Set for an article, which has its own editor.
    pub rich: Option<Box<RichMessage>>,
}

/// Where a new file goes. In an album it is the clicked picture, which may be another message
/// than the one with the caption.
#[derive(Clone, Debug, PartialEq)]
pub struct MediaTarget {
    pub message_id: i64,
    /// The message's own caption: a new file replaces it too.
    pub caption: FormattedText,
    pub is_document: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edit {
    /// The text before the edit.
    pub original: FormattedText,
    pub is_caption: bool,
    pub is_text_above: Option<bool>,
    /// Before the edit.
    pub was_text_above: Option<bool>,
    pub media: Option<MediaTarget>,
    pub new_file: Option<PathBuf>,
}

impl Edit {
    /// Marks the message until its new file is there.
    pub fn begin(&self, chat_id: i64) -> Option<Running> {
        let media = self.media.as_ref().filter(|_| self.new_file.is_some())?;
        Some(media_edits::begin(chat_id, media.message_id))
    }

    /// Only a caption may be empty.
    pub fn takes(&self, text: &FormattedText) -> bool {
        !text.text.is_empty() || self.is_caption || self.new_file.is_some()
    }

    pub async fn save(
        self,
        chat_id: i64,
        message_id: i64,
        text: FormattedText,
        client_id: i32,
        running: Option<Running>,
    ) -> Result<(), Error> {
        let is_changed = text != self.original || self.is_text_above != self.was_text_above;
        let is_above = self.is_text_above.unwrap_or_default();
        let text = parse_markdown(text, client_id).await;

        if let (Some(path), Some(media)) = (self.new_file, self.media) {
            let has_text = media.message_id == message_id;
            let caption = if has_text {
                text.clone()
            } else {
                media.caption
            };
            let as_media = (is_photo(&path) || is_video(&path)) && !media.is_document;
            let content =
                gio::spawn_blocking(move || file_content(&path, Some(caption), is_above, as_media))
                    .await;
            let content = content.map_err(|_| unreadable())?;
            let sent =
                functions::edit_message_media(chat_id, media.message_id, content, client_id).await;
            // Whoever canceled it knows.
            if !running.is_none_or(Running::finish) {
                return Ok(());
            }
            sent?;
            if has_text {
                return Ok(());
            }
        }
        if !is_changed {
            return Ok(());
        }
        if !self.is_caption {
            let content = text_content(text, None);
            return functions::edit_message_text(chat_id, message_id, content, client_id)
                .await
                .map(drop);
        }
        functions::edit_message_caption(chat_id, message_id, Some(text), is_above, client_id)
            .await
            .map(drop)
    }
}
