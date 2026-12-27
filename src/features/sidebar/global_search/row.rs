use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::glib;
use relm4::{RelmWidgetExt, gtk};
use tdlib_rs::types::{FormattedText, Message};

use super::collect::{Entries, Found, Section};
use crate::components::chat_tile::{ChatTile, ChatTileData, TileLayout};
use crate::components::custom_emoji::{EmojiLabel, PREVIEW_SIDE, Places, places_in};
use crate::libs::format;
use crate::modules::message_body;
use crate::modules::rich_text;
use crate::modules::store;
use crate::modules::store::Store;

/// Characters kept before the first hit, so a hit deep in a long message still shows.
const LEAD_CHARS: usize = 20;

pub fn tile_data(store: &Store, found: Found) -> Option<ChatTileData> {
    Some(if found.is_user {
        let user = store.users.get(&found.id)?;
        let username = user
            .usernames
            .as_ref()
            .and_then(|u| u.active_usernames.first())
            .map_or_else(|| gettext("Contact"), |name| format!("@{name}"));
        ChatTileData {
            title: store::user_name(user),
            subtitle: username,
            places: Places::default(),
            photo: user.profile_photo.as_ref().map(|p| p.small.clone()),
            special: None,
            identity: None,
            is_online: false,
        }
    } else {
        let chat = store.chats.get(&found.id)?;
        ChatTileData {
            subtitle: message_body::snippet(&store.result_subtitle(chat)),
            ..ChatTileData::from_chat(store, chat, true)
        }
    })
}

pub fn row(store: &Store, found: Found) -> Option<gtk::ListBoxRow> {
    let data = tile_data(store, found)?;
    let tile = ChatTile::new(TileLayout {
        avatar_size: 40,
        row_spacing: 0,
        has_subtitle: true,
        is_heading: true,
        has_online_dot: false,
    });
    tile.root.set_margin_all(8);
    tile.bind(&data);

    Some(gtk::ListBoxRow::builder().child(&tile.root).build())
}

/// A message of a message tab: chat title, date, and the text with the query in bold.
pub fn message_row(store: &Store, message: &Message, query: &str) -> Option<gtk::ListBoxRow> {
    let chat = store.chats.get(&message.chat_id)?;
    let title = store.display_title(chat);
    let date = format!(
        "{}, {}",
        format::format_day(message.date),
        format::format_time(message.date)
    );
    let (excerpt, places) = excerpt(&message_body::formatted_of(message), query);
    let text = gtk::Label::builder()
        .css_classes(["dim-label"])
        .use_markup(true)
        .label(&excerpt)
        .xalign(0.0)
        .single_line_mode(true)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    let text = EmojiLabel::new(&text, PREVIEW_SIDE);
    text.bind(places);
    let text_root = &text.root;

    relm4::view! {
        root = gtk::Box {
            set_orientation: gtk::Orientation::Vertical,
            set_spacing: 4,
            set_margin_all: 8,

            gtk::Box {
                set_spacing: 8,

                gtk::Label {
                    add_css_class: "heading",
                    set_label: &title,
                    set_xalign: 0.0,
                    set_hexpand: true,
                    set_ellipsize: gtk::pango::EllipsizeMode::End,
                },

                gtk::Label {
                    add_css_class: "caption",
                    add_css_class: "dim-label",
                    add_css_class: "numeric",
                    set_label: &date,
                },
            },

            #[local_ref]
            text_root -> gtk::Overlay {},
        }
    }

    Some(gtk::ListBoxRow::builder().child(&root).build())
}

/// Pango markup of one line of `text` around the first hit of `query`, the hit in bold.
fn excerpt(text: &FormattedText, query: &str) -> (String, Places) {
    let text = rich_text::without_spoilers(text);
    let chars: Vec<char> = text.text.chars().collect();
    let from = find(&chars, query).map_or(0, |at| at.saturating_sub(LEAD_CHARS));
    let rest: String = chars[from..].iter().collect();
    let rest = rich_text::part(&text, from, &rest).map(|(rest, _)| rest);
    let shown = message_body::formatted_snippet(&rest.unwrap_or_default());
    let line: Vec<char> = shown.text.chars().collect();
    let lead = if from > 0 { "…" } else { "" };

    let markup = match find(&line, query) {
        Some(at) => {
            let end = at + query.chars().count();
            format!(
                "{lead}{}<b>{}</b>{}",
                escape(&line[..at]),
                escape(&line[at..end]),
                escape(&line[end..])
            )
        }
        None => format!("{lead}{}", escape(&line)),
    };
    (markup, places_in(&shown).shifted(lead.len() as u32))
}

fn escape(chars: &[char]) -> String {
    String::from(glib::markup_escape_text(&chars.iter().collect::<String>()))
}

/// Index of the first match of `query` in `chars`, ignoring case.
fn find(chars: &[char], query: &str) -> Option<usize> {
    let count = query.chars().count();
    if count == 0 {
        return None;
    }

    let needle: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
    chars.windows(count).position(|window| {
        window
            .iter()
            .flat_map(|c| c.to_lowercase())
            .eq(needle.iter().copied())
    })
}

/// `title` names a section; one without a title gets no header.
pub fn set_headers(
    results: &gtk::ListBox,
    entries: &Entries,
    title: fn(Section) -> Option<String>,
) {
    let entries = entries.clone();
    results.set_header_func(move |row, before| {
        let entries = entries.borrow();
        let section = |row: &gtk::ListBoxRow| {
            usize::try_from(row.index())
                .ok()
                .and_then(|i| entries.get(i))
                .map(|found| found.section)
        };
        let shown = section(row).filter(|_| section(row) != before.and_then(section));
        if let Some(title) = shown.and_then(title) {
            let label = gtk::Label::new(Some(&title));
            label.add_css_class("heading");
            label.set_xalign(0.0);
            label.set_margin_start(12);
            label.set_margin_top(8);
            label.set_margin_bottom(4);
            row.set_header(Some(&label));
        } else {
            row.set_header(None::<&gtk::Widget>);
        }
    });
}
