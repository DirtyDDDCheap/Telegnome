//! One message in the history list: bubble, grouping, day separator and context menu.

pub mod album;
mod album_grid;
mod aside;
pub mod beside;
pub mod bubble_media;
pub mod card;
pub mod checklist;
mod fold;
pub mod link_part;
pub mod offer;
pub mod picking;
mod quote;
pub mod rich;
mod row_layout;
pub mod sample;
pub mod searched;
mod sender_photo;
pub mod stats;
pub mod text_selection;

use self::aside::Aside;
use gettextrs::gettext;
use std::borrow::Cow;
use std::cell::{Cell, OnceCell, RefCell};
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};

use relm4::adw::prelude::*;
use relm4::gtk::{gio, glib, graphene};
use relm4::typed_view::list::RelmListItem;
use relm4::{adw, gtk};
use tdlib_rs::enums::{MessageContent, MessageSchedulingState, MessageSender};
use tdlib_rs::types::{File, FormattedText, TextQuote};

use crate::components::classes::Classes;
use crate::components::custom_emoji::{self, EmojiLabel, Places};
use crate::components::link_card::{LinkCard, LinkCardView};
use crate::components::links;
use crate::components::name_colors;
use crate::components::name_tag;
use crate::components::new_row::{self, part};
use crate::components::spoiler::{self, Hidden};
use crate::components::swipe::Sliding;
use crate::components::text_blocks;
use crate::components::widgets::{add_context_menu_with, animations_enabled};
use crate::features::bot::inline_keyboard::{self, InlineKeyboard};
use crate::features::chat::history::menu::{Clicked, fill_message_menu};
use crate::features::forward;
use crate::features::media::{self, Media, MediaKind, Preview, paid};
use crate::features::reactions::{self, Reaction};
use crate::features::readers;
use crate::features::transcript::{self, Transcript};
use crate::libs::frame_log;
use crate::modules::big_emoji;
use crate::modules::markup;
use crate::modules::media_edits;
use crate::modules::message_body::{self, MessageBody, Receipt};
use crate::modules::notice;
use crate::modules::permissions::is_channel;
use crate::modules::rich_text;
use crate::modules::store::{self, Store};
use album::{Album, AlbumContent};
use bubble_media::MediaContent;
use card::Card;
use link_part::LinkPart;
use picking::{PICK_ACTION, PickMark};
use quote::ReplyQuote;
use rich::{Rich, RichView};
use row_layout::RowLayout;
use sender_photo::{BUBBLE_AVATAR, SenderPhoto};
use stats::{Meta, STATS_ACTION, SharedStats, Stamp, Stats};

/// Messages from one sender closer together than this form one visual group.
const GROUP_GAP_SECONDS: i32 = 300;
/// Space kept free on the far side of a bubble, so it never spans the whole column.
const BUBBLE_FAR_MARGIN: i32 = 64;
const BUBBLE_MAX_WIDTH: i32 = 520;
/// Beside a bubble, for its tail (message_bubble.css).
const BUBBLE_MARGIN: i32 = 8;
/// On the rows of messages that can be answered.
pub const CAN_REPLY_CLASS: &str = "can-reply";
/// Avatars, tails and times line up with the edges of the header's card.
const EDGE_MARGIN: i32 = 16;
const PRESS_DAY_ACTION: &str = "msg.press-day";
/// Takes the id of the message and the seconds.
const PLAY_AT_ACTION: &str = "msg.play-at";
/// The bubble's margin in the CSS.
const TAIL_WIDTH: i32 = 8;
/// See the text label's `width_chars`.
const MIN_WIDTH_CHARS: i32 = 10;
/// Above the first of a sender's messages.
const GROUP_MARGIN: i32 = 8;
/// Covers both the fade and the spring of a new message.
const ARRIVAL_TIME: Duration = Duration::from_millis(500);
/// A sent bubble starts this far left of its place and springs into it.
const SEND_SPRING_OFFSET: i32 = 48;
/// Without bubbles: the space between a row's avatar, text and time.
/// A quote's box reaches into it.
const LIST_SPACING: i32 = 14;
/// The buttons under a message without a bubble that would give them a width.
const LIST_KEYBOARD_WIDTH: i32 = 280;
const LIST_AVATAR: i32 = 36;
/// With bubbles: the space between a row's avatar and its bubble.
const ROW_SPACING: i32 = 6;
/// The widest list of bubbles, and the widest message without them.
const COLUMN_WIDTH: i32 = 800;
/// The rows of a message's text and of what belongs to it. A link's preview is over or under
/// the text, and in a bubble the time is under both.
const LINK_ROW_OVER: i32 = 0;
const TEXT_ROW: i32 = 1;
const LINK_ROW: i32 = 2;
const TIME_ROW_UNDER: i32 = 3;
/// Between a text and its link's preview.
const LINK_GAP: i32 = 4;
/// Shows what is lit in the message now.
pub const LIGHT_ACTION: &str = "row.light";
/// Shows the message's text or its translation, whichever is on.
pub const TEXT_ACTION: &str = "row.text";
/// Of 65535.
const QUOTE_HIGHLIGHT_ALPHA: u16 = 26_000;
/// Of a text whose `text_size` is 15, as the design has it.
const EMOJI_PER_TEXT: f64 = custom_emoji::SIDE as f64 / 15.0;
/// Telegram for macOS counts from its text of 13.
const BIG_EMOJI_PER_TEXT: f64 = 13.0 / 15.0;
/// Of seven emoji and more, which may need several lines.
const SMALLEST_BIG_EMOJI: i32 = 2;

thread_local! {
    static IS_LIST: Cell<bool> = const { Cell::new(false) };
    static TEXT_SIZE: Cell<i32> = const { Cell::new(15) };
    static HAS_BIG_EMOJI: Cell<bool> = const { Cell::new(true) };
}

/// The size of the messages' texts in pixels, and whether emoji alone are larger. Rows in view
/// are to be made again after a change.
pub fn set_text_size(size: i32, has_big_emoji: bool) {
    TEXT_SIZE.set(size);
    HAS_BIG_EMOJI.set(has_big_emoji);
}

/// Without bubbles, as in macOS Telegram's list mode: everybody's messages are on the left
/// under their name and photo, with the time at the right edge. A row keeps the look it was
/// made with, so lists in view need new rows after a change.
pub fn set_list_mode(is_list: bool) {
    IS_LIST.set(is_list);
}

pub fn is_list_mode() -> bool {
    IS_LIST.get()
}

/// Bubbles stay in a column in the middle; a list starts at the left edge and its times are
/// at the right one.
pub fn column_width() -> i32 {
    if IS_LIST.get() {
        i32::MAX
    } else {
        COLUMN_WIDTH
    }
}

/// The side of the user's own messages.
pub fn own_align() -> gtk::Align {
    if IS_LIST.get() {
        gtk::Align::Start
    } else {
        gtk::Align::End
    }
}

