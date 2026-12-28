//! The boosts of a channel or a group: its level, the link for boosting and who boosts it.

use std::cell::RefCell;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk;
use tdlib_rs::enums::{self, ChatBoostSource};
use tdlib_rs::functions;
use tdlib_rs::types::{ChatBoost, ChatBoostStatus, FoundChatBoosts};

use super::overview::{self, Tile};
use super::{Place, loading_page};
use crate::components::widgets::icon_button;
use crate::features::invites;
use crate::libs::format;
use crate::libs::tdlib::{TdError, call, client_id};

const PAGE_SIZE: i32 = 50;

/// Leads to the page.
pub(super) fn entry(place: &Place) -> adw::PreferencesGroup {
    let row = adw::ActionRow::builder()
        .title(gettext("Boosts"))
        .activatable(true)
        .build();
    row.add_suffix(&gtk::Image::from_icon_name("ggram-forward-arrow-symbolic"));
    let place = place.clone();
    row.connect_activated(move |_| open(&place));
    let group = adw::PreferencesGroup::new();
    group.add(&row);
    group
}

fn open(place: &Place) {
    let page = loading_page(place, &gettext("Boosts"));
    let place = place.clone();
    relm4::spawn_local(async move {
        match load(place.chat_id).await {
            Ok((status, boosts)) => page.fill(&content(&place, &status, boosts)),
            Err(error) => page.fail(&error),
        }
    });
}

async fn load(chat_id: i64) -> Result<(ChatBoostStatus, FoundChatBoosts), TdError> {
    let request = functions::get_chat_boost_status(chat_id, client_id());
    let enums::ChatBoostStatus::ChatBoostStatus(status) = call(request).await?;
    let boosts = boosts_after(chat_id, String::new()).await?;
    Ok((status, boosts))
}

async fn boosts_after(chat_id: i64, offset: String) -> Result<FoundChatBoosts, TdError> {
    let request = functions::get_chat_boosts(chat_id, false, offset, PAGE_SIZE, client_id());
    let enums::FoundChatBoosts::FoundChatBoosts(boosts) = call(request).await?;
    Ok(boosts)
}

fn content(
    place: &Place,
    status: &ChatBoostStatus,
    boosts: FoundChatBoosts,
) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();
    page.add(&overview::group(tiles(status)));
    if let Some(progress) = progress(status) {
        page.add(&progress_group(status.level, progress));
    }
    page.add(&link_group(place, &status.boost_url));

    let is_channel = place.frame.group.is_channel;
    let description = match (boosts.boosts.is_empty(), is_channel) {
        (true, true) => gettext("No users currently boost your channel"),
        (true, false) => gettext("No users currently boost your group"),
        (false, true) => gettext("Your channel is currently boosted by these users."),
        (false, false) => gettext("Your group is currently boosted by these users."),
    };
    let group = adw::PreferencesGroup::builder()
        .title(gettext("Boosters"))
        .description(description)
        .build();
    page.add(&group);
    let list = Rc::new(Boosters {
        place: place.clone(),
        group,
        more: RefCell::default(),
    });
    list.add(boosts);
    page
}

fn tiles(status: &ChatBoostStatus) -> Vec<Tile> {
    let mut tiles = vec![Tile::new(gettext("Level"), status.level.to_string())];
    if status.premium_member_count > 0 {
        let count = format::grouped(status.premium_member_count);
        let value = format!("≈{count} ({:.1}%)", status.premium_member_percentage);
        tiles.push(Tile::new(gettext("Premium Subscribers"), value));
    }
    let count = format::grouped(status.boost_count);
    tiles.push(Tile::new(gettext("Active Boosts"), count));
    if status.next_level_boost_count > 0 {
        let missing = (status.next_level_boost_count - status.boost_count).max(0);
        let value = format::grouped(missing);
        tiles.push(Tile::new(gettext("Boosts to Level Up"), value));
    }
    tiles
}

/// How far the chat is from its level to the next one; `None` at the last level.
fn progress(status: &ChatBoostStatus) -> Option<f64> {
    let from = status.current_level_boost_count;
    let length = status.next_level_boost_count - from;
    (length > 0).then(|| (f64::from(status.boost_count - from) / f64::from(length)).clamp(0.0, 1.0))
}

fn progress_group(level: i32, progress: f64) -> adw::PreferencesGroup {
    let label = |level: i32| {
        let text = gettext("Level {number}").replace("{number}", &level.to_string());
        gtk::Label::builder()
            .label(text)
            .css_classes(["caption", "dim-label", "numeric"])
            .build()
    };
    let bar = gtk::ProgressBar::builder()
        .fraction(progress)
        .valign(gtk::Align::Center)
        .hexpand(true)
        .build();
    let line = gtk::Box::builder().spacing(12).build();
    line.append(&label(level));
    line.append(&bar);
    line.append(&label(level + 1));
    let group = adw::PreferencesGroup::new();
    group.add(&line);
    group
}

