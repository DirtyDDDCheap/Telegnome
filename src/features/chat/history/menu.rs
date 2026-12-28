use gettextrs::{gettext, ngettext};
use relm4::gtk::gio;

use super::HistoryMsg;
use crate::components::custom_emoji;
use crate::components::message_bubble::MessageRow;
use crate::components::message_bubble::card::Card;
use crate::components::message_bubble::link_part::LinkPart;
use crate::components::widgets::{IdAction, MenuEntry, fill_menu};
use crate::features::chat::{pinned, selection};
use crate::features::forward;
use crate::features::media::{Media, MediaKind};
use crate::features::members::sender_of;
use crate::features::picker::favorites;
use crate::features::{statistics, transcript, translate};

/// The message a menu opened on.
pub struct Clicked {
    pub row: MessageRow,
    /// On one picture of an album: the row is that one's.
    pub is_picture: bool,
    /// A part of its text is selected.
    pub has_selection: bool,
    /// It opened on this link or code in its text.
    pub link: Option<LinkPart>,
}

type EntryOf = fn(&Clicked) -> Option<MenuEntry>;

/// The message context menu, top to bottom. A feature adds its item with one line here.
const ENTRIES: &[EntryOf] = &[
    send_now,
    reschedule,
    reply,
    reply_elsewhere,
    copy,
    copy_image,
    copy_link,
    save_as,
    save_gif,
    sticker_set,
    favorite,
    transcribe,
    copy_transcript,
    translate,
    pin,
    forward,
    profile,
    retract_vote,
    stop_poll,
    select,
    edit,
    statistics,
    report,
    cancel_edit,
    delete,
    emoji_sets,
];

pub fn fill_message_menu(menu: &gio::Menu, clicked: &Clicked) {
    let entries: Vec<MenuEntry> = ENTRIES.iter().filter_map(|entry| entry(clicked)).collect();
    fill_menu(menu, &entries);
}

fn item(label: String, action: &'static str, row: &MessageRow) -> Option<MenuEntry> {
    Some(MenuEntry {
        label,
        action,
        target: Some(row.id.into()),
    })
}

fn send_now(Clicked { row, .. }: &Clicked) -> Option<MenuEntry> {
    item(gettext("Send Now"), "msg.send-now", row).filter(|_| row.scheduled.is_some())
}

fn reschedule(Clicked { row, .. }: &Clicked) -> Option<MenuEntry> {
    item(gettext("Reschedule"), "msg.reschedule", row).filter(|_| row.scheduled.is_some())
}

fn reply(
    Clicked {
        row, has_selection, ..
    }: &Clicked,
) -> Option<MenuEntry> {
    let label = if *has_selection {
        gettext("Quote and Reply")
    } else {
        gettext("Reply")
    };
    item(label, "msg.reply", row).filter(|_| row.can_reply)
}

fn reply_elsewhere(
    Clicked {
        row, has_selection, ..
    }: &Clicked,
) -> Option<MenuEntry> {
    let label = if *has_selection {
        gettext("Quote in Another Chat")
    } else {
        gettext("Reply in Another Chat")
    };
    item(label, "msg.reply-elsewhere", row).filter(|_| row.can_forward)
}

fn forward(Clicked { row, .. }: &Clicked) -> Option<MenuEntry> {
    forward::menu_entry(row.id, row.can_forward)
}

/// The keyboard's way to what a click on the sender's name or photo does.
fn profile(Clicked { row, .. }: &Clicked) -> Option<MenuEntry> {
    item(gettext("View Profile"), "msg.profile", row).filter(|_| row.shows_author)
}

fn retract_vote(Clicked { row, .. }: &Clicked) -> Option<MenuEntry> {
    let has_vote = row.card.as_ref().is_some_and(Card::can_retract_vote);
    item(gettext("Retract Vote"), "msg.retract-vote", row).filter(|_| has_vote)
}

fn stop_poll(Clicked { row, .. }: &Clicked) -> Option<MenuEntry> {
    let is_open = matches!(&row.card, Some(Card::Poll(poll)) if !poll.is_closed);
    let is_own = row.is_outgoing && row.forwarded_from.is_none();
    let can_stop = is_open && is_own && row.scheduled.is_none() && !row.is_unsent();
    item(gettext("Stop Poll"), "msg.stop-poll", row).filter(|_| can_stop)
}

fn statistics(Clicked { row, .. }: &Clicked) -> Option<MenuEntry> {
    let (id, views) = row.shown_stats();
    statistics::menu_entry(id, views.views, row.offers_statistics.get())
}

