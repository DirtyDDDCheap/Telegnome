//! What an event of the log says.

use std::slice::from_ref;

use gettextrs::gettext;
use tdlib_rs::enums::{ChatEventAction as Action, ChatMemberStatus};
use tdlib_rs::types::{
    ChatAdministratorRights, ChatEventMemberPromoted, ChatEventMemberRestricted, ChatInviteLink,
    ChatPermissions, ChatPhoto, Message,
};

use crate::features::media::{self, Media, photos};
use crate::features::members::rights::{self, Right};
use crate::features::members::{Frame, id_of};
use crate::libs::format;
use crate::modules::message_body;

/// Something the event is about: a message, a name, a description.
#[derive(Debug, PartialEq)]
pub struct Quote {
    /// Set where the text alone doesn't say what it is.
    pub title: Option<String>,
    pub text: String,
    /// Something with a picture.
    pub media: Option<Media>,
}

#[derive(Debug, Default, PartialEq)]
pub struct Entry {
    pub text: String,
    pub quotes: Vec<Quote>,
}

impl Entry {
    fn new(text: String) -> Self {
        Self {
            text,
            quotes: Vec::new(),
        }
    }

    fn with(self, text: impl Into<String>) -> Self {
        self.quoting(None, text.into(), None)
    }

    fn before(self, title: String, text: impl Into<String>) -> Self {
        self.quoting(Some(title), text.into(), None)
    }

    fn with_message(self, title: Option<String>, message: &Message) -> Self {
        let media = media::media_of(&message.content).filter(|media| !media.is_hidden);
        self.quoting(title, message_body::text_of(message), media)
    }

    fn with_photo(self, title: Option<String>, photo: Option<&ChatPhoto>) -> Self {
        self.quoting(title, String::new(), photo.and_then(photos::media))
    }

    fn quoting(mut self, title: Option<String>, text: String, media: Option<Media>) -> Self {
        let media = media.filter(|media| media.kind.is_visual() && media.image.is_some());
        if !text.is_empty() || media.is_some() {
            self.quotes.push(Quote { title, text, media });
        }
        self
    }
}

/// The people the event names, besides who did it.
pub fn people(action: &Action) -> Vec<i64> {
    match action {
        Action::ChatEventMemberJoinedByRequest(event) => vec![event.approver_user_id],
        Action::ChatEventMemberInvited(event) => vec![event.user_id],
        Action::ChatEventMemberPromoted(event) => vec![event.user_id],
        Action::ChatEventMemberRestricted(event) => vec![id_of(&event.member_id)],
        Action::ChatEventMemberTagChanged(event) => vec![event.user_id],
        Action::ChatEventMemberSubscriptionExtended(event) => vec![event.user_id],
        Action::ChatEventVideoChatParticipantIsMutedToggled(event) => {
            vec![id_of(&event.participant_id)]
        }
        Action::ChatEventVideoChatParticipantVolumeLevelChanged(event) => {
            vec![id_of(&event.participant_id)]
        }
        Action::ChatEventMessageDeleted(event) => vec![id_of(&event.message.sender_id)],
        _ => Vec::new(),
    }
}

