use std::borrow::Cow;

use gettextrs::{gettext, ngettext};
use tdlib_rs::enums::{
    CallDiscardReason, ChatTheme, MessageContent, MessageSender, MessageSendingState, PaidMedia,
};
use tdlib_rs::types::{Audio, Chat, FormattedText, Message, MessageCall};

use crate::libs::format::{format_price, format_timer};
use crate::modules::{rich_message, rich_text};

/// What became of a message the user sent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Receipt {
    /// It came in, or its mark is elsewhere.
    #[default]
    None,
    Pending,
    Sent,
    Read,
    Failed,
}

pub fn receipt(chat: &Chat, message: &Message) -> Receipt {
    if !message.is_outgoing {
        return Receipt::None;
    }

    match message.sending_state {
        Some(MessageSendingState::Pending(_)) => Receipt::Pending,
        Some(MessageSendingState::Failed(_)) => Receipt::Failed,
        None if message.id <= chat.last_read_outbox_message_id => Receipt::Read,
        None => Receipt::Sent,
    }
}

/// What a message says, mapped once from its content: previews, captions, notifications
/// and rows all derive from it.
pub enum MessageBody<'a> {
    /// Owned for a rich message, whose text is made from its blocks.
    Text(Cow<'a, FormattedText>),
    Media {
        label: String,
        caption: &'a FormattedText,
    },
    Service(String),
}

/// `None` for messages whose text can't stand above the media.
pub fn is_text_above(content: &MessageContent) -> Option<bool> {
    match content {
        MessageContent::MessagePhoto(photo) => Some(photo.show_caption_above_media),
        MessageContent::MessageVideo(video) => Some(video.show_caption_above_media),
        MessageContent::MessageAnimation(animation) => Some(animation.show_caption_above_media),
        MessageContent::MessagePaidMedia(paid) => Some(paid.show_caption_above_media),
        _ => None,
    }
}

impl<'a> MessageBody<'a> {
    pub fn of(content: &'a MessageContent) -> Self {
        let media = |label: String, caption| MessageBody::Media { label, caption };
        match content {
            MessageContent::MessageText(m) => MessageBody::Text(Cow::Borrowed(&m.text)),
            MessageContent::MessageRichMessage(m) => {
                MessageBody::Text(Cow::Owned(rich_message::flatten(&m.message.blocks)))
            }
            MessageContent::MessagePhoto(m) => media(gettext("Photo"), &m.caption),
            MessageContent::MessageVideo(m) => media(gettext("Video"), &m.caption),
            MessageContent::MessageDocument(m) => {
                let name = Some(m.document.file_name.clone()).filter(|name| !name.is_empty());
                media(name.unwrap_or_else(|| gettext("File")), &m.caption)
            }
            MessageContent::MessageAnimation(m) => media(gettext("GIF"), &m.caption),
            MessageContent::MessageAudio(m) => media(song_name(&m.audio), &m.caption),
            MessageContent::MessageVoiceNote(m) => media(gettext("Voice message"), &m.caption),
            MessageContent::MessagePaidMedia(m) => media(paid_label(&m.media), &m.caption),
            other => MessageBody::Service(service_text(other)),
        }
    }

    /// One line without what is hidden: the text, the media kind or name with its caption, or the service text.
    pub fn summary(&self) -> String {
        match self {
            MessageBody::Text(text) => rich_text::without_spoilers(text).text,
            MessageBody::Media { label, caption } if caption.text.is_empty() => label.clone(),
            MessageBody::Media { label, caption } => {
                format!("{label}, {}", rich_text::without_spoilers(caption).text)
            }
            MessageBody::Service(text) => text.clone(),
        }
    }

    pub fn caption_text(&self) -> Option<String> {
        self.caption()
            .filter(|caption| !caption.text.is_empty())
            .map(|caption| rich_text::without_spoilers(caption).text)
    }

    /// [`MessageBody::summary`] with its formatting.
    pub fn formatted_summary(&self) -> FormattedText {
        match self {
            MessageBody::Text(text) => text.clone().into_owned(),
            MessageBody::Media { label, caption } => {
                rich_text::join([plain(label.clone()), (*caption).clone()], ", ")
            }
            MessageBody::Service(text) => plain(text.clone()),
        }
    }