fn report(Clicked { row, .. }: &Clicked) -> Option<MenuEntry> {
    item(gettext("Report"), "msg.report", row).filter(|_| row.can_report)
}

fn copy_link(Clicked { row, .. }: &Clicked) -> Option<MenuEntry> {
    let has_link = row.has_link && !row.is_unsent();
    item(gettext("Copy Message Link"), "msg.copy-link", row).filter(|_| has_link)
}

/// The action takes the text itself.
pub const COPY_PART: &str = "msg.copy-part";

fn copy(
    Clicked {
        row,
        has_selection,
        link,
        ..
    }: &Clicked,
) -> Option<MenuEntry> {
    if let Some(part) = link.as_ref().filter(|_| !has_selection) {
        return Some(MenuEntry {
            label: part.copy_label(),
            action: COPY_PART,
            target: Some(part.text.as_str().into()),
        });
    }
    let label = if *has_selection {
        gettext("Copy Selected Text")
    } else {
        gettext("Copy Text")
    };
    item(label, "msg.copy", row).filter(|_| !row.shown_text().is_empty())
}

fn copy_image(Clicked { row, .. }: &Clicked) -> Option<MenuEntry> {
    let is_photo = row
        .media
        .as_ref()
        .is_some_and(|media| media.kind == MediaKind::Photo);
    let is_alone = row.paid.len() < 2;
    item(gettext("Copy Image"), "msg.copy-image", row)
        .filter(|_| is_photo && is_alone && row.can_forward)
}

fn save_as(Clicked { row, .. }: &Clicked) -> Option<MenuEntry> {
    let is_file = row.media.as_ref().is_some_and(|media| {
        let has_file = !matches!(
            media.kind,
            MediaKind::Sticker | MediaKind::Embed | MediaKind::Locked
        );
        has_file && row.paid.len() < 2
    });
    item(gettext("Save As…"), "msg.save-as", row).filter(|_| is_file && row.can_forward)
}

fn save_gif(Clicked { row, .. }: &Clicked) -> Option<MenuEntry> {
    let is_gif = row
        .media
        .as_ref()
        .is_some_and(|media| media.kind == MediaKind::Animation);
    item(gettext("Save GIF"), "msg.save-gif", row).filter(|_| is_gif && row.can_forward)
}

/// The sticker of a message, which protected chats keep to themselves.
fn sticker(row: &MessageRow) -> Option<&Media> {
    let media = row.media.as_ref();
    media.filter(|media| media.kind == MediaKind::Sticker && row.can_forward)
}

fn sticker_set(Clicked { row, .. }: &Clicked) -> Option<MenuEntry> {
    let has_set = sticker(row).is_some_and(|media| media.sticker_set != 0);
    item(gettext("View Sticker Set"), "msg.open-media", row).filter(|_| has_set)
}

fn favorite(Clicked { row, .. }: &Clicked) -> Option<MenuEntry> {
    let label = if favorites::contains(&sticker(row)?.file) {
        gettext("Remove from Favorites")
    } else {
        gettext("Add to Favorites")
    };
    item(label, "msg.favorite", row)
}

/// A new file for the message is still being sent.
fn cancel_edit(Clicked { row, .. }: &Clicked) -> Option<MenuEntry> {
    item(gettext("Cancel Editing"), "msg.cancel-edit", row).filter(|_| row.gets_new_media())
}

fn transcribe(Clicked { row, .. }: &Clicked) -> Option<MenuEntry> {
    transcript::menu_entry(row)
}

fn translate(Clicked { row, .. }: &Clicked) -> Option<MenuEntry> {
    translate::menu_entry(row)
}

fn copy_transcript(Clicked { row, .. }: &Clicked) -> Option<MenuEntry> {
    transcript::copy_entry(row)
}

fn edit(Clicked { row, .. }: &Clicked) -> Option<MenuEntry> {
    item(gettext("Edit"), "msg.edit", row).filter(|_| row.can_edit())
}

fn pin(Clicked { row, .. }: &Clicked) -> Option<MenuEntry> {
    pinned::menu_entry(row.id, row.is_pinned, row.can_pin)
}

fn select(clicked: &Clicked) -> Option<MenuEntry> {
    Some(selection::menu_entry(clicked.row.id, clicked.is_picture))
}

fn delete(Clicked { row, .. }: &Clicked) -> Option<MenuEntry> {
    item(gettext("Delete"), "msg.delete", row)
}