pub fn entry_of(frame: &Frame, action: &Action) -> Entry {
    let named = |text: String, id: i64| text.replace("{name}", &frame.name_of(id));
    let is_channel = frame.group.is_channel;
    match action {
        Action::ChatEventMessageEdited(event) => Entry::new(gettext("Edited a message"))
            .with_message(None, &event.new_message)
            .with_message(Some(gettext("Original message")), &event.old_message),
        Action::ChatEventMessageDeleted(event) => Entry::new(named(
            gettext("Deleted a message of {name}"),
            id_of(&event.message.sender_id),
        ))
        .with_message(None, &event.message),
        Action::ChatEventMessagePinned(event) => {
            Entry::new(gettext("Pinned the message")).with_message(None, &event.message)
        }
        Action::ChatEventMessageUnpinned(event) => {
            Entry::new(gettext("Unpinned a message")).with_message(None, &event.message)
        }
        Action::ChatEventPollStopped(event) => {
            Entry::new(gettext("Stopped a poll")).with_message(None, &event.message)
        }
        Action::ChatEventMemberJoined if is_channel => Entry::new(gettext("Joined the channel")),
        Action::ChatEventMemberJoined => Entry::new(gettext("Joined this group")),
        Action::ChatEventMemberJoinedByInviteLink(event) => {
            Entry::new(gettext("Joined by an invite link")).with(link_text(&event.invite_link))
        }
        Action::ChatEventMemberJoinedByRequest(event) => Entry::new(named(
            gettext("Joined by a request, let in by {name}"),
            event.approver_user_id,
        )),
        Action::ChatEventMemberInvited(event) => {
            Entry::new(named(gettext("Added {name}"), event.user_id))
        }
        Action::ChatEventMemberLeft if is_channel => Entry::new(gettext("Left the channel")),
        Action::ChatEventMemberLeft => Entry::new(gettext("Left this group")),
        Action::ChatEventMemberPromoted(event) => promoted(frame, event),
        Action::ChatEventMemberRestricted(event) => restricted(frame, event),
        Action::ChatEventMemberTagChanged(event) => Entry::new(named(
            gettext("Changed the custom title of {name}"),
            event.user_id,
        ))
        .with(&event.new_tag)
        .before(gettext("Previous title"), &event.old_tag),
        Action::ChatEventMemberSubscriptionExtended(event) => Entry::new(named(
            gettext("Extended the subscription of {name}"),
            event.user_id,
        )),
        Action::ChatEventTitleChanged(event) => Entry::new(gettext("Changed the name"))
            .with(&event.new_title)
            .before(gettext("Previous name"), &event.old_title),
        Action::ChatEventDescriptionChanged(event) if event.new_description.is_empty() => {
            Entry::new(gettext("Removed the description"))
                .before(gettext("Previous description"), &event.old_description)
        }
        Action::ChatEventDescriptionChanged(event) => {
            Entry::new(gettext("Changed the description"))
                .with(&event.new_description)
                .before(gettext("Previous description"), &event.old_description)
        }
        Action::ChatEventUsernameChanged(event) => {
            usernames(from_ref(&event.old_username), from_ref(&event.new_username))
        }
        Action::ChatEventActiveUsernamesChanged(event) => {
            usernames(&event.old_usernames, &event.new_usernames)
        }
        Action::ChatEventPhotoChanged(event) if event.new_photo.is_none() => {
            Entry::new(gettext("Removed the photo")).with_photo(None, event.old_photo.as_ref())
        }
        Action::ChatEventPhotoChanged(event) => Entry::new(gettext("Changed the photo"))
            .with_photo(None, event.new_photo.as_ref())
            .with_photo(Some(gettext("Previous photo")), event.old_photo.as_ref()),
        Action::ChatEventPermissionsChanged(event) => {
            Entry::new(gettext("Changed the default permissions")).with(changes(
                &rights::permissions(frame.group),
                &event.old_permissions,
                &event.new_permissions,
            ))
        }
        Action::ChatEventSlowModeDelayChanged(event) if event.new_slow_mode_delay == 0 => {
            Entry::new(gettext("Turned off slow mode"))
        }
        Action::ChatEventSlowModeDelayChanged(event) => {
            Entry::new(gettext("Set the slow mode timer to {time}").replace(
                "{time}",
                &format::format_duration(event.new_slow_mode_delay),
            ))
        }
        Action::ChatEventMessageAutoDeleteTimeChanged(event)
            if event.new_message_auto_delete_time == 0 =>
        {
            Entry::new(gettext("Turned off automatic deletion of messages"))
        }
        Action::ChatEventMessageAutoDeleteTimeChanged(_) => {
            Entry::new(gettext("Changed when messages are deleted automatically"))
        }
        Action::ChatEventLinkedChatChanged(event) if event.new_linked_chat_id == 0 => {
            Entry::new(if is_channel {
                named(
                    gettext("Unlinked the discussion group {name}"),
                    event.old_linked_chat_id,
                )
            } else {
                named(
                    gettext("Unlinked this group from {name}"),
                    event.old_linked_chat_id,
                )
            })
        }
        Action::ChatEventLinkedChatChanged(event) => Entry::new(if is_channel {
            named(
                gettext("Made {name} the discussion group"),
                event.new_linked_chat_id,
            )
        } else {
            named(
                gettext("Linked this group to {name}"),
                event.new_linked_chat_id,
            )
        }),
        Action::ChatEventStickerSetChanged(event) if event.new_sticker_set_id == 0 => {
            Entry::new(gettext("Removed the group's sticker set"))
        }
        Action::ChatEventStickerSetChanged(_) => {
            Entry::new(gettext("Changed the group's sticker set"))
        }
        Action::ChatEventCustomEmojiStickerSetChanged(_) => {
            Entry::new(gettext("Changed the group's emoji set"))
        }
        Action::ChatEventAvailableReactionsChanged(_) => {
            Entry::new(gettext("Changed the reactions people can give"))
        }
        Action::ChatEventBackgroundChanged(_) => Entry::new(gettext("Changed the wallpaper")),
        Action::ChatEventEmojiStatusChanged(_) => Entry::new(gettext("Changed the emoji status")),
        Action::ChatEventLocationChanged(_) => Entry::new(gettext("Changed the location")),
        Action::ChatEventAccentColorChanged(_) | Action::ChatEventProfileAccentColorChanged(_) => {
            Entry::new(gettext("Changed the color"))
        }
        Action::ChatEventHasProtectedContentToggled(event) => Entry::new(either(
            event.has_protected_content,
            gettext("Restricted forwarding of messages"),
            gettext("Allowed forwarding of messages"),
        )),
        Action::ChatEventInvitesToggled(event) => Entry::new(either(
            event.can_invite_users,
            gettext("Allowed members to add people"),
            gettext("Forbade members to add people"),
        )),
        Action::ChatEventIsAllHistoryAvailableToggled(event) => Entry::new(either(
            event.is_all_history_available,
            gettext("Made the group history visible to new members"),
            gettext("Made the group history hidden from new members"),
        )),
        Action::ChatEventHasAggressiveAntiSpamEnabledToggled(event) => Entry::new(either(
            event.has_aggressive_anti_spam_enabled,
            gettext("Turned on anti-spam"),
            gettext("Turned off anti-spam"),
        )),
        Action::ChatEventSignMessagesToggled(event) => Entry::new(either(
            event.sign_messages,
            gettext("Turned on signatures"),
            gettext("Turned off signatures"),
        )),
        Action::ChatEventShowMessageSenderToggled(event) => Entry::new(either(
            event.show_message_sender,
            gettext("Turned on authors' profiles"),
            gettext("Turned off authors' profiles"),
        )),
        Action::ChatEventAutomaticTranslationToggled(event) => Entry::new(either(
            event.has_automatic_translation,
            gettext("Turned on automatic translation"),
            gettext("Turned off automatic translation"),
        )),
        Action::ChatEventInviteLinkEdited(event) => {
            Entry::new(gettext("Changed an invite link")).with(link_text(&event.new_invite_link))
        }
        Action::ChatEventInviteLinkRevoked(event) => {
            Entry::new(gettext("Revoked an invite link")).with(link_text(&event.invite_link))
        }
        Action::ChatEventInviteLinkDeleted(event) => {
            Entry::new(gettext("Deleted an invite link")).with(link_text(&event.invite_link))
        }
        Action::ChatEventVideoChatCreated(_) => Entry::new(gettext("Started a video chat")),
        Action::ChatEventVideoChatEnded(_) => Entry::new(gettext("Ended the video chat")),
        Action::ChatEventVideoChatMuteNewParticipantsToggled(event) => Entry::new(either(
            event.mute_new_participants,
            gettext("Muted new participants of the video chat"),
            gettext("Let new participants of the video chat speak"),
        )),
        Action::ChatEventVideoChatParticipantIsMutedToggled(event) => Entry::new(named(
            either(
                event.is_muted,
                gettext("Muted {name} in the video chat"),
                gettext("Unmuted {name} in the video chat"),
            ),
            id_of(&event.participant_id),
        )),
        Action::ChatEventVideoChatParticipantVolumeLevelChanged(event) => Entry::new(named(
            gettext("Changed the volume of {name} in the video chat"),
            id_of(&event.participant_id),
        )),
        Action::ChatEventIsForumToggled(event) => Entry::new(either(
            event.is_forum,
            gettext("Turned on topics"),
            gettext("Turned off topics"),
        )),
        Action::ChatEventForumTopicCreated(event) => {
            Entry::new(gettext("Created a topic")).with(&event.topic_info.name)
        }
        Action::ChatEventForumTopicEdited(event) => Entry::new(gettext("Changed a topic"))
            .with(&event.new_topic_info.name)
            .before(gettext("Previous name"), &event.old_topic_info.name),
        Action::ChatEventForumTopicToggleIsClosed(event) => Entry::new(either(
            event.topic_info.is_closed,
            gettext("Closed a topic"),
            gettext("Reopened a topic"),
        ))
        .with(&event.topic_info.name),
        Action::ChatEventForumTopicToggleIsHidden(event) => Entry::new(either(
            event.topic_info.is_hidden,
            gettext("Hid General"),
            gettext("Showed General"),
        )),
        Action::ChatEventForumTopicDeleted(event) => {
            Entry::new(gettext("Deleted a topic")).with(&event.topic_info.name)
        }
        Action::ChatEventForumTopicPinned(event) => match &event.new_topic_info {
            Some(topic) => Entry::new(gettext("Pinned a topic")).with(&topic.name),
            None => Entry::new(gettext("Unpinned a topic")).with(
                event
                    .old_topic_info
                    .as_ref()
                    .map_or("", |topic| &topic.name),
            ),
        },
    }
}