    /// The text or caption with its formatting; `None` when there is none.
    pub fn formatted(&self) -> Option<&FormattedText> {
        let text = match self {
            MessageBody::Text(text) => Some(text.as_ref()),
            body => body.caption(),
        };
        text.filter(|text| !text.text.is_empty())
    }

    pub fn caption(&self) -> Option<&'a FormattedText> {
        match self {
            MessageBody::Media { caption, .. } => Some(caption),
            _ => None,
        }
    }
}

/// "Photo", or how many there are.
fn paid_label(media: &[PaidMedia]) -> String {
    let has_video = media.iter().any(|it| match it {
        PaidMedia::Video(_) => true,
        PaidMedia::Preview(preview) => preview.duration > 0,
        PaidMedia::Photo(_) | PaidMedia::Unsupported => false,
    });
    let count = media.len() as u32;
    match (has_video, count) {
        (false, 0 | 1) => gettext("Photo"),
        (true, 0 | 1) => gettext("Video"),
        (false, _) => ngettext("{count} Photo", "{count} Photos", count),
        (true, _) => ngettext("{count} Video", "{count} Videos", count),
    }
    .replace("{count}", &count.to_string())
}

/// "Artist – Title", or the file's name.
pub fn song_name(audio: &Audio) -> String {
    match (audio.performer.is_empty(), audio.title.is_empty()) {
        (_, true) if audio.file_name.is_empty() => gettext("Audio"),
        (_, true) => audio.file_name.clone(),
        (true, false) => audio.title.clone(),
        (false, false) => format!("{} – {}", audio.performer, audio.title),
    }
}

pub fn plain(text: String) -> FormattedText {
    FormattedText {
        text,
        entities: Vec::new(),
    }
}

/// [`message_text`] with what only the message knows: who called.
pub fn text_of(message: &Message) -> String {
    match &message.content {
        MessageContent::MessageCall(call) => call_title(call, message.is_outgoing),
        content => message_text(content),
    }
}

/// [`text_of`] with its formatting.
pub fn formatted_of(message: &Message) -> FormattedText {
    match &message.content {
        MessageContent::MessageCall(_) => plain(text_of(message)),
        content => MessageBody::of(content).formatted_summary(),
    }
}

pub fn call_title(call: &MessageCall, is_outgoing: bool) -> String {
    match (&call.discard_reason, is_outgoing, call.is_video) {
        (CallDiscardReason::Declined, _, false) => gettext("Declined Call"),
        (CallDiscardReason::Declined, _, true) => gettext("Declined Video Call"),
        (CallDiscardReason::Missed, true, false) => gettext("Cancelled Call"),
        (CallDiscardReason::Missed, true, true) => gettext("Cancelled Video Call"),
        (CallDiscardReason::Missed, false, false) => gettext("Missed Call"),
        (CallDiscardReason::Missed, false, true) => gettext("Missed Video Call"),
        (_, true, false) => gettext("Outgoing Call"),
        (_, true, true) => gettext("Outgoing Video Call"),
        (_, false, false) => gettext("Incoming Call"),
        (_, false, true) => gettext("Incoming Video Call"),
    }
}

pub fn message_text(content: &MessageContent) -> String {
    MessageBody::of(content).summary()
}

