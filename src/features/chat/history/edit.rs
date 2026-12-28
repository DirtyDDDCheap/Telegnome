//! Which message an edit changes; the composer does the rest.

use super::*;
use crate::components::composer::{EditTarget, MediaTarget};
use crate::components::glide::Step;
use crate::features::article;
use crate::features::picker::favorites;
use crate::modules::media_edits;

impl MessageHistory {
    /// Arrow up in the empty composer.
    pub(super) fn edit_last(&self, sender: &ComponentSender<Self>) {
        // The user's last message isn't loaded after a jump to older ones.
        if self.has_newer || self.selection.is_some() {
            return self.glide.step(Step::LineUp);
        }
        let last = (0..self.messages.len())
            .rev()
            .filter_map(|position| self.row_at(position))
            .find(MessageRow::can_edit);
        if let Some(row) = last {
            let id = self.captioned(row.id).map_or(row.id, |row| row.id);
            self.start_edit(id, sender);
        } else {
            self.glide.step(Step::LineUp);
        }
    }

    /// Keeps the file that the message has, though a new one is on its way.
    pub(super) fn cancel_edit(&mut self, message_id: i64, sender: &ComponentSender<Self>) {
        let Some(chat_id) = self.chat_id else {
            return;
        };
        let mut ids = self.album_ids(message_id).into_iter();
        let Some(edited) = ids.find(|id| media_edits::is_running(chat_id, *id)) else {
            return;
        };
        let (input, output) = (
            sender.input_sender().clone(),
            sender.output_sender().clone(),
        );
        relm4::spawn_local(async move {
            if let Err(error) = media_edits::cancel(chat_id, edited).await {
                output.emit(HistoryOutput::Toast(error.message));
            }
            input.emit(HistoryMsg::MediaEditChanged {
                chat_id,
                message_id: edited,
            });
        });
    }

    pub(super) fn toggle_favorite(&self, message_id: i64, sender: &ComponentSender<Self>) {
        let Some(media) = self.media_of(message_id) else {
            return;
        };
        let output = sender.output_sender().clone();
        relm4::spawn_local(async move {
            output.emit(HistoryOutput::Toast(
                match favorites::toggle(media.file).await {
                    Ok(true) => gettext("Sticker added to Favorites"),
                    Ok(false) => gettext("Sticker removed from Favorites"),
                    Err(error) => error.message,
                },
            ));
        });
    }

    pub(super) fn start_edit(&self, message_id: i64, sender: &ComponentSender<Self>) {
        let (Some(chat_id), Some((_, clicked))) = (
            self.chat_id,
            self.find_row(message_id).filter(|(_, row)| row.can_edit()),
        ) else {
            return;
        };
        let row = self
            .captioned(message_id)
            .unwrap_or_else(|| clicked.clone());
        let is_document = clicked
            .media
            .as_ref()
            .is_some_and(|media| media.kind == MediaKind::Document);
        let target = EditTarget {
            message_id: row.id,
            text: row.formatted.unwrap_or_default(),
            summary: row.summary,
            is_caption: clicked.media.is_some(),
            is_text_above: row.is_text_above,
            image: clicked.media.and_then(Media::into_preview),
            media: Some(MediaTarget {
                message_id,
                caption: clicked.formatted.unwrap_or_default(),
                is_document,
            }),
            rich: row.rich.map(|rich| Box::new((*rich.shown()).clone())),
        };

        // Telegram allows it only for a while after sending.
        sender.oneshot_command(async move {
            match can_edit(chat_id, target).await {
                Ok(Some(target)) => HistoryCmd::Edit {
                    chat_id,
                    target: Box::new(target),
                },
                Ok(None) => HistoryCmd::Notice(gettext("This message can't be edited anymore")),
                Err(error) => HistoryCmd::Notice(error.message),
            }
        });
    }
}

async fn can_edit(
    chat_id: i64,
    target: EditTarget,
) -> Result<Option<EditTarget>, tdlib_rs::types::Error> {
    let text = delete::properties(chat_id, target.message_id).await?;
    if !text.can_be_edited {
        return Ok(None);
    }
    let can_edit_media = match &target.media {
        Some(media) if media.message_id != target.message_id => {
            delete::properties(chat_id, media.message_id)
                .await?
                .can_edit_media
        }
        _ => text.can_edit_media,
    };
    let rich = match target.rich {
        Some(rich) if !rich.is_full => {
            let request =
                functions::get_full_rich_message(chat_id, target.message_id, tdlib::client_id());
            let enums::RichMessage::RichMessage(full) = request.await?;
            Some(Box::new(full))
        }
        rich => rich,
    };
    if rich.as_ref().is_some_and(|rich| !article::can_edit(rich)) {
        let message = gettext("This message has parts that can't be edited here");
        return Err(tdlib_rs::types::Error { code: 0, message });
    }
    Ok(Some(EditTarget {
        media: target.media.filter(|_| can_edit_media),
        rich,
        ..target
    }))
}
