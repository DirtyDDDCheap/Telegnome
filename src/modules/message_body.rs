use std::borrow::Cow;

use gettextrs::gettext;
use relm4::gtk::glib;
use tdlib_rs::enums::{
    CallDiscardReason, ChatTheme, MessageContent, MessageSender, MessageSendingState,
};
use tdlib_rs::types::{Audio, Chat, FormattedText, Message, MessageCall};

use crate::modules::{rich_message, rich_text};

pub const RECEIPT_PENDING: &str = "🕓";
pub const RECEIPT_SENT: &str = "✓";
pub const RECEIPT_READ: &str = "✓✓";
/// The two marks overlap like one glyph: Adwaita Sans has no ✓, and the fallback font's
/// advance leaves a wide gap between them (-0.35 em in Pango units of 1/1024 pt at 12 px).
const RECEIPT_READ_MARKUP: &str = "<span letter_spacing=\"-3200\">✓</span>✓";

/// Pango markup for a label that may hold a receipt: the text escaped, ✓✓ drawn tight.
pub fn receipt_markup(text: &str) -> String {
    glib::markup_escape_text(text).replace(RECEIPT_READ, RECEIPT_READ_MARKUP)
}
pub const RECEIPT_FAILED: &str = "!";

/// Delivery mark for an outgoing message, empty for incoming ones.
pub fn receipt(chat: &Chat, message: &Message) -> &'static str {
    if !message.is_outgoing {
        return "";
    }

    match message.sending_state {
        Some(MessageSendingState::Pending(_)) => RECEIPT_PENDING,
        Some(MessageSendingState::Failed(_)) => RECEIPT_FAILED,
        None if message.id <= chat.last_read_outbox_message_id => RECEIPT_READ,
        None => RECEIPT_SENT,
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
        MessageContent::MessageGame(_) => gettext("Game"),
        MessageContent::MessageInvoice(_) => gettext("Invoice"),
        MessageContent::MessageChecklist(_) => gettext("Checklist"),
        MessageContent::MessagePaidMedia(_) => gettext("Paid media"),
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
    line.chars().take(max_chars).collect()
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