fn service_text(content: &MessageContent) -> String {
    match content {
        MessageContent::MessageVideoNote(_) => gettext("Video message"),
        MessageContent::MessageSticker(m) => {
            gettext("{emoji} Sticker").replace("{emoji}", &m.sticker.emoji)
        }
        MessageContent::MessageLocation(_) => gettext("Location"),
        MessageContent::MessageLiveLocation(_) => gettext("Live Location"),
        MessageContent::MessageContact(m) => gettext("Contact: {name}").replace(
            "{name}",
            format!("{} {}", m.contact.first_name, m.contact.last_name).trim(),
        ),
        MessageContent::MessagePoll(m) => {
            gettext("Poll: {question}").replace("{question}", &m.poll.question.text)
        }
        MessageContent::MessageAnimatedEmoji(m) => m.emoji.clone(),
        MessageContent::MessageDice(m) => m.emoji.clone(),
        MessageContent::MessageCall(m) if m.is_video => gettext("Video call"),
        MessageContent::MessageCall(_) => gettext("Call"),
        MessageContent::MessageVenue(_) => gettext("Location"),
        MessageContent::MessageStory(_) => gettext("Story"),
        MessageContent::MessageGame(m) => format!("🎮 {}", m.game.title),
        MessageContent::MessageInvoice(m) => m.product_info.title.clone(),
        MessageContent::MessageChecklist(m) => format!("☑️ {}", m.list.title.text),
        MessageContent::MessageGameScore(m) => {
            gettext("Scored {score} in the game").replace("{score}", &m.score.to_string())
        }
        MessageContent::MessageChecklistTasksDone(m) if m.marked_as_done_task_ids.is_empty() => {
            let count = m.marked_as_not_done_task_ids.len() as u32;
            ngettext(
                "Marked {count} task as not done",
                "Marked {count} tasks as not done",
                count,
            )
            .replace("{count}", &count.to_string())
        }
        MessageContent::MessageChecklistTasksDone(m) => {
            let count = m.marked_as_done_task_ids.len() as u32;
            ngettext(
                "Marked {count} task as done",
                "Marked {count} tasks as done",
                count,
            )
            .replace("{count}", &count.to_string())
        }
        MessageContent::MessageChecklistTasksAdded(m) => {
            let names: Vec<String> = (m.tasks.iter())
                .map(|task| format!("“{}”", task.text.text))
                .collect();
            ngettext(
                "Added a new task {names}",
                "Added new tasks {names}",
                names.len() as u32,
            )
            .replace("{names}", &names.join(", "))
        }
        MessageContent::MessagePaymentSuccessful(m) => {
            let price = format_price(m.total_amount, &m.currency);
            if m.invoice_name.is_empty() {
                gettext("You have successfully transferred {price}")
            } else {
                gettext("You have successfully transferred {price} for {name}")
                    .replace("{name}", &m.invoice_name)
            }
            .replace("{price}", &price)
        }
        MessageContent::MessagePaymentRefunded(m) => gettext("Refunded {price}")
            .replace("{price}", &format_price(m.total_amount, &m.currency)),
        MessageContent::MessageExpiredPhoto | MessageContent::MessageExpiredVideo => {
            gettext("Expired media")
        }
        MessageContent::MessagePinMessage(_) => gettext("Pinned a message"),
        MessageContent::MessageChatAddMembers(_)
        | MessageContent::MessageChatJoinByLink
        | MessageContent::MessageChatJoinByRequest => gettext("Joined the group"),
        MessageContent::MessageChatJoinFromCommunity(_) => {
            gettext("Joined the group via community")
        }
        MessageContent::MessageChatAddedToCommunity(_) => gettext("Added to a community"),
        MessageContent::MessageChatRemovedFromCommunity => gettext("Removed from a community"),
        MessageContent::MessageChatDeleteMember(_) => gettext("Left the group"),
        MessageContent::MessageChatChangeTitle(m) => {
            gettext("Renamed the group to {title}").replace("{title}", &m.title)
        }
        MessageContent::MessageChatChangePhoto(_) => gettext("Changed the group photo"),
        MessageContent::MessageForumTopicCreated(m) => {
            gettext("The topic “{name}” was created").replace("{name}", &m.name)
        }
        MessageContent::MessageForumTopicEdited(m) if m.name.is_empty() => {
            gettext("Changed the topic icon")
        }
        MessageContent::MessageForumTopicEdited(m) => {
            gettext("Renamed the topic to “{name}”").replace("{name}", &m.name)
        }
        MessageContent::MessageForumTopicIsClosedToggled(m) if m.is_closed => {
            gettext("Closed the topic")
        }
        MessageContent::MessageForumTopicIsClosedToggled(_) => gettext("Reopened the topic"),
        MessageContent::MessageForumTopicIsHiddenToggled(m) if m.is_hidden => {
            gettext("Hid the General topic")
        }
        MessageContent::MessageForumTopicIsHiddenToggled(_) => gettext("Showed the General topic"),
        MessageContent::MessageChatSetBackground(_) => gettext("Set a new wallpaper for this chat"),
        MessageContent::MessageChatSetTheme(m) => match &m.theme {
            Some(ChatTheme::Emoji(theme)) => {
                gettext("Changed the chat theme to {name}").replace("{name}", &theme.name)
            }
            Some(ChatTheme::Gift(_)) => gettext("Changed the chat theme"),
            None => gettext("Disabled the chat theme"),
        },
        MessageContent::MessageChatSetMessageAutoDeleteTime(m)
            if m.message_auto_delete_time == 0 =>
        {
            gettext("Disabled the auto-delete timer")
        }
        MessageContent::MessageChatSetMessageAutoDeleteTime(m) => {
            gettext("Set messages to auto-delete after {time}")
                .replace("{time}", &format_timer(m.message_auto_delete_time))
        }
        MessageContent::MessageContactRegistered => gettext("Joined Telegram"),
        MessageContent::MessageScreenshotTaken => gettext("Took a screenshot"),
        MessageContent::MessageGift(_) | MessageContent::MessageUpgradedGift(_) => gettext("Gift"),
        MessageContent::MessageVideoChatStarted(_) => gettext("Video chat started"),
        MessageContent::MessageVideoChatEnded(_) => gettext("Video chat ended"),
        _ => gettext("Unsupported message"),
    }
}