#[derive(Clone)]
pub struct MessageRow {
    pub id: i64,
    pub chat_id: i64,
    pub is_outgoing: bool,
    pub sender_key: i64,
    pub sender: MessageSender,
    /// Sender name.
    pub author: String,
    /// Group chats show the author's name and avatar next to incoming bubbles.
    pub shows_author: bool,
    pub reply: Option<Reply>,
    /// "Forwarded from <name>", for messages that were forwarded.
    pub forwarded_from: Option<String>,
    /// The username of the bot whose answer this is.
    pub via_bot: Option<String>,
    pub markup: String,
    /// Plain text for copying: the text, or a media message's caption.
    pub plain: String,
    /// One line describing the message, for reply bars: a caption, "Photo" without one.
    pub summary: String,
    pub media: Option<Media>,
    /// Everything that the message sells; `media` is the first of it.
    pub paid: Vec<Media>,
    pub card: Option<Card>,
    /// Drawn instead of the text.
    pub rich: Option<Rich>,
    /// The preview of a link in the text.
    pub link: Option<LinkCard>,
    /// Shared by the messages of one album; 0 for the others.
    pub album_id: i64,
    /// Set for an album's first message, whose row draws all of it.
    pub album: Option<Album>,
    /// An album's later message: drawn by the first one's row.
    pub is_hidden: bool,
    /// Only tells what happened: one centered line, without its sender beside it.
    pub is_notice: bool,
    /// The caption stands above the media, for messages where it can.
    pub is_text_above: Option<bool>,
    /// The text or caption with its formatting.
    pub formatted: Option<FormattedText>,
    /// How much larger the text is, which has nothing but emoji.
    pub big_emoji: Option<i32>,
    /// Draws the only emoji, see [`custom_emoji::of_single`].
    pub animated_emoji: Option<i64>,
    pub date_unix: i32,
    /// Set while the message waits for its time.
    pub scheduled: Option<MessageSchedulingState>,
    /// Day separator text, also the sticky header while this row is at the top.
    pub day: String,
    pub time: String,
    /// Of the animation that came with the message, or 0.
    pub effect_id: i64,
    pub is_edited: bool,
    /// A voice or video message as text, as far as Telegram recognized it.
    pub transcript: Option<Transcript>,
    pub is_transcript_open: bool,
    pub is_pinned: bool,
    /// The user may pin and unpin messages in this chat.
    pub can_pin: bool,
    pub can_reply: bool,
    /// Protected chats can't forward their messages.
    pub can_forward: bool,
    /// A link can lead to it: in supergroups and channels.
    pub has_link: bool,
    pub can_report: bool,
    /// Of the chat. Shared by its rows: Telegram may tell it after they are made.
    pub offers_statistics: Rc<Cell<bool>>,
    pub receipt: Receipt,
    /// Shows the "Unread messages" line.
    pub starts_unread: bool,
    /// First message of its day: shows the day separator.
    pub starts_day: bool,
    /// First of a sender's consecutive messages: name above, space above.
    pub starts_group: bool,
    /// Last of a sender's consecutive messages: avatar beside it.
    pub ends_group: bool,
    /// Sender photo, downloaded when the row is first shown.
    pub photo: Option<File>,
    /// Telegram name color index of the sender.
    pub accent: i32,
    /// Arrived live (not from history): fades in, and an outgoing one springs in.
    pub arrived: Option<Instant>,
    pub reactions: Vec<Reaction>,
    /// Shared with the bound row, like `highlight`.
    pub stats: SharedStats,
    /// The buttons under a bot's message.
    pub buttons: inline_keyboard::Rows,
    /// The chat allows reactions: the context menu offers a quick row.
    pub can_react: bool,
    /// Lit for a moment after a jump to the message. Shared with the bound row, which shows a
    /// change on [`LIGHT_ACTION`]: replacing the row would cost the list its place.
    pub highlight: Rc<RefCell<Option<Highlight>>>,
    /// Shown instead of the text. Shared with the bound row, which shows a change on
    /// [`TEXT_ACTION`].
    pub translation: SharedTranslation,
}

pub type SharedTranslation = Rc<RefCell<Option<FormattedText>>>;

#[derive(Clone, Debug, PartialEq)]
pub enum Highlight {
    Message,
    /// One message of an album.
    Picture(i64),
    /// A part of the shown text, in bytes.
    Text(Range<usize>),
}

#[derive(Clone)]
pub struct Reply {
    /// The replied message; both are 0 when Telegram doesn't tell.
    pub chat_id: i64,
    pub message_id: i64,
    /// Empty until the replied message is loaded.
    pub author: String,
    /// Whose color the reply has.
    pub sender: Option<MessageSender>,
    pub accent: Option<i32>,
    /// One line with its formatting.
    pub markup: String,
    /// The custom emoji in it.
    pub places: Places,
    /// The part of the message that was quoted, and `markup` shows it.
    pub quote: Option<TextQuote>,
    /// The replied message's picture.
    pub image: Option<Preview>,
}

impl MessageRow {
    /// Later the row only comes back into view, which is no reason to animate it again.
    fn is_new(&self) -> bool {
        self.arrived
            .is_some_and(|arrived| arrived.elapsed() < ARRIVAL_TIME)
    }

    /// Has a text or may have a caption. Telegram has the last word.
    pub fn can_edit(&self) -> bool {
        self.is_outgoing && self.forwarded_from.is_none() && self.formatted.is_some()
    }

    /// Here, or in another chat where the user can write.
    pub fn can_reply_somewhere(&self) -> bool {
        self.can_reply || self.can_forward
    }

    /// The sentence of [`notice::of`], in place of a message.
    pub fn become_notice(&mut self, text: &FormattedText) {
        self.is_notice = true;
        self.shows_author = false;
        (self.can_reply, self.can_forward) = (false, false);
        self.markup = markup::formatted(text);
        self.plain = text.text.clone();
        self.summary = text.text.clone();
    }

    pub fn name_pinned(&mut self, store: &Store, message_id: i64, summary: &str) {
        let text = notice::of_pinned(
            store,
            (&self.sender, self.is_outgoing),
            (message_id, summary),
        );
        self.become_notice(&text);
    }

    pub fn set_content(&mut self, content: &MessageContent) {
        if self.is_notice {
            return;
        }
        let body = MessageBody::of(content);
        self.translation = Rc::default();
        self.summary = body.caption_text().unwrap_or_else(|| body.summary());
        self.paid = paid::media_in(content);
        let is_seller = self.is_from_own_channel();
        paid::mark(&mut self.paid, content, is_seller);
        self.media = (self.paid.first().cloned()).or_else(|| media::media_of(content));
        self.is_text_above = message_body::is_text_above(content);
        self.transcript = Transcript::of(content);
        self.card = Card::of(content, self.is_outgoing);
        self.link = LinkCard::of(content);
        self.rich = Rich::of(content);
        (self.big_emoji, self.animated_emoji) = (None, None);
        if let Some(Card::Call { call, .. }) = &self.card {
            self.summary = message_body::call_title(call, self.is_outgoing);
        }
        if self.media.is_some() {
            let caption = body.caption();
            self.markup = caption.map(markup::formatted).unwrap_or_default();
            self.plain = caption.map(|c| c.text.clone()).unwrap_or_default();
            self.formatted = caption.cloned();
            return;
        }

        if self.card.is_some() {
            self.markup = String::new();
            self.plain = String::new();
            self.formatted = None;
            return;
        }

        self.markup = markup::content(content);
        self.plain = self.summary.clone();
        self.formatted = match (content, body) {
            (MessageContent::MessageAnimatedEmoji(single), _) => {
                let (text, drawn_by) = custom_emoji::of_single(single);
                self.animated_emoji = drawn_by;
                Some(text)
            }
            (_, MessageBody::Text(text)) => Some(text.into_owned()),
            _ => None,
        };
        let is_alone = self.rich.is_none() && self.link.is_none();
        self.big_emoji = self
            .formatted
            .as_ref()
            .filter(|_| is_alone)
            .and_then(big_emoji::scale);
    }

    fn is_from_own_channel(&self) -> bool {
        store::shared().is_some_and(|store| {
            let store = store.borrow();
            let chat = store.chats.get(&self.chat_id);
            chat.is_some_and(|chat| is_channel(chat) && store.can_send(chat))
        })
    }

    /// Recomputes grouping flags against the neighbours; `true` if any changed.
    pub fn regroup(&mut self, previous: Option<&MessageRow>, next: Option<&MessageRow>) -> bool {
        let starts_day = previous.is_none_or(|p| p.day != self.day);
        let starts_group =
            starts_day || self.starts_unread || previous.is_none_or(|p| !p.is_same_group(self));
        let ends_group =
            next.is_none_or(|n| n.starts_unread || n.day != self.day || !self.is_same_group(n));
        let flags = (starts_day, starts_group, ends_group);

        if flags == (self.starts_day, self.starts_group, self.ends_group) {
            return false;
        }
        (self.starts_day, self.starts_group, self.ends_group) = flags;
        true
    }