fn link_group(place: &Place, link: &str) -> adw::PreferencesGroup {
    let description = if place.frame.group.is_channel {
        gettext("Share this link with your subscribers to get more boosts.")
    } else {
        gettext("Share this link with your group members to get more boosts.")
    };
    let row = adw::ActionRow::builder()
        .use_markup(false)
        .title(link.trim_start_matches("https://"))
        .title_lines(1)
        .build();
    let copy = icon_button("ggram-copy-symbolic", &gettext("Copy Link"));
    copy.set_valign(gtk::Align::Center);
    let (frame, link) = (place.frame.clone(), link.to_owned());
    copy.connect_clicked(move |button| {
        button.clipboard().set_text(&link);
        frame.toast(&gettext("Link copied"));
    });
    row.add_suffix(&copy);
    let group = adw::PreferencesGroup::builder()
        .title(gettext("Link for Boosting"))
        .description(description)
        .build();
    group.add(&row);
    group
}

struct Boosters {
    place: Place,
    group: adw::PreferencesGroup,
    more: RefCell<Option<adw::ButtonRow>>,
}

impl Boosters {
    fn add(self: &Rc<Self>, boosts: FoundChatBoosts) {
        let list = self.clone();
        relm4::spawn_local(async move {
            for boost in &boosts.boosts {
                if let Some(id) = booster(boost) {
                    list.place.frame.know(id).await;
                }
            }
            if let Some(more) = list.more.take() {
                list.group.remove(&more);
            }
            for boost in &boosts.boosts {
                list.group.add(&row(&list.place, boost));
            }
            if !boosts.next_offset.is_empty() {
                list.offer_more(boosts.next_offset);
            }
        });
    }

    fn offer_more(self: &Rc<Self>, offset: String) {
        let more = adw::ButtonRow::builder()
            .title(gettext("Show More"))
            .build();
        let (list, offset) = (self.clone(), RefCell::new(Some(offset)));
        more.connect_activated(move |_| {
            if let Some(offset) = offset.take() {
                list.load(offset);
            }
        });
        self.group.add(&more);
        self.more.replace(Some(more));
    }

    fn load(self: &Rc<Self>, offset: String) {
        let list = self.clone();
        relm4::spawn_local(async move {
            match boosts_after(list.place.chat_id, offset).await {
                Ok(boosts) => list.add(boosts),
                Err(error) => list.place.frame.toast(&error.to_string()),
            }
        });
    }
}

/// `None` while nobody has the prize of a giveaway.
fn booster(boost: &ChatBoost) -> Option<i64> {
    let id = match &boost.source {
        ChatBoostSource::GiftCode(source) => source.user_id,
        ChatBoostSource::Giveaway(source) => source.user_id,
        ChatBoostSource::Premium(source) => source.user_id,
    };
    (id != 0).then_some(id)
}

fn row(place: &Place, boost: &ChatBoost) -> adw::ActionRow {
    let until = format::full_date(boost.expiration_date);
    let until = gettext("Boost expires on {date}").replace("{date}", &until);
    let row = match booster(boost) {
        Some(id) => {
            let row = invites::person_row(&place.frame, id, &until);
            row.set_activatable(true);
            let frame = place.frame.clone();
            row.connect_activated(move |_| frame.open_person(id));
            row
        }
        None => {
            let is_unclaimed =
                matches!(&boost.source, ChatBoostSource::Giveaway(source) if source.is_unclaimed);
            let title = if is_unclaimed {
                gettext("Unclaimed")
            } else {
                gettext("To Be Distributed")
            };
            let row = adw::ActionRow::builder()
                .title(title)
                .subtitle(until)
                .build();
            let face = adw::Avatar::builder()
                .size(invites::AVATAR)
                .icon_name("ggram-person-symbolic")
                .build();
            row.add_prefix(&face);
            row
        }
    };
    let source = match &boost.source {
        ChatBoostSource::GiftCode(_) => Some(gettext("Gift")),
        ChatBoostSource::Giveaway(_) => Some(gettext("Giveaway")),
        ChatBoostSource::Premium(_) => None,
    };
    let count = (boost.count > 1).then(|| format!("×{}", boost.count));
    for text in [source, count].into_iter().flatten() {
        let label = gtk::Label::builder()
            .label(text)
            .css_classes(["caption", "dim-label", "numeric"])
            .build();
        row.add_suffix(&label);
    }
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_counts_from_the_level_reached() {
        let status = |count, from, to| ChatBoostStatus {
            boost_count: count,
            current_level_boost_count: from,
            next_level_boost_count: to,
            ..ChatBoostStatus::default()
        };
        assert_eq!(progress(&status(15, 10, 20)), Some(0.5));
        assert_eq!(progress(&status(25, 10, 20)), Some(1.0));
        assert_eq!(progress(&status(25, 10, 0)), None);
    }
}