fn emoji_sets(Clicked { row, .. }: &Clicked) -> Option<MenuEntry> {
    let count = custom_emoji::sets_in(&row.shown_formatted()).len();
    let label = ngettext(
        "This message contains emoji from {count} set",
        "This message contains emoji from {count} sets",
        count as u32,
    );
    let label = label.replace("{count}", &count.to_string());
    item(label, "msg.emoji-sets", row).filter(|_| count > 0)
}

pub(super) const MESSAGE_ACTIONS: &[IdAction<HistoryMsg>] = &[
    IdAction {
        name: "send-now",
        msg: HistoryMsg::SendNow,
    },
    IdAction {
        name: "reschedule",
        msg: HistoryMsg::Reschedule,
    },
    IdAction {
        name: "play-effect",
        msg: HistoryMsg::PlayEffect,
    },
    IdAction {
        name: "reply",
        msg: HistoryMsg::Reply,
    },
    IdAction {
        name: "click-beside",
        msg: HistoryMsg::ClickBeside,
    },
    IdAction {
        name: "open-reply",
        msg: HistoryMsg::OpenReply,
    },
    IdAction {
        name: "open-comments",
        msg: HistoryMsg::OpenComments,
    },
    IdAction {
        name: "reply-elsewhere",
        msg: HistoryMsg::ReplyElsewhere,
    },
    IdAction {
        name: "copy-link",
        msg: HistoryMsg::CopyLink,
    },
    IdAction {
        name: "stop-poll",
        msg: HistoryMsg::StopPoll,
    },
    IdAction {
        name: "statistics",
        msg: HistoryMsg::ShowStatistics,
    },
    IdAction {
        name: "report",
        msg: HistoryMsg::Report,
    },
    IdAction {
        name: "copy-image",
        msg: HistoryMsg::CopyImage,
    },
    IdAction {
        name: "save-as",
        msg: HistoryMsg::SaveAs,
    },
    IdAction {
        name: "save-gif",
        msg: HistoryMsg::SaveGif,
    },
    IdAction {
        name: "favorite",
        msg: HistoryMsg::ToggleFavorite,
    },
    IdAction {
        name: "cancel-edit",
        msg: HistoryMsg::CancelEdit,
    },
    IdAction {
        name: "emoji-sets",
        msg: HistoryMsg::ShowEmojiSets,
    },
    IdAction {
        name: "person",
        msg: |id| HistoryMsg::ShowPerson(sender_of(id)),
    },
    IdAction {
        name: "write-to",
        msg: HistoryMsg::WriteTo,
    },
    IdAction {
        name: "mention",
        msg: HistoryMsg::Mention,
    },
    IdAction {
        name: "search-from",
        msg: HistoryMsg::SearchFrom,
    },
    IdAction {
        name: "open-media",
        msg: HistoryMsg::OpenMedia,
    },
    IdAction {
        name: "media-uncovered",
        msg: HistoryMsg::MediaUncovered,
    },
    IdAction {
        name: "open-preview",
        msg: HistoryMsg::OpenPreview,
    },
    IdAction {
        name: "instant-view",
        msg: HistoryMsg::OpenInstantView,
    },
    IdAction {
        name: "media-action",
        msg: HistoryMsg::MediaAction,
    },
    IdAction {
        name: "forward",
        msg: HistoryMsg::Forward,
    },
    IdAction {
        name: "profile",
        msg: HistoryMsg::OpenSender,
    },
    IdAction {
        name: "contact",
        msg: HistoryMsg::OpenContact,
    },
    IdAction {
        name: "place",
        msg: HistoryMsg::OpenPlace,
    },
    IdAction {
        name: "transcribe",
        msg: HistoryMsg::Transcribe,
    },
    IdAction {
        name: "translate",
        msg: HistoryMsg::Translate,
    },
    IdAction {
        name: "copy-transcript",
        msg: HistoryMsg::CopyTranscript,
    },
    IdAction {
        name: "retract-vote",
        msg: HistoryMsg::RetractVote,
    },
    IdAction {
        name: "pin",
        msg: HistoryMsg::Pin,
    },
    IdAction {
        name: "unpin",
        msg: HistoryMsg::Unpin,
    },
    IdAction {
        name: "edit",
        msg: HistoryMsg::Edit,
    },
    IdAction {
        name: "retry",
        msg: HistoryMsg::Retry,
    },
    IdAction {
        name: "copy",
        msg: HistoryMsg::Copy,
    },
    IdAction {
        name: "delete",
        msg: HistoryMsg::Delete,
    },
    IdAction {
        name: "select",
        msg: HistoryMsg::Select,
    },
    IdAction {
        name: "select-picture",
        msg: HistoryMsg::SelectPicture,
    },
];