    /// Sets the row's margins. A sent bubble springs from `SEND_SPRING_OFFSET` to its place;
    /// a spring still running survives the rebind that a sent message's id change causes.
    fn place_row(&self, widgets: &mut MessageRowWidgets, start: i32, end: i32) {
        widgets.row.set_margin_start(start);
        let is_springing = widgets
            .spring
            .as_ref()
            .is_some_and(|spring| spring.state() == adw::AnimationState::Playing);
        if self.is_outgoing && is_springing {
            return;
        }

        widgets.spring = None;
        let is_sent = self.is_outgoing && !self.is_notice;
        if self.is_new() && is_sent && !widgets.is_list && animations_enabled() {
            let from = end + SEND_SPRING_OFFSET;
            widgets.row.set_margin_end(from);
            widgets.spring = Some(send_spring(&widgets.row, from, end));
        } else {
            widgets.row.set_margin_end(end);
        }
    }

    /// Whether the neighbours give both the same look; the messages themselves are the same.
    pub fn is_drawn_as(&self, other: &MessageRow) -> bool {
        (self.starts_day, self.starts_group, self.ends_group)
            == (other.starts_day, other.starts_group, other.ends_group)
            && self.is_hidden == other.is_hidden
            && self.album == other.album
    }

    fn is_same_group(&self, next: &MessageRow) -> bool {
        !self.is_notice
            && !next.is_notice
            && self.sender_key == next.sender_key
            && self.is_outgoing == next.is_outgoing
            && next.date_unix - self.date_unix <= GROUP_GAP_SECONDS
    }

    /// A new file for the message, or for one of its album, is on its way.
    pub fn gets_new_media(&self) -> bool {
        let is_running = |id| media_edits::is_running(self.chat_id, id);
        match &self.album {
            Some(album) => album.items.iter().any(|(id, _)| is_running(*id)),
            None => is_running(self.id),
        }
    }

    fn stamp(&self) -> Stamp {
        Stamp {
            is_edited: self.is_edited,
            // A failed message shows its mark as the retry button beside the bubble.
            receipt: if self.is_failed() {
                Receipt::None
            } else if self.gets_new_media() {
                Receipt::Pending
            } else {
                self.receipt
            },
            time: self.time.clone(),
            message_id: self.id,
            effect_id: self.effect_id,
        }
    }

    /// The text to show and copy: the message's own, or its album's caption.
    pub fn shown_text(&self) -> &str {
        self.album
            .as_ref()
            .map_or(&self.plain, |album| &album.plain)
    }

    pub fn shown_formatted(&self) -> FormattedText {
        match &self.album {
            Some(album) => album.formatted.clone().unwrap_or_default(),
            None => self.own_formatted(),
        }
    }

    /// What the row shows now, which may be a translation.
    pub fn drawn_formatted(&self) -> FormattedText {
        let translation = self.shown_translation().borrow().clone();
        translation.unwrap_or_else(|| self.shown_formatted())
    }

    /// The same as its label has it, without the rest of folded quotes.
    pub fn folded_formatted(&self) -> FormattedText {
        let text = self.drawn_formatted();
        self.folded(&text).unwrap_or(text)
    }

    /// Without the rest of long quotes, unless a search found something there.
    fn folded(&self, text: &FormattedText) -> Option<FormattedText> {
        let folded = text_blocks::folded(text, self.id)?;
        let found = |text: &str| searched::places_in(self.chat_id, text).len();
        (found(&folded.text) == found(&text.text)).then_some(folded)
    }

    pub fn is_translated(&self) -> bool {
        self.shown_translation().borrow().is_some()
    }

    fn shown_translation(&self) -> &SharedTranslation {
        self.album
            .as_ref()
            .map_or(&self.translation, |album| &album.translation)
    }

    fn shown_formatted_ref(&self) -> Option<&FormattedText> {
        match &self.album {
            Some(album) => album.formatted.as_ref(),
            None => self.formatted.as_ref(),
        }
    }

    /// The same without the rest of its album.
    pub fn own_formatted(&self) -> FormattedText {
        let formatted = self.formatted.clone();
        formatted.unwrap_or_else(|| rich_text::plain(&self.plain))
    }

    fn draw_text(&self, emoji: &EmojiLabel, label: &gtk::Label) {
        let translation = self.shown_translation().borrow();
        let whole = translation.as_ref().or(self.shown_formatted_ref());
        let folded = whole.and_then(|text| self.folded(text));
        let (markup, length, formatted) = match folded.as_ref().or(translation.as_ref()) {
            _ if self.rich.is_some() => ("".into(), 0, None),
            Some(text) => (
                markup::formatted(text).into(),
                text.text.chars().count(),
                Some(text),
            ),
            None => (
                Cow::Borrowed(self.shown_markup()),
                self.shown_text().chars().count(),
                self.shown_formatted_ref(),
            ),
        };
        label.set_markup(&markup);
        emoji.set_found(searched::places_in(self.chat_id, &label.text()));
        let mut places = formatted.map(custom_emoji::places_in).unwrap_or_default();
        if spoiler::is_uncovered(Hidden::Text, self.id) {
            places.hidden.clear();
        }
        if let Some(id) = self.animated_emoji.filter(|_| translation.is_none()) {
            places.emoji.push((0..self.plain.len() as u32, id));
        }
        let size = f64::from(TEXT_SIZE.get());
        if let Some(scale) = self.big_emoji_scale() {
            let size = (size * BIG_EMOJI_PER_TEXT * f64::from(scale)).round();
            emoji.set_size((size * 1.25) as i32, Some(size as i32));
            label.add_css_class("big-emoji");
            // Beside a reply GTK would keep the height for one emoji in each line.
            label.set_wrap(scale <= SMALLEST_BIG_EMOJI);
        } else {
            emoji.set_size((size * EMOJI_PER_TEXT).round() as i32, None);
            label.remove_css_class("big-emoji");
            label.set_wrap(true);
        }
        emoji.set_blocks(formatted.map(text_blocks::of).unwrap_or_default());
        emoji.bind(places);
        // The minimum is for wrapping only: it would leave a gap after a short text.
        let is_short = length < 2 * MIN_WIDTH_CHARS as usize;
        label.set_width_chars(if is_short { -1 } else { MIN_WIDTH_CHARS });
    }

    fn shown_markup(&self) -> &str {
        self.album
            .as_ref()
            .map_or(&self.markup, |album| &album.markup)
    }

    /// Still on its way to Telegram, or it never got there.
    pub fn is_unsent(&self) -> bool {
        self.is_failed() || self.receipt == Receipt::Pending
    }

    pub fn is_failed(&self) -> bool {
        self.receipt == Receipt::Failed
    }

    /// `followed` marks a bubble with the same sender's bubble below it: only the last one
    /// of a group has the sender-side tail and a square corner under it.
    fn bubble_classes(&self, is_list: bool) -> Vec<&'static str> {
        if self.is_notice {
            let optional = [(is_list, "listed"), (self.is_new(), "appear")];
            let shown = optional.into_iter().filter(|(on, _)| *on);
            return ["bubble", "notice"]
                .into_iter()
                .chain(shown.map(|(_, class)| class))
                .collect();
        }
        if is_list {
            let appear = self.is_new().then_some("appear");
            return ["bubble", "listed"].into_iter().chain(appear).collect();
        }

        let side = if self.is_outgoing {
            "outgoing"
        } else {
            "incoming"
        };
        let optional = [
            (!self.ends_group || self.ends_with_media(), "followed"),
            (self.is_new(), "appear"),
            (self.is_sticker(), "sticker"),
            (self.is_media_only(), "media-only"),
            (self.is_circle(), "round-video"),
            (self.is_big_emoji(), "big-emoji"),
            (self.is_captioned_media(), "captioned"),
            (self.has_text_above(), "text-above"),
            (self.shown_stats().1.comments.is_some(), "commented"),
            (self.has_heading(), "headed"),
        ];

