//! Invite links of a group or channel, who joined through them, and the people who ask to join.

pub mod bar;
mod details;
mod editor;
pub mod links;
mod qr_dialog;
pub mod requests;
mod row;

pub use row::{AVATAR, person_row};

use gettextrs::{gettext, ngettext};
use relm4::gtk::glib;
use tdlib_rs::types::ChatInviteLink;

use crate::libs::format;

/// Why nobody can join by a link any more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    Revoked,
    Expired,
    Full,
}

fn end_of(link: &ChatInviteLink, now: i32) -> Option<End> {
    if link.is_revoked {
        Some(End::Revoked)
    } else if link.expiration_date != 0 && link.expiration_date <= now {
        Some(End::Expired)
    } else if link.member_limit != 0 && link.member_count >= link.member_limit {
        Some(End::Full)
    } else {
        None
    }
}

/// "3 joined • 7 remaining • expires on 4 Jan at 12:00"
fn status_of(link: &ChatInviteLink, now: i32) -> String {
    let count = |template: String, count: i32| template.replace("{count}", &count.to_string());
    let plural = |count: i32| u32::try_from(count).unwrap_or_default();

    let mut parts = Vec::new();
    if link.member_count > 0 {
        let joined = ngettext(
            "{count} joined",
            "{count} joined",
            plural(link.member_count),
        );
        parts.push(count(joined, link.member_count));
    } else if !link.creates_join_request {
        parts.push(gettext("nobody joined yet"));
    }
    if link.pending_join_request_count > 0 {
        let asked = link.pending_join_request_count;
        let requests = ngettext("{count} request", "{count} requests", plural(asked));
        parts.push(count(requests, asked));
    } else if link.creates_join_request && link.member_count == 0 {
        parts.push(gettext("no one requested yet"));
    }

    match end_of(link, now) {
        Some(End::Revoked) => parts.push(gettext("revoked")),
        Some(End::Expired) => parts.push(gettext("expired")),
        Some(End::Full) => parts.push(gettext("limit reached")),
        None => {
            if link.member_limit != 0 {
                let left = link.member_limit - link.member_count;
                let remaining = ngettext("{count} remaining", "{count} remaining", plural(left));
                parts.push(count(remaining, left));
            }
            if link.expiration_date != 0 {
                parts.push(
                    gettext("expires on {date} at {time}")
                        .replace("{date}", &format::format_day(link.expiration_date))
                        .replace("{time}", &format::format_time(link.expiration_date)),
                );
            }
        }
    }
    parts.join(" • ")
}

fn title_of(link: &ChatInviteLink) -> &str {
    if link.name.is_empty() {
        link.invite_link.trim_start_matches("https://")
    } else {
        &link.name
    }
}

fn now() -> i32 {
    glib::DateTime::now_utc().map_or(0, |now| i32::try_from(now.to_unix()).unwrap_or(i32::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link() -> ChatInviteLink {
        ChatInviteLink {
            invite_link: "https://t.me/+abc".into(),
            ..ChatInviteLink::default()
        }
    }

    #[test]
    fn a_link_ends_by_time_or_by_count() {
        assert_eq!(end_of(&link(), 100), None);
        let timed = ChatInviteLink {
            expiration_date: 100,
            ..link()
        };
        assert_eq!(end_of(&timed, 99), None);
        assert_eq!(end_of(&timed, 100), Some(End::Expired));
        let counted = ChatInviteLink {
            member_limit: 2,
            member_count: 2,
            ..link()
        };
        assert_eq!(end_of(&counted, 0), Some(End::Full));
        let revoked = ChatInviteLink {
            is_revoked: true,
            ..counted
        };
        assert_eq!(end_of(&revoked, 0), Some(End::Revoked));
    }

    #[test]
    fn a_name_replaces_the_address() {
        assert_eq!(title_of(&link()), "t.me/+abc");
        let named = ChatInviteLink {
            name: "Flyer".into(),
            ..link()
        };
        assert_eq!(title_of(&named), "Flyer");
    }
}
