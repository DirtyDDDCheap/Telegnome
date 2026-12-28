//! The statistics of a group, with the people who do the most in it.

use std::rc::Rc;

use gettextrs::{gettext, ngettext};
use relm4::adw;
use relm4::adw::prelude::*;
use tdlib_rs::types::ChatStatisticsSupergroup;

use super::graph::Kind;
use super::overview::{self, Tile};
use super::section::Section;
use super::{Place, boosts};
use crate::features::invites;
use crate::libs::format;

/// How many people show before "Show More".
const FIRST_SHOWN: usize = 10;

/// A person and what they did.
type Doer = (i64, String);

pub(super) fn content(place: &Place, it: &ChatStatisticsSupergroup) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();
    let tiles = [
        Tile::of(gettext("Members"), &it.member_count),
        Tile::of(gettext("Messages"), &it.message_count),
        Tile::of(gettext("Viewing Members"), &it.viewer_count),
        Tile::of(gettext("Posting Members"), &it.sender_count),
    ];
    page.add(&overview::group(tiles.into_iter().flatten()));
    page.add(&boosts::entry(place));
    let sections = [
        Section::new(gettext("Growth"), Kind::Lines, &it.member_count_graph),
        Section::new(gettext("Group Members"), Kind::Lines, &it.join_graph),
        Section::new(
            gettext("New Members by Source"),
            Kind::Bars,
            &it.join_by_source_graph,
        ),
        Section::new(
            gettext("Members' Primary Language"),
            Kind::Shares,
            &it.language_graph,
        ),
        Section::new(gettext("Messages"), Kind::Bars, &it.message_content_graph),
        Section::new(gettext("Actions"), Kind::Lines, &it.action_graph),
        Section::new(gettext("Top Hours"), Kind::Hours, &it.day_graph),
        Section::new(gettext("Top Days of Week"), Kind::Shares, &it.week_graph),
    ];
    for section in sections {
        section.add_to(&page, place.chat_id);
    }

    let senders = it.top_senders.iter().map(|it| {
        let parts = [
            Some(format::messages(it.sent_message_count)),
            counted(it.average_character_count, |count| {
                ngettext(
                    "{count} character per message",
                    "{count} characters per message",
                    count,
                )
            }),
        ];
        (it.user_id, joined(parts))
    });
    add_people(&page, place, gettext("Top Members"), senders.collect());
    let administrators = it.top_administrators.iter().map(|it| {
        let parts = [
            counted(it.deleted_message_count, |count| {
                ngettext("{count} deletion", "{count} deletions", count)
            }),
            counted(it.banned_user_count, |count| {
                ngettext("{count} ban", "{count} bans", count)
            }),
            counted(it.restricted_user_count, |count| {
                ngettext("{count} restriction", "{count} restrictions", count)
            }),
        ];
        (it.user_id, joined(parts))
    });
    add_people(
        &page,
        place,
        gettext("Top Admins"),
        administrators.collect(),
    );
    let inviters = it.top_inviters.iter().map(|it| {
        let invited = counted(it.added_member_count, |count| {
            ngettext("{count} invitation", "{count} invitations", count)
        });
        (it.user_id, joined([invited]))
    });
    add_people(&page, place, gettext("Top Inviters"), inviters.collect());
    page
}

/// `None` for a zero.
fn counted(count: i32, template: impl Fn(u32) -> String) -> Option<String> {
    let number = u32::try_from(count).ok().filter(|&count| count > 0)?;
    Some(template(number).replace("{count}", &format::grouped(count)))
}

fn joined(parts: impl IntoIterator<Item = Option<String>>) -> String {
    let parts: Vec<String> = parts.into_iter().flatten().collect();
    parts.join(", ")
}

fn add_people(page: &adw::PreferencesPage, place: &Place, title: String, people: Vec<Doer>) {
    if people.is_empty() {
        return;
    }
    let group = adw::PreferencesGroup::builder().title(title).build();
    page.add(&group);
    let place = place.clone();
    relm4::spawn_local(async move {
        for (id, _) in &people {
            place.frame.know(*id).await;
        }
        let people = Rc::new(people);
        show(&group, &place, &people, 0..people.len().min(FIRST_SHOWN));
        let hidden = people.len().saturating_sub(FIRST_SHOWN);
        if hidden == 0 {
            return;
        }
        let label = ngettext("Show {count} More", "Show {count} More", hidden as u32);
        let more = adw::ButtonRow::builder()
            .title(label.replace("{count}", &hidden.to_string()))
            .build();
        group.add(&more);
        let weak = group.downgrade();
        more.connect_activated(move |more| {
            if let Some(group) = weak.upgrade() {
                group.remove(more);
                show(&group, &place, &people, FIRST_SHOWN..people.len());
            }
        });
    });
}

fn show(
    group: &adw::PreferencesGroup,
    place: &Place,
    people: &[Doer],
    range: std::ops::Range<usize>,
) {
    for (id, about) in &people[range] {
        let row = invites::person_row(&place.frame, *id, about);
        row.set_activatable(true);
        let (frame, id) = (place.frame.clone(), *id);
        row.connect_activated(move |_| frame.open_person(id));
        group.add(&row);
    }
}