        let mut classes = vec!["bubble", side];
        classes.extend(
            optional
                .into_iter()
                .filter(|(on, _)| *on)
                .map(|(_, class)| class),
        );
        classes
    }

    fn is_sticker(&self) -> bool {
        self.media
            .as_ref()
            .is_some_and(|media| media.kind == MediaKind::Sticker)
    }

    fn big_emoji_scale(&self) -> Option<i32> {
        let is_shown = HAS_BIG_EMOJI.get() && self.buttons.is_empty() && self.album.is_none();
        self.big_emoji.filter(|_| is_shown)
    }

    /// Emoji on the wallpaper, without a bubble.
    fn is_big_emoji(&self) -> bool {
        let Some(scale) = self.big_emoji_scale() else {
            return false;
        };
        // Several lines have no room beside them.
        let has_notes = self.reply.is_some() || self.has_origin();
        self.shown_stats().1.comments.is_none() && (scale > SMALLEST_BIG_EMOJI || !has_notes)
    }

    /// Stands on the wallpaper by itself.
    fn has_no_bubble(&self) -> bool {
        self.is_sticker() || self.is_circle() || self.is_big_emoji()
    }

    /// Has something to show beside the picture; only bubbles do, a list keeps it above.
    fn has_aside(&self) -> bool {
        self.has_no_bubble() && (self.reply.is_some() || self.has_origin())
    }

    /// A round video message, which stands on the wallpaper like a sticker.
    fn is_circle(&self) -> bool {
        let is_video_note = self
            .media
            .as_ref()
            .is_some_and(|media| media.kind == MediaKind::VideoNote);
        is_video_note && self.shown_stats().1.comments.is_none()
    }

    fn has_origin(&self) -> bool {
        self.forwarded_from.is_some() || self.via_bot.is_some()
    }

    fn origin_markup(&self) -> Option<String> {
        let forwarded = self.forwarded_from.as_ref().map(|name| {
            let name = glib::markup_escape_text(name);
            gettext("Forwarded from <b>{name}</b>").replace("{name}", &name)
        });
        let via = self
            .via_bot
            .as_ref()
            .map(|username| gettext("via <b>{bot}</b>").replace("{bot}", &format!("@{username}")));
        match (forwarded, via) {
            (Some(forwarded), Some(via)) => Some(format!("{forwarded} {via}")),
            (forwarded, via) => forwarded.or(via),
        }
    }

    fn has_author_line(&self) -> bool {
        self.shows_author && self.starts_group && !self.has_no_bubble()
    }

    /// Something stands above the picture or text.
    fn has_heading(&self) -> bool {
        self.has_author_line() || self.has_origin() || self.reply.is_some()
    }

    fn bind_tail(&self, widgets: &MessageRowWidgets, side: gtk::Align) {
        let is_shown = !widgets.is_list
            && !self.is_notice
            && self.ends_group
            && !self.has_no_bubble()
            && !self.is_media_only()
            && !self.ends_with_media();
        if !is_shown {
            if let Some(tail) = widgets.tail.get() {
                tail.set_visible(false);
            }
            return;
        }
        let tail = widgets.tail.get_or_init(|| {
            let tail = gtk::Image::builder()
                .pixel_size(16)
                .valign(gtk::Align::End)
                .can_target(false)
                .build();
            widgets.bubble_overlay.add_overlay(&tail);
            tail
        });
        let (icon, class) = if self.is_outgoing {
            ("ggram-bubble-tail-out-symbolic", "outgoing")
        } else {
            ("ggram-bubble-tail-symbolic", "incoming")
        };
        tail.set_visible(true);
        tail.set_icon_name(Some(icon));
        tail.set_halign(side);
        tail.put_css_classes(&["bubble-tail", class]);
    }

    /// The button of a message that Telegram didn't take.
    fn bind_retry(&self, widgets: &MessageRowWidgets) {
        if !self.is_failed() {
            if let Some(retry) = widgets.retry.get() {
                retry.set_visible(false);
            }
            return;
        }
        let retry = widgets.retry.get_or_init(|| {
            let retry = gtk::Button::builder()
                .label("!")
                .tooltip_text(gettext("Retry"))
                .css_classes(["circular", "destructive-action"])
                .valign(gtk::Align::End)
                .build();
            retry.update_property(&[gtk::accessible::Property::Label(&gettext("Retry"))]);
            retry.insert_before(&widgets.row, Some(&widgets.clamp));
            retry
        });
        retry.set_visible(true);
        // The target goes first: GtkActionable warns on a type mismatch otherwise.
        retry.set_action_target_value(Some(&self.id.to_variant()));
        retry.set_action_name(Some("msg.retry"));
    }

    fn place_link(&self, widgets: &MessageRowWidgets) {
        let is_over = self.link.as_ref().is_some_and(|link| link.is_over_text);
        let is_under = self.link.is_some() && !is_over;
        let layout = widgets.text_row.layout_manager();
        let place = |widget: &gtk::Widget| {
            layout
                .as_ref()
                .map(|layout| layout.layout_child(widget))
                .and_downcast::<gtk::GridLayoutChild>()
        };
        let root = &widgets.link.root;
        root.set_margin_top(if is_under { LINK_GAP } else { 0 });
        root.set_margin_bottom(LINK_GAP);
        if let Some(link) = place(root.upcast_ref()) {
            link.set_row(if is_over { LINK_ROW_OVER } else { LINK_ROW });
        }
        // Beside the last line it would touch the box, and the bubble's tail would cover a corner.
        let is_time_under = is_under || self.ends_with_box() || self.is_big_emoji();
        if let Some(text) = place(widgets.light.text.root.upcast_ref()) {
            text.set_column_span(if is_time_under { 2 } else { 1 });
        }
        if !widgets.is_list
            && let Some(time) = place(widgets.date.root.upcast_ref())
        {
            time.set_row(if is_time_under {
                TIME_ROW_UNDER
            } else {
                TEXT_ROW
            });
        }
    }

    /// The last line is one of a quote or of code.
    fn ends_with_box(&self) -> bool {
        text_blocks::is_last(&self.folded_formatted())
    }

    fn is_captioned_media(&self) -> bool {
        let is_visual = self
            .media
            .as_ref()
            .is_some_and(|media| media.kind.is_visual() && media.kind != MediaKind::Sticker);
        is_visual && (!self.shown_text().is_empty() || self.shown_stats().1.comments.is_some())
    }

    fn has_text_above(&self) -> bool {
        let is_above = match &self.album {
            Some(album) => album.is_text_above,
            None => self.is_text_above == Some(true),
        };
        is_above && !self.shown_text().is_empty()
    }

    /// A tail would lie on the picture.
    fn ends_with_media(&self) -> bool {
        self.has_text_above() && self.shown_stats().1.comments.is_none()
    }

    fn place_text(&self, widgets: &MessageRowWidgets) {
        let text = &widgets.text_row;
        let before: &gtk::Widget = if self.has_text_above() {
            widgets.reply.root.upcast_ref()
        } else {
            widgets.rich.root.upcast_ref()
        };
        // Beside a round video the time isn't in the bubble.
        let is_inside = text.parent().as_ref() == Some(widgets.bubble.upcast_ref());
        if is_inside && text.prev_sibling().as_ref() != Some(before) {
            widgets.bubble.reorder_child_after(text, Some(before));
        }
    }

    /// A text with a picture is no wider than the picture.
    fn limit_width(&self, widgets: &MessageRowWidgets, has_text: bool) {
        let is_framed = |media: &&Media| {
            matches!(
                media.kind,
                MediaKind::Photo | MediaKind::Video | MediaKind::Animation | MediaKind::Locked
            )
        };
        let picture = match (&self.album, &self.media) {
            (Some(_), _) => Some(album::WIDTH),
            (None, media) => media
                .as_ref()
                .filter(is_framed)
                .map(|media| media::captioned_width(media.size.0)),
        };
        let width = match picture.filter(|_| has_text) {
            Some(width) if widgets.is_list => width,
            Some(width) => width + BUBBLE_MARGIN,
            None if widgets.is_list => COLUMN_WIDTH,
            None => BUBBLE_MAX_WIDTH,
        };
        if widgets.clamp.maximum_size() != width {
            widgets.clamp.set_maximum_size(width);
            widgets.clamp.set_tightening_threshold(width);
        }
    }

    /// The message whose comments the row opens, with its stats: in an album the one that
    /// carries the comments.
    pub fn shown_stats(&self) -> (i64, Stats) {
        let (id, stats) = match &self.album {
            Some(album) => (album.stats_id, &album.stats),
            None => (self.id, &self.stats),
        };
        (id, stats.borrow().clone())
    }

    /// A photo or video with nothing else in its bubble: shown without the bubble's frame.
    fn is_media_only(&self) -> bool {
        let is_visual = self
            .media
            .as_ref()
            .is_some_and(|media| media.kind.is_visual() && media.kind != MediaKind::Sticker);
        let shows_name = self.shows_author && self.starts_group;
        is_visual
            && self.shown_text().is_empty()
            && self.reply.is_none()
            && !self.has_origin()
            && self.shown_stats().1.comments.is_none()
            && !shows_name
    }
}