fn either(is_on: bool, on: String, off: String) -> String {
    if is_on { on } else { off }
}

fn link_text(link: &ChatInviteLink) -> String {
    if link.name.is_empty() {
        link.invite_link.clone()
    } else {
        format!("{}\n{}", link.name, link.invite_link)
    }
}

fn usernames(old: &[String], new: &[String]) -> Entry {
    let lines = |names: &[String]| {
        let names = names.iter().filter(|name| !name.is_empty());
        let links: Vec<String> = names.map(|name| format!("t.me/{name}")).collect();
        links.join("\n")
    };
    let (old, new) = (lines(old), lines(new));
    let text = if new.is_empty() {
        gettext("Removed the public link")
    } else {
        gettext("Changed the public link")
    };
    Entry::new(text)
        .with(new)
        .before(gettext("Previous link"), old)
}

fn promoted(frame: &Frame, event: &ChatEventMemberPromoted) -> Entry {
    let name = frame.name_of(event.user_id);
    let rights_of = |status: &ChatMemberStatus| match status {
        ChatMemberStatus::Administrator(admin) => Some(admin.rights.clone()),
        _ => None,
    };
    let (old, new) = (rights_of(&event.old_status), rights_of(&event.new_status));
    let text = match (&event.new_status, &old, &new) {
        (ChatMemberStatus::Creator(_), ..) => gettext("Transferred ownership to {name}"),
        (_, None, _) => gettext("Promoted {name}"),
        (_, Some(_), Some(_)) => gettext("Changed the rights of {name}"),
        (_, Some(_), None) => gettext("Dismissed {name} as an admin"),
    };
    let entry = Entry::new(text.replace("{name}", &name));
    match new {
        Some(new) => entry.with(changes(
            &rights::admin_rights(frame.group),
            &old.unwrap_or_else(ChatAdministratorRights::default),
            &new,
        )),
        None => entry,
    }
}

