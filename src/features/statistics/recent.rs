//! The posts that people did something with lately; a click opens a post's own statistics.

use gettextrs::gettext;
use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk;
use tdlib_rs::enums::{ChatStatisticsObjectType, Messages};
use tdlib_rs::functions;
use tdlib_rs::types::{ChatStatisticsInteractionInfo, Message};

use super::{Place, post};
use crate::components::thumbnail::Thumbnail;
use crate::features::media;
use crate::libs::format;
use crate::libs::tdlib::{call, client_id};
use crate::modules::message_body::{MessageBody, snippet};

const PICTURE: i32 = 40;

pub(super) fn add_to(
    page: &adw::PreferencesPage,
    place: &Place,
    interactions: &[ChatStatisticsInteractionInfo],
) {
    let interactions: Vec<_> = interactions
        .iter()
        .filter_map(|it| match &it.object_type {
            ChatStatisticsObjectType::Message(message) => Some((message.message_id, it.clone())),
            ChatStatisticsObjectType::Story(_) => None,
        })
        .collect();
    if interactions.is_empty() {
        return;
    }
    let group = adw::PreferencesGroup::builder()
        .title(gettext("Top Recent Posts"))
        .visible(false)
        .build();
    page.add(&group);

    let place = place.clone();
    relm4::spawn_local(async move {
        let ids = interactions.iter().map(|(id, _)| *id).collect();
        let request = functions::get_messages(place.chat_id, ids, client_id());
        let Ok(Messages::Messages(found)) = call(request).await else {
            return;
        };
        let mut messages: Vec<Message> = found.messages.into_iter().flatten().collect();
        messages.sort_by_key(|message| std::cmp::Reverse(message.id));
        for message in &messages {
            let info = interactions.iter().find(|(id, _)| *id == message.id);
            if let Some((_, info)) = info {
                group.add(&row(&place, message, info));
            }
        }
        group.set_visible(!messages.is_empty());
    });
}

fn row(place: &Place, message: &Message, info: &ChatStatisticsInteractionInfo) -> adw::ActionRow {
    let seen = message
        .interaction_info
        .as_ref()
        .map_or(0, |info| info.view_count);
    let body = MessageBody::of(&message.content);
    let text = body.caption_text().unwrap_or_else(|| body.summary());
    let row = adw::ActionRow::builder()
        .use_markup(false)
        .title(snippet(&text))
        .title_lines(1)
        .subtitle(about(message.date, info.reaction_count, info.forward_count))
        .activatable(true)
        .build();
    if let Some(picture) = media::list_picture(&message.content, PICTURE) {
        let thumbnail = Thumbnail::sized(PICTURE);
        thumbnail.show_list_picture(Some(&picture));
        row.add_prefix(&thumbnail.root);
    }
    row.add_suffix(&views_label(seen.max(info.view_count)));
    let (place, id) = (place.clone(), message.id);
    row.connect_activated(move |_| post::open(&place, id));
    row
}

/// "28 Dec · 8 reactions · 10 shares", without the zeros.
pub(super) fn about(date: i32, reactions: i32, shares: i32) -> String {
    let mut parts = vec![format::format_day(date)];
    if reactions > 0 {
        parts.push(format::reactions(reactions));
    }
    if shares > 0 {
        parts.push(format::shares(shares));
    }
    parts.join(" · ")
}

pub(super) fn views_label(views: i32) -> gtk::Label {
    gtk::Label::builder()
        .label(format::views(views))
        .css_classes(["caption", "dim-label", "numeric"])
        .build()
}