pub struct MessageRowWidgets {
    day: gtk::Label,
    /// See [`set_list_mode`].
    is_list: bool,
    line: gtk::Overlay,
    row: gtk::Box,
    clamp: adw::Clamp,
    mark: PickMark,
    photo: SenderPhoto,
    bubble: gtk::Box,
    bubble_overlay: gtk::Overlay,
    /// The bubble and what is as wide as it.
    block: gtk::Box,
    keyboard: InlineKeyboard,
    /// This and the next two are made for the first row that shows them.
    tail: OnceCell<gtk::Image>,
    retry: OnceCell<gtk::Button>,
    unread_line: OnceCell<gtk::Label>,
    author: gtk::Label,
    forward: gtk::Label,
    reply: ReplyQuote,
    text_row: gtk::Grid,
    aside: Aside,
    text: gtk::Label,
    date: Meta,
    media: MediaContent,
    album: AlbumContent,
    card: gtk::Box,
    transcript: gtk::Label,
    rich: RichView,
    link: LinkCardView,
    pills: reactions::Pills,
    /// (chat, message) of the bound message when it takes reactions, read on each menu opening.
    reaction_target: Rc<Cell<Option<(i64, i64)>>>,
    message_id: Rc<Cell<i64>>,
    /// The bound message, for the context menu.
    shown: Rc<RefCell<Option<MessageRow>>>,
    spring: Option<adw::SpringAnimation>,
    light: Rc<Light>,
    stats: Rc<StatsView>,
    /// Only held here, see [`weakly`].
    _texts: Rc<(EmojiLabel, gtk::Label)>,
    _picks: Rc<(PickMark, AlbumContent)>,
}

/// The parts of a row that show its stats.
struct StatsView {
    date: Meta,
    media: MediaContent,
    album: AlbumContent,
    comments: gtk::Box,
}

impl StatsView {
    fn show(&self, row: &MessageRow) {
        let (id, stats) = row.shown_stats();
        self.date.set_views(stats.views);
        self.media.set_views(stats.views);
        self.album.set_views(stats.views);
        stats::bind_comments(&self.comments, id, stats.comments.as_ref());
    }
}

/// The parts of a row that can light up.
struct Light {
    line: gtk::Overlay,
    album: AlbumContent,
    text: EmojiLabel,
    /// Gives the color.
    reply: ReplyQuote,
    /// The text has a lit part, which stays until its attributes are reset.
    has_lit_text: Rc<Cell<bool>>,
}

impl Light {
    fn show(&self, highlight: Option<&Highlight>) {
        set_lit(&self.line, highlight == Some(&Highlight::Message));
        let (picture, range) = match highlight {
            Some(Highlight::Picture(id)) => (Some(*id), None),
            Some(Highlight::Text(range)) => (None, Some(range)),
            _ => (None, None),
        };
        self.album.light_up(picture);

        // Only on a change: new attributes lay the text out again.
        if range.is_none() && !self.has_lit_text.get() {
            return;
        }
        self.has_lit_text.set(range.is_some());
        let mut attributes: Vec<gtk::pango::Attribute> = Vec::new();
        if let Some(range) = range {
            let color = self.reply.color();
            let channel = |value: f32| (value * f32::from(u16::MAX)) as u16;
            let (red, green, blue) = (color.red(), color.green(), color.blue());
            let mut background =
                gtk::pango::AttrColor::new_background(channel(red), channel(green), channel(blue));
            let mut alpha = gtk::pango::AttrInt::new_background_alpha(QUOTE_HIGHLIGHT_ALPHA);
            let (start, end) = (range.start as u32, range.end as u32);
            background.set_start_index(start);
            background.set_end_index(end);
            alpha.set_start_index(start);
            alpha.set_end_index(end);
            attributes.extend([background.into(), alpha.into()]);
        }
        self.text.set_extra_attributes(attributes);
    }
}

impl RelmListItem for MessageRow {
    type Root = gtk::Box;
    type Widgets = MessageRowWidgets;