fn restricted(frame: &Frame, event: &ChatEventMemberRestricted) -> Entry {
    let (text, until) = match (&event.old_status, &event.new_status) {
        (_, ChatMemberStatus::Banned(new)) => {
            let until = new.banned_until_date;
            (
                either(
                    until == 0,
                    gettext("Banned {name}"),
                    gettext("Banned {name} until {time}"),
                ),
                until,
            )
        }
        (_, ChatMemberStatus::Restricted(new)) => {
            let until = new.restricted_until_date;
            (
                either(
                    until == 0,
                    gettext("Restricted {name} indefinitely"),
                    gettext("Restricted {name} until {time}"),
                ),
                until,
            )
        }
        (ChatMemberStatus::Banned(_), _) => (gettext("Unbanned {name}"), 0),
        _ => (gettext("Lifted the restrictions of {name}"), 0),
    };
    let text = text
        .replace("{name}", &frame.name_of(id_of(&event.member_id)))
        .replace("{time}", &moment(until));
    let entry = Entry::new(text);
    let ChatMemberStatus::Restricted(new) = &event.new_status else {
        return entry;
    };
    let old = match &event.old_status {
        ChatMemberStatus::Restricted(old) => old.permissions.clone(),
        _ => default_permissions(frame),
    };
    entry.with(changes(
        &rights::permissions(frame.group),
        &old,
        &new.permissions,
    ))
}

fn default_permissions(frame: &Frame) -> ChatPermissions {
    let store = frame.store.borrow();
    let chat = store.chats.get(&frame.group.chat_id);
    chat.map(|chat| chat.permissions.clone())
        .unwrap_or_default()
}

pub fn moment(unix_time: i32) -> String {
    format!(
        "{}, {}",
        format::format_day(unix_time),
        format::format_time(unix_time)
    )
}

/// One line for each right that was given or taken.
fn changes<R: Clone>(rights: &[&'static Right<R>], old: &R, new: &R) -> String {
    let lines: Vec<String> = rights
        .iter()
        .filter(|right| right.is_on(old) != right.is_on(new))
        .map(|right| {
            let sign = if right.is_on(new) { '+' } else { '−' };
            format!("{sign} {}", (right.label)())
        })
        .collect();
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::members::{Group, GroupKind};

    #[test]
    fn only_changed_rights_are_listed() {
        let group = Group {
            chat_id: -1,
            id: 1,
            kind: GroupKind::Super,
            is_channel: false,
            is_forum: false,
        };
        let old = ChatPermissions {
            can_send_polls: true,
            can_send_photos: true,
            ..ChatPermissions::default()
        };
        let new = ChatPermissions {
            can_send_photos: true,
            can_pin_messages: true,
            ..ChatPermissions::default()
        };
        assert_eq!(
            changes(&rights::permissions(group), &old, &new),
            "− Send Polls\n+ Pin Messages"
        );
        assert_eq!(changes(&rights::permissions(group), &old, &old), "");
    }

    #[test]
    fn a_removed_link_has_no_new_one() {
        let entry = usernames(&["hiking".to_owned()], &[String::new()]);
        assert_eq!(entry.quotes.len(), 1);
        assert_eq!(entry.quotes[0].text, "t.me/hiking");
    }
}
