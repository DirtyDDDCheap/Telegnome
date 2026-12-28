//! How a channel, a group or a post is doing, in numbers and graphs.

mod boosts;
mod chart;
mod graph;
mod group;
mod overview;
mod paint;
mod post;
mod recent;
mod scale;
mod section;
mod strip;

use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk;
use tdlib_rs::enums::ChatStatistics;
use tdlib_rs::functions;
use tdlib_rs::types::ChatStatisticsChannel;

use crate::components::widgets::MenuEntry;
use crate::features::members::{Frame, Group};
use crate::libs::tdlib::{TdError, call, client_id};
use crate::modules::store::SharedStore;
use graph::Kind;
use overview::Tile;
use section::Section;

const WIDTH: i32 = 620;
const HEIGHT: i32 = 760;
/// Telegram for macOS offers the statistics of a post from here on.
const LEAST_VIEWS: i32 = 100;

/// Where a click on a person or a post leads; the dialog closes first.
pub struct Leave {
    pub to_person: Box<dyn Fn(i64)>,
    pub to_message: Box<dyn Fn(i64, i64)>,
}

/// The dialog that the pages of statistics are in.
#[derive(Clone)]
struct Place {
    frame: Frame,
    chat_id: i64,
    open_message: Rc<dyn Fn(i64, i64)>,
}

/// The item in the menu of a channel's post.
pub fn menu_entry(message_id: i64, views: i32, is_offered: bool) -> Option<MenuEntry> {
    (is_offered && views >= LEAST_VIEWS).then(|| MenuEntry {
        label: gettext("View Statistics"),
        action: "msg.statistics",
        target: Some(message_id.into()),
    })
}

/// Of a channel or a group.
pub fn present(parent: &impl IsA<gtk::Widget>, store: &SharedStore, chat_id: i64, leave: Leave) {
    let Some((dialog, place)) = dialog(store, chat_id, leave) else {
        return;
    };
    let title = if place.frame.group.is_channel {
        gettext("Channel Statistics")
    } else {
        gettext("Group Statistics")
    };
    let page = loading_page(&place, &title);
    dialog.present(Some(parent));
    relm4::spawn_local(async move {
        let request = functions::get_chat_statistics(chat_id, is_dark(), client_id());
        match call(request).await {
            Ok(ChatStatistics::Channel(it)) => page.fill(&channel(&place, &it)),
            Ok(ChatStatistics::Supergroup(it)) => page.fill(&group::content(&place, &it)),
            Err(error) => page.fail(&error),
        }
    });
}

pub fn present_post(
    parent: &impl IsA<gtk::Widget>,
    store: &SharedStore,
    chat_id: i64,
    message_id: i64,
    leave: Leave,
) {
    if let Some((dialog, place)) = dialog(store, chat_id, leave) {
        post::open(&place, message_id);
        dialog.present(Some(parent));
    }
}

fn dialog(store: &SharedStore, chat_id: i64, leave: Leave) -> Option<(adw::Dialog, Place)> {
    let group = {
        let store = store.borrow();
        Group::of(&store, store.chats.get(&chat_id)?)?
    };
    let navigation = adw::NavigationView::new();
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&navigation));
    let dialog = adw::Dialog::builder()
        .title(gettext("Statistics"))
        .content_width(WIDTH)
        .content_height(HEIGHT)
        .child(&toasts)
        .build();
    let Leave {
        to_person,
        to_message,
    } = leave;
    let weak = dialog.downgrade();
    let close = move || {
        if let Some(dialog) = weak.upgrade() {
            dialog.force_close();
        }
    };
    let closing = close.clone();
    let frame = Frame::new(store, group, &navigation, &toasts, move |id| {
        closing();
        to_person(id);
    });
    let open_message = Rc::new(move |chat_id, message_id| {
        close();
        to_message(chat_id, message_id);
    });
    Some((
        dialog,
        Place {
            frame,
            chat_id,
            open_message,
        },
    ))
}

/// The colors in the graphs are Telegram's, for one theme or the other.
fn is_dark() -> bool {
    adw::StyleManager::default().is_dark()
}

struct LoadingPage {
    stack: gtk::Stack,
}

fn loading_page(place: &Place, title: &str) -> LoadingPage {
    let stack = gtk::Stack::builder().vexpand(true).build();
    let spinner = adw::Spinner::builder()
        .width_request(32)
        .height_request(32)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    stack.add_named(&spinner, Some("loading"));
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&stack));
    place.frame.push(&adw::NavigationPage::new(&view, title));
    LoadingPage { stack }
}

impl LoadingPage {
    fn fill(&self, content: &impl IsA<gtk::Widget>) {
        self.stack.add_named(content, Some("content"));
        self.stack.set_visible_child_name("content");
    }

    fn fail(&self, error: &TdError) {
        let status = adw::StatusPage::builder()
            .icon_name("ggram-poll-symbolic")
            .title(gettext("No Statistics"))
            .description(gtk::glib::markup_escape_text(&error.to_string()))
            .build();
        self.fill(&status);
    }
}

fn channel(place: &Place, it: &ChatStatisticsChannel) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();
    let tiles = [
        Tile::of(gettext("Followers"), &it.member_count),
        Tile::percent(
            gettext("Enabled Notifications"),
            it.enabled_notifications_percentage,
        ),
        Tile::of(gettext("Views Per Post"), &it.mean_message_view_count),
        Tile::of(gettext("Shares Per Post"), &it.mean_message_share_count),
        Tile::of(
            gettext("Reactions Per Post"),
            &it.mean_message_reaction_count,
        ),
    ];
    page.add(&overview::group(tiles.into_iter().flatten()));
    page.add(&boosts::entry(place));
    let sections = [
        Section::new(gettext("Growth"), Kind::Lines, &it.member_count_graph),
        Section::new(gettext("Followers"), Kind::Lines, &it.join_graph),
        Section::new(gettext("Notifications"), Kind::Lines, &it.mute_graph),
        Section::new(
            gettext("Views by Hours (UTC)"),
            Kind::Hours,
            &it.view_count_by_hour_graph,
        ),
        Section::new(
            gettext("Views by Source"),
            Kind::Bars,
            &it.view_count_by_source_graph,
        ),
        Section::new(
            gettext("Followers by Source"),
            Kind::Bars,
            &it.join_by_source_graph,
        ),
        Section::new(gettext("Languages"), Kind::Shares, &it.language_graph),
        Section::new(
            gettext("Interactions"),
            Kind::Pair,
            &it.message_interaction_graph,
        ),
        Section::new(
            gettext("Reactions by Emoji"),
            Kind::Bars,
            &it.message_reaction_graph,
        ),
    ];
    for section in sections {
        section.add_to(&page, place.chat_id);
    }
    recent::add_to(&page, place, &it.recent_interactions);
    page
}