    fn setup(item: &gtk::ListItem) -> (gtk::Box, MessageRowWidgets) {
        let media = MediaContent::new();
        let (picture_box, file_card) = (&media.picture_box, &media.card);
        let album = AlbumContent::new();
        let album_root = &album.root;
        let shown: Rc<RefCell<Option<MessageRow>>> = Rc::default();
        let rich = RichView::new(shown.clone());
        let rich_root = &rich.root;
        let link = LinkCardView::new();
        let link_root = &link.root;
        let keyboard = InlineKeyboard::new();
        let keyboard_root = &keyboard.root;
        let pills = reactions::Pills::new();
        let pills_root = &pills.root;
        relm4::view! {
            text = gtk::Label {
                add_css_class: "message-text",
                set_xalign: 0.0,
                set_wrap: true,
                set_wrap_mode: gtk::pango::WrapMode::WordChar,
                // ~432 px, Unigram's MessageMaxWidth.
                set_max_width_chars: 50,
                // The minimum-width pass lays the text out at this width; at the default 0
                // that is one word per line. 10 halved chat opening (make bench: 63 → 28 ms
                // p95); 5 keeps most of the cost.
                set_width_chars: MIN_WIDTH_CHARS,
                connect_activate_link[row = shown.clone()] => move |label, uri| {
                    let id = row.borrow().as_ref().map(|row| row.id);
                    let _ = match (links::time(uri), id) {
                        (Some(seconds), Some(id)) => {
                            label.activate_action(PLAY_AT_ACTION, Some(&(id, seconds).to_variant()))
                        }
                        _ => label.activate_action("msg.link", Some(&uri.to_variant())),
                    };
                    glib::Propagation::Stop
                },
            }
        }
        let emoji_text = EmojiLabel::new(&text, custom_emoji::SIDE);
        let text_root = &emoji_text.root;
        let date = Meta::new(&[beside::TIME_CLASS, "numeric"]);
        let is_list = IS_LIST.get();
        let reply = ReplyQuote::new(is_list);
        let reply_root = &reply.root;
        item.set_activatable(false);
        item.set_focusable(false);

        relm4::view! {
            // The column width limit is an adw::ClampScrollable around the whole list.
            root = Sliding::row() -> gtk::Box {
                    set_orientation: gtk::Orientation::Vertical,

                    #[name = "day"]
                    gtk::Label {
                        add_css_class: "day-separator",
                        set_halign: gtk::Align::Center,
                        set_margin_top: 12,
                        set_margin_bottom: 8,
                    },

                    // What lights up after a jump: the row with the same space above and below.
                    #[name = "line"]
                    gtk::Overlay {
                    #[wrap(Some)]
                    #[name = "row"]
                    set_child = &part().build() -> gtk::Box {
                        // An aligned widget that fills vertically is measured width-for-height,
                        // and a wrapping GtkLabel answers that with a binary search of Pango
                        // layouts (gtkwidget.c, gtklabel.c). Start keeps the plain width.
                        set_valign: gtk::Align::Start,

                        #[name = "clamp"]
                        // The only max-width tool GTK has: on wide windows a long text bubble
                        // stops at BUBBLE_MAX_WIDTH instead of spanning the column.
                        adw::Clamp {
                            set_maximum_size: BUBBLE_MAX_WIDTH,
                            set_tightening_threshold: BUBBLE_MAX_WIDTH,
                            // It gets what the photo or the time leaves (`RowLayout`).
                            set_hexpand: true,

                        #[wrap(Some)]
                        #[name = "column"]
                        set_child = &part().build() -> gtk::Box {
                            set_orientation: gtk::Orientation::Vertical,

                            #[name = "block"]
                            part().build() -> gtk::Box {
                                set_orientation: gtk::Orientation::Vertical,
                                // Aligned in `bind`: see `row`.
                                set_valign: gtk::Align::Start,

                            #[name = "bubble_overlay"]
                            gtk::Overlay {
                                // Aligned in `bind`: see `row`.
                                set_valign: gtk::Align::Start,

                                #[name = "bubble"]
                                part().build() -> gtk::Box {
                                    set_orientation: gtk::Orientation::Vertical,
                                    set_spacing: 4,

                                    #[name = "author"]
                                    gtk::Label {
                                        add_css_class: "message-author",
                                        set_xalign: 0.0,
                                        set_ellipsize: gtk::pango::EllipsizeMode::End,
                                    },

                                    #[name = "forward"]
                                    gtk::Label {
                                        add_css_class: "forwarded",
                                        add_css_class: "dim-label",
                                        set_xalign: 0.0,
                                        set_ellipsize: gtk::pango::EllipsizeMode::End,
                                        set_single_line_mode: true,
                                        set_max_width_chars: 40,
                                    },

                                    #[local_ref]
                                    reply_root -> gtk::Box {},

                                    #[local_ref]
                                    picture_box -> gtk::Overlay {},

                                    #[local_ref]
                                    album_root -> gtk::Box {},

                                    #[local_ref]
                                    file_card -> gtk::Box {},

                                    #[name = "transcript"]
                                    gtk::Label {
                                        add_css_class: "transcript",
                                        set_xalign: 0.0,
                                        set_wrap: true,
                                        set_wrap_mode: gtk::pango::WrapMode::WordChar,
                                        set_max_width_chars: 40,
                                        set_width_chars: MIN_WIDTH_CHARS,
                                        set_visible: false,
                                    },

                                    #[name = "card"]
                                    part().build() -> gtk::Box {
                                        add_css_class: "message-card",
                                        set_orientation: gtk::Orientation::Vertical,
                                        set_spacing: 6,
                                        set_visible: false,
                                    },

                                    #[local_ref]
                                    rich_root -> gtk::Box {},

                                    // A Grid sizes its columns from plain widths; a Box would measure
                                    // the wrapping text width-for-height (make bench: switch chat p95
                                    // 36 → 15 ms with the two valigns and hexpand above).
                                    #[name = "text_row"]
                                    gtk::Grid {
                                        add_css_class: "text-row",
                                        set_column_spacing: 8,

                                        #[local_ref]
                                        attach[0, TEXT_ROW, 1, 1] = text_root -> gtk::Overlay {},

                                        #[local_ref]
                                        attach[0, LINK_ROW, 2, 1] = link_root -> gtk::Box {},
                                    },

                                    #[name = "comments"]
                                    part().build() -> gtk::Box {
                                        add_css_class: "comments",
                                        set_visible: false,
                                    },
                                },
                            },

                            #[local_ref]
                            keyboard_root -> gtk::Box {},
                            },

                            #[local_ref]
                            pills_root -> gtk::Box {},
                        },
                        },
                    },
                    },
            }
        }

        let spacing = if is_list { LIST_SPACING } else { ROW_SPACING };
        row.set_layout_manager(Some(RowLayout::new(spacing)));
        if is_list {
            clamp.set_maximum_size(COLUMN_WIDTH);
            clamp.set_tightening_threshold(COLUMN_WIDTH);
            // An `adw::Clamp` centers its child in what it doesn't use.
            clamp.set_halign(gtk::Align::Start);
            clamp.set_valign(gtk::Align::Start);
            keyboard_root.set_halign(gtk::Align::Start);
            keyboard_root.set_width_request(LIST_KEYBOARD_WIDTH);
            let starts: [&gtk::Widget; 9] = [
                author.upcast_ref(),
                forward.upcast_ref(),
                reply_root.upcast_ref(),
                picture_box.upcast_ref(),
                album_root.upcast_ref(),
                file_card.upcast_ref(),
                transcript.upcast_ref(),
                card.upcast_ref(),
                rich_root.upcast_ref(),
            ];
            for widget in starts {
                widget.set_halign(gtk::Align::Start);
            }
            text.set_max_width_chars(-1);
            link_root.set_halign(gtk::Align::Start);
            date.align_in_column();
            date.root.set_valign(gtk::Align::Start);
            row.append(&date.root);
        } else {
            text_row.attach(&date.root, 1, TEXT_ROW, 1, 1);
        }

        let message_id: Rc<Cell<i64>> = Rc::default();
        let menu = gio::Menu::new();
        let reaction_target: Rc<Cell<Option<(i64, i64)>>> = Rc::default();
        text_selection::install(&text, shown.clone());
        let id = message_id.clone();
        emoji_text.uncover_on_click(move || {
            let can_uncover = !picking::is_on();
            if can_uncover {
                spoiler::uncover(Hidden::Text, id.get());
            }
            can_uncover
        });
        let picks = Rc::new((PickMark::new(&line, &row), album.clone()));
        let open_menu = add_context_menu_with(
            &bubble,
            &menu,
            {
                let (menu, shown) = (menu.clone(), shown.clone());
                let (picks, bubble) = (Rc::downgrade(&picks), bubble.downgrade());
                move |x, y| {
                    let Some(row) = shown.borrow().clone() else {
                        return;
                    };
                    let picture = bubble
                        .upgrade()
                        .and_then(|bubble| bubble.pick(x, y, gtk::PickFlags::DEFAULT))
                        .and_then(|widget| picks.upgrade()?.1.message_at(&widget));
                    let link = bubble
                        .upgrade()
                        .and_then(|bubble| LinkPart::at(bubble.upcast_ref(), x, y, &row));
                    let clicked = Clicked {
                        link: link.filter(|_| picture.is_none()),
                        ..clicked(row, picture)
                    };
                    fill_message_menu(&menu, &clicked);
                }
            },
            {
                let (reaction_target, shown) = (reaction_target.clone(), shown.clone());
                move |menu| {
                    reactions::open_quick_row(&menu.popover, &menu.slot, reaction_target.get());
                    forward::submenu::attach_to(&menu.items);
                    if let Some(row) = shown.borrow().as_ref()
                        && (row.is_outgoing || !row.reactions.is_empty())
                    {
                        let message = (row.chat_id, row.id);
                        readers::add_menu_line(&menu.items, message);
                    }
                }
            },
        );
        let mark = picks.0.clone();
        add_click(author.upcast_ref(), message_id.clone(), "msg.profile");
        add_day_click(&day, shown.clone());
        let photo = SenderPhoto::new(&row, is_list, message_id.clone(), shown.clone());
        add_click(
            reply_root.upcast_ref(),
            message_id.clone(),
            "msg.open-reply",
        );
        let light = Rc::new(Light {
            line: line.clone(),
            album: album.clone(),
            text: emoji_text.clone(),
            reply: reply.clone(),
            has_lit_text: Rc::default(),
        });
        let show_light = weakly(&light, &shown, |light, row| {
            light.show(row.highlight.borrow().as_ref());
        });
        let stats = Rc::new(StatsView {
            date: date.clone(),
            media: media.clone(),
            album: album.clone(),
            comments,
        });
        let show_stats = weakly(&stats, &shown, |stats, row| stats.show(row));
        let texts = Rc::new((emoji_text.clone(), text.clone()));
        let show_text = weakly(&texts, &shown, |(emoji, text), row| {
            row.draw_text(emoji, text);
        });
        let (id, folded_row) = (message_id.clone(), root.downgrade());
        let end = Rc::new(emoji_text.fold_end());
        emoji_text.connect_fold(move |label| {
            let row = folded_row.upgrade().and_downcast::<Sliding>();
            if let Some(row) = row.filter(|_| !picking::is_on()) {
                let end = end.clone();
                fold::toggle(&row, label, id.get(), move |widget| end(widget));
            }
        });
        let show_picks = weakly(&picks, &shown, |(mark, album), _| {
            mark.update();
            album.show_picks();
        });
        add_row_actions(
            &root,
            &bubble,
            message_id.clone(),
            open_menu,
            [
                (LIGHT_ACTION, show_light),
                (STATS_ACTION, show_stats),
                (PICK_ACTION, show_picks),
                (TEXT_ACTION, show_text),
            ],
        );
        (
            root,
            MessageRowWidgets {
                day,
                is_list,
                line,
                row,
                clamp,
                mark,
                photo,
                bubble,
                bubble_overlay,
                block,
                keyboard,
                tail: OnceCell::new(),
                retry: OnceCell::new(),
                unread_line: OnceCell::new(),
                author,
                forward,
                reply,
                text_row,
                aside: Aside::default(),
                text,
                date,
                media,
                album,
                card,
                transcript,
                rich,
                link,
                pills,
                reaction_target,
                message_id,
                shown,
                spring: None,
                light,
                stats,
                _texts: texts,
                _picks: picks,
            },
        )
    }

