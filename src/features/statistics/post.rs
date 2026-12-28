//! One post of a channel: who saw it, and which channels and groups it went on to.

use std::cell::RefCell;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw;
use relm4::adw::prelude::*;
use tdlib_rs::enums::{self, PublicForward};
use tdlib_rs::functions;
use tdlib_rs::types::{Message, MessageStatistics, PublicForwards};

use super::graph::Kind;
use super::overview::{self, Tile};
use super::section::Section;
use super::{Place, is_dark, loading_page, recent};
use crate::features::invites;
use crate::libs::format;
use crate::libs::tdlib::{TdError, call, client_id};
use crate::modules::message_body::sender_key;

const PAGE_SIZE: i32 = 50;

pub(super) fn open(place: &Place, message_id: i64) {
    let page = loading_page(place, &gettext("Message Statistics"));
    let place = place.clone();
    relm4::spawn_local(async move {
        match load(place.chat_id, message_id).await {
            Ok((message, statistics, shares)) => {
                page.fill(&content(&place, &message, &statistics, shares));
            }
            Err(error) => page.fail(&error),
        }
    });
}

async fn load(
    chat_id: i64,
    message_id: i64,
) -> Result<(Message, MessageStatistics, PublicForwards), TdError> {
    let id = client_id();
    let enums::Message::Message(message) =
        call(functions::get_message(chat_id, message_id, id)).await?;
    let request = functions::get_message_statistics(chat_id, message_id, is_dark(), id);
    let enums::MessageStatistics::MessageStatistics(statistics) = call(request).await?;
    let shares = shares_after(chat_id, message_id, String::new()).await?;
    Ok((message, statistics, shares))
}

async fn shares_after(
    chat_id: i64,
    message_id: i64,
    offset: String,
) -> Result<PublicForwards, TdError> {
    let request =
        functions::get_message_public_forwards(chat_id, message_id, offset, PAGE_SIZE, client_id());
    let enums::PublicForwards::PublicForwards(shares) = call(request).await?;
    Ok(shares)
}

fn content(
    place: &Place,
    message: &Message,
    statistics: &MessageStatistics,
    shares: PublicForwards,
) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();
    let (views, forwards) = message
        .interaction_info
        .as_ref()
        .map_or((0, 0), |info| (info.view_count, info.forward_count));
    let public = shares.total_count;
    // Telegram only tells how many there are in all, roughly.
    let private = (forwards - public).max(0);
    let mut tiles = vec![Tile::new(gettext("Views"), format::grouped(views))];
    if public > 0 {
        tiles.push(Tile::new(gettext("Public Shares"), format::grouped(public)));
    }
    let about = format!("≈{}", format::grouped(private));
    tiles.push(Tile::new(gettext("Private Shares"), about));
    page.add(&overview::group(tiles));

    let sections = [
        Section::new(
            gettext("Interactions"),
            Kind::Pair,
            &statistics.message_interaction_graph,
        ),
        Section::new(
            gettext("Reactions"),
            Kind::Bars,
            &statistics.message_reaction_graph,
        ),
    ];
    for section in sections {
        section.add_to(&page, place.chat_id);
    }

    let group = adw::PreferencesGroup::builder()
        .title(gettext("Public Shares"))
        .visible(!shares.forwards.is_empty())
        .build();
    page.add(&group);
    let list = Rc::new(Shares {
        place: place.clone(),
        message_id: message.id,
        group,
        more: RefCell::default(),
    });
    list.add(shares);
    page
}

/// The channels and groups that a post was forwarded to.
struct Shares {
    place: Place,
    message_id: i64,
    group: adw::PreferencesGroup,
    more: RefCell<Option<adw::ButtonRow>>,
}

impl Shares {
    fn add(self: &Rc<Self>, shares: PublicForwards) {
        if let Some(more) = self.more.take() {
            self.group.remove(&more);
        }
        for share in &shares.forwards {
            if let PublicForward::Message(share) = share {
                self.group.add(&row(&self.place, &share.message));
            }
        }
        if shares.next_offset.is_empty() {
            return;
        }
        let more = adw::ButtonRow::builder()
            .title(gettext("Show More"))
            .build();
        let (list, offset) = (self.clone(), RefCell::new(Some(shares.next_offset)));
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
            match shares_after(list.place.chat_id, list.message_id, offset).await {
                Ok(shares) => list.add(shares),
                Err(error) => list.place.frame.toast(&error.to_string()),
            }
        });
    }
}

fn row(place: &Place, message: &Message) -> adw::ActionRow {
    let info = message.interaction_info.as_ref();
    let reactions = info
        .and_then(|info| info.reactions.as_ref())
        .map_or(0, |it| it.reactions.iter().map(|it| it.total_count).sum());
    let about = recent::about(message.date, reactions, 0);
    let row = invites::person_row(&place.frame, sender_key(&message.sender_id), &about);
    row.set_activatable(true);
    row.add_suffix(&recent::views_label(info.map_or(0, |info| info.view_count)));
    let (open, chat_id, id) = (place.open_message.clone(), message.chat_id, message.id);
    row.connect_activated(move |_| open(chat_id, id));
    row
}