/// Longest text a one-line label (preview, quote, composer bar) gets.
const SNIPPET_CHARS: usize = 100;

/// The start of `text` on one line, for single-line ellipsized labels. Pango shapes a
/// label's whole text to measure it, even when only one line shows, so feeding a long
/// post to a preview label costs milliseconds on every resize frame.
pub fn snippet(text: &str) -> String {
    start_of(text, SNIPPET_CHARS)
}

pub fn formatted_snippet(text: &FormattedText) -> FormattedText {
    rich_text::one_line(&rich_text::without_spoilers(text), SNIPPET_CHARS)
}

/// The same for the chat list's two-line previews.
pub fn two_line_snippet(text: &FormattedText) -> FormattedText {
    rich_text::one_line(&rich_text::without_spoilers(text), 2 * SNIPPET_CHARS)
}

fn start_of(text: &str, max_chars: usize) -> String {
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
        if line.len() >= max_chars * 4 {
            break;
        }
    }
    match line.char_indices().nth(max_chars) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    }
}

/// Stable id of a message author, a user or a chat (channel posts, anonymous admins).
pub fn sender_key(sender: &MessageSender) -> i64 {
    match sender {
        MessageSender::User(s) => s.user_id,
        MessageSender::Chat(s) => s.chat_id,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tdlib_rs::types::{Document, File, MessageAudio, MessageDocument};

    fn song(performer: &str, title: &str) -> String {
        message_text(&MessageContent::MessageAudio(MessageAudio {
            audio: Audio {
                duration: 0,
                title: title.into(),
                performer: performer.into(),
                file_name: "a.mp3".into(),
                mime_type: String::new(),
                album_cover_minithumbnail: None,
                album_cover_thumbnail: None,
                external_album_covers: Vec::new(),
                audio: File::default(),
            },
            caption: plain(String::new()),
        }))
    }

    #[test]
    fn songs_and_files_go_by_their_names() {
        assert_eq!(song("Band", "Song"), "Band – Song");
        assert_eq!(song("", "Song"), "Song");
        assert_eq!(song("Band", ""), "a.mp3");

        let file = message_text(&MessageContent::MessageDocument(MessageDocument {
            document: Document {
                file_name: "report.pdf".into(),
                mime_type: String::new(),
                minithumbnail: None,
                thumbnail: None,
                document: File::default(),
            },
            caption: plain(String::new()),
        }));
        assert_eq!(file, "report.pdf");
    }
}