    fn bind(&mut self, widgets: &mut MessageRowWidgets, root: &mut gtk::Box) {
        let _step = frame_log::step("row");
        new_row::enter_quietly(root);
        name_tag::set(root, format!("{} {}", self.id, self.day));
        if self.can_reply_somewhere() {
            root.add_css_class(CAN_REPLY_CLASS);
        } else {
            root.remove_css_class(CAN_REPLY_CLASS);
        }
        widgets.day.set_label(&self.day);
        widgets.day.set_visible(self.starts_day && !self.is_hidden);
        if self.starts_unread {
            let line = widgets.unread_line.get_or_init(unread_line);
            if line.parent().is_none() {
                root.insert_child_after(line, Some(&widgets.day));
            }
        }
        if let Some(line) = widgets.unread_line.get() {
            line.set_visible(self.starts_unread);
        }
        widgets.line.set_visible(!self.is_hidden);
        if self.is_hidden {
            return;
        }

        let is_list = widgets.is_list;
        // The last bubble of a group has the photo, and in a list the first message: it is
        // higher than a line of text.
        let is_beside = self.shows_author && !self.is_outgoing;
        let has_photo = if self.is_notice {
            false
        } else if is_list {
            self.starts_group
        } else {
            is_beside && self.ends_group
        };
        let (align, start, end) = if self.is_notice {
            (gtk::Align::Center, EDGE_MARGIN, EDGE_MARGIN)
        } else if is_list {
            // The photo's space, where a message has none.
            let indent = LIST_AVATAR + LIST_SPACING;
            let start = EDGE_MARGIN + if has_photo { 0 } else { indent };
            (gtk::Align::Fill, start, EDGE_MARGIN)
        } else {
            let far = if self.has_aside() {
                EDGE_MARGIN
            } else {
                BUBBLE_FAR_MARGIN
            };
            if self.is_outgoing {
                (gtk::Align::End, far, EDGE_MARGIN)
            } else {
                let has_space = is_beside && !has_photo;
                let indent = i32::from(has_space) * (BUBBLE_AVATAR + ROW_SPACING);
                (gtk::Align::Start, EDGE_MARGIN + indent, far)
            }
        };
        widgets.row.set_halign(align);
        // In a list the message is as wide as its widest part, not as the row.
        let own_align = if is_list && !self.is_notice {
            gtk::Align::Start
        } else {
            align
        };
        let has_buttons = !self.buttons.is_empty();
        widgets.block.set_halign(own_align);
        widgets
            .bubble_overlay
            .set_halign(if has_buttons && !is_list {
                gtk::Align::Fill
            } else {
                own_align
            });
        widgets.keyboard.bind(self.id, &self.buttons);
        widgets.message_id.set(self.id);
        self.place_row(widgets, start, end);
        let message_ids = match &self.album {
            Some(album) => album.items.iter().map(|(id, _)| *id).collect(),
            None => vec![self.id],
        };
        widgets.mark.bind(message_ids, end);
        let gap = match (self.starts_group, is_list) {
            (true, false) => GROUP_MARGIN,
            (true, true) => 12,
            (false, true) => 6,
            (false, false) => 2,
        };
        // Half of the smallest gap goes to each side of a message, the rest between them.
        let inset = if is_list { 3 } else { 1 };
        widgets.line.set_margin_top(gap - 2 * inset);
        widgets.row.set_margin_top(inset);
        widgets.row.set_margin_bottom(inset);
        widgets
            .bubble
            .put_css_classes(&self.bubble_classes(is_list));
        // The user's own bubbles have a color already.
        let has_name_colors = is_list || !self.is_outgoing;
        dress(&widgets.bubble, has_name_colors.then_some(self.accent));
        if self.is_new() {
            // A class that stayed would animate each time the row is shown again.
            let bubble = widgets.bubble.downgrade();
            glib::timeout_add_local_once(ARRIVAL_TIME, move || {
                if let Some(bubble) = bubble.upgrade() {
                    bubble.remove_css_class("appear");
                }
            });
        }
        self.bind_tail(widgets, align);
        widgets.photo.bind(has_photo.then_some(self));

        widgets.author.set_label(&self.author);
        dress(&widgets.author, Some(self.accent));
        widgets.author.set_visible(
            self.has_author_line() || (is_list && self.starts_group && !self.is_notice),
        );

        let parts = aside::Parts {
            bubble: &widgets.bubble,
            author: &widgets.author,
            forward: &widgets.forward,
            reply: &widgets.reply.root,
            picture: &widgets.media.picture_box,
            above_time: &widgets.rich.root,
            time: &widgets.text_row,
        };
        let is_aside = !is_list && self.has_aside();
        widgets.aside.place(&parts, is_aside, self.is_outgoing);
        self.place_text(widgets);
        let origin = self.origin_markup();
        widgets.forward.set_visible(origin.is_some());
        widgets.forward.set_markup(&origin.unwrap_or_default());

        widgets.reply.bind(self.reply.as_ref(), has_name_colors);
        self.bind_retry(widgets);

        let is_rich = self.rich.is_some();
        self.draw_text(&widgets.light.text, &widgets.text);
        let has_text = !is_rich && !self.shown_text().is_empty();
        widgets.text.set_visible(has_text);
        widgets.text.set_justify(if self.is_notice {
            gtk::Justification::Center
        } else {
            gtk::Justification::Left
        });
        // A picture without a caption below carries the time on a chip over its corner.
        let has_text_above = self.has_text_above();
        let date = self.stamp();
        widgets.date.set_date(&date);
        let own_media = self.media.as_ref().filter(|_| self.album.is_none());
        widgets.media.set_captioned(has_text);
        self.limit_width(widgets, has_text);
        let has_stamp = widgets.media.bind(
            self.id,
            own_media,
            (self.plain.is_empty() || has_text_above) && !is_list,
            &date,
        ) | widgets.album.bind(self.album.as_ref(), !is_list, &date);
        widgets.light.show(self.highlight.borrow().as_ref());
        let transcript = transcript::shown_text(self);
        widgets.transcript.set_visible(transcript.is_some());
        widgets
            .transcript
            .set_label(transcript.as_deref().unwrap_or_default());
        let offer = transcript::is_offered(self).then(|| transcript::label(self));
        widgets.media.offer_transcript(offer, self);
        card::bind(&widgets.card, self.chat_id, self.id, self.card.as_ref());
        widgets.rich.bind(self.chat_id, self.id, self.rich.as_ref());
        widgets.link.bind(self.id, self.link.as_ref());
        self.place_link(widgets);
        // The time goes to the end of what is wider than the text.
        let has_comments = self.shown_stats().1.comments.is_some();
        let is_at_end = self.card.is_some()
            || is_rich
            || self.reply.is_some()
            || self.link.is_some()
            || self.ends_with_box()
            || self.is_big_emoji()
            || self.is_captioned_media()
            || !has_text
            || has_comments;
        widgets.date.root.set_hexpand(is_at_end && !is_list);
        widgets
            .text_row
            .set_visible((!has_stamp || has_text_above) && !(is_list && !has_text));
        widgets.date.root.set_visible(!has_stamp && !self.is_notice);
        widgets.stats.show(self);
        widgets.aside.keep_picture_size();
        widgets
            .pills
            .bind((self.chat_id, self.id), &self.reactions, own_align);
        // Under the bubble, not under its tail.
        let tail = if is_list { 0 } else { TAIL_WIDTH };
        let below: [&gtk::Widget; 2] = [
            widgets.pills.root.upcast_ref(),
            widgets.keyboard.root.upcast_ref(),
        ];
        let (start, end) = match own_align {
            gtk::Align::End => (0, tail),
            _ => (tail, 0),
        };
        for root in below {
            root.set_margin_start(start);
            root.set_margin_end(end);
        }
        widgets
            .reaction_target
            .set(self.can_react.then_some((self.chat_id, self.id)));
        widgets.shown.replace(Some(self.clone()));
    }

    fn unbind(&mut self, widgets: &mut MessageRowWidgets, _root: &mut gtk::Box) {
        widgets.media.unbind();
        widgets.album.unbind();
        widgets.link.unbind();
        widgets.rich.unbind();
    }
}

/// Fades the light of a widget out from the start, also when it is lit already: a class that
/// goes and comes back within a frame doesn't restart its animation, another animation does.
fn set_lit(widget: &impl IsA<gtk::Widget>, is_lit: bool) {
    let is_again = widget.has_css_class("highlighted") && !widget.has_css_class("again");
    for (class, is_on) in [("highlighted", is_lit), ("again", is_lit && is_again)] {
        if is_on {
            widget.add_css_class(class);
        } else {
            widget.remove_css_class(class);
        }
    }
}

/// What the menu acts on: in an album the clicked picture's message.
fn clicked(mut row: MessageRow, picture: Option<i64>) -> Clicked {
    if let Some(id) = picture {
        text_selection::clear();
        row.media = row
            .album
            .as_ref()
            .and_then(|album| album.items.iter().find(|(item, _)| *item == id))
            .map(|(_, media)| media.clone());
        row.id = id;
    }
    let has_selection =
        text_selection::current().is_some_and(|selection| selection.message_id == row.id);
    Clicked {
        row,
        is_picture: picture.is_some(),
        has_selection,
        link: None,
    }
}

/// Where a click is in the history's view, for what opens there.
pub fn place_in_history(click: &gtk::GestureClick, x: f64, y: f64) -> Option<(f64, f64)> {
    let label = click.widget()?;
    let view = label.ancestor(gtk::ScrolledWindow::static_type());
    // The date that stays on top is beside the list, not in it.
    let view = view.or_else(|| label.parent())?;
    let place = label.compute_point(&view, &graphene::Point::new(x as f32, y as f32))?;
    Some((place.x().into(), place.y().into()))
}

fn unread_line() -> gtk::Label {
    gtk::Label::builder()
        .label(gettext("Unread messages"))
        .css_classes(["unread-line"])
        .margin_top(8)
        .margin_bottom(8)
        .build()
}

fn add_day_click(day: &gtk::Label, shown: Rc<RefCell<Option<MessageRow>>>) {
    day.set_cursor_from_name(Some("pointer"));
    let click = gtk::GestureClick::new();
    click.connect_released(move |click, _, x, y| {
        let date = shown.borrow().as_ref().map(|row| i64::from(row.date_unix));
        if let (Some(day), Some(date), Some((x, y))) =
            (click.widget(), date, place_in_history(click, x, y))
        {
            let _ = day.activate_action(PRESS_DAY_ACTION, Some(&(date, x, y).to_variant()));
        }
    });
    day.add_controller(click);
}

fn add_click(widget: &gtk::Widget, message_id: Rc<Cell<i64>>, action: &'static str) {
    widget.set_cursor_from_name(Some("pointer"));
    let click = gtk::GestureClick::new();
    click.connect_released(move |gesture, _, _, _| {
        if let Some(widget) = gesture.widget() {
            let target = glib::Variant::from(message_id.get());
            let _ = widget.activate_action(action, Some(&target));
        }
    });
    widget.add_controller(click);
}

type Redraw = Box<dyn Fn()>;

/// The actions for clicks beside the bubble, see [`beside`], and those that draw a part of the
/// row again.
/// What redraws one part of a row. A widget reaches the actions of those around it, and keeps
/// them even once it has left them: an action that held a part would keep all of the row.
fn weakly<T: 'static>(
    part: &Rc<T>,
    shown: &Rc<RefCell<Option<MessageRow>>>,
    draw: impl Fn(&T, &MessageRow) + 'static,
) -> Redraw {
    let (part, shown) = (Rc::downgrade(part), shown.clone());
    Box::new(move || {
        if let (Some(part), Some(row)) = (part.upgrade(), shown.borrow().as_ref()) {
            draw(&part, row);
        }
    })
}

fn add_row_actions(
    root: &gtk::Box,
    bubble: &gtk::Box,
    message_id: Rc<Cell<i64>>,
    open_menu: impl Fn(f64, f64) + 'static,
    redraws: [(&str, Redraw); 4],
) {
    let reply = gio::SimpleAction::new("reply", None);
    let weak = root.downgrade();
    reply.connect_activate(move |_, _| {
        if let Some(root) = weak.upgrade() {
            let target = glib::Variant::from(message_id.get());
            let _ = root.activate_action("msg.click-beside", Some(&target));
        }
    });

    let menu = gio::SimpleAction::new("menu", Some(&<(f64, f64)>::static_variant_type()));
    let (row, bubble) = (root.downgrade(), bubble.downgrade());
    menu.connect_activate(move |_, place| {
        let place = place.and_then(|place| place.get::<(f64, f64)>());
        let (Some(row), Some(bubble), Some((x, y))) = (row.upgrade(), bubble.upgrade(), place)
        else {
            return;
        };
        let point = gtk::graphene::Point::new(x as f32, y as f32);
        // Above the bubble is the day.
        if let Some(point) = row.compute_point(&bubble, &point)
            && point.y() >= -GROUP_MARGIN as f32
        {
            open_menu(f64::from(point.x()), f64::from(point.y()));
        }
    });

    let actions = gio::SimpleActionGroup::new();
    for (name, redraw) in redraws {
        let action = gio::SimpleAction::new(name.trim_start_matches("row."), None);
        action.connect_activate(move |_, _| redraw());
        actions.add_action(&action);
    }
    actions.add_action(&reply);
    actions.add_action(&menu);
    root.insert_action_group("row", Some(&actions));
}

/// The message's id and day, which `bind` leaves in the name tag of its row.
pub fn id_and_day(row: &gtk::Widget) -> Option<(i64, String)> {
    let name = name_tag::get(row)?;
    let (id, day) = name.split_once(' ')?;
    Some((id.parse().ok()?, day.to_owned()))
}

/// Damping 0.75 and stiffness 380 are the design's send spring.
fn send_spring(row: &gtk::Box, from: i32, to: i32) -> adw::SpringAnimation {
    let target = adw::CallbackAnimationTarget::new({
        let row = row.clone();
        move |margin| row.set_margin_end(margin.round() as i32)
    });
    let params = adw::SpringParams::new(0.75, 1.0, 380.0);
    let spring = adw::SpringAnimation::new(row, f64::from(from), f64::from(to), params, target);
    spring.play();
    spring
}

/// Gives a widget the color of a name, `None` for the app's accent.
fn dress(widget: &impl IsA<gtk::Widget>, accent: Option<i32>) {
    let mut classes: Vec<String> = widget
        .css_classes()
        .iter()
        .map(ToString::to_string)
        .filter(|class| !class.starts_with("name") && class != "unnamed")
        .collect();
    match accent {
        Some(accent) => classes.extend(name_colors::classes(accent)),
        None => classes.push("unnamed".to_owned()),
    }
    let classes: Vec<&str> = classes.iter().map(String::as_str).collect();
    widget.put_css_classes(&classes);
}
