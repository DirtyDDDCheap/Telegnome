use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::glib;
use relm4::{RelmWidgetExt, gtk};
use tdlib_rs::types::{FormattedText, Message};

use super::collect::{Entries, Found, Section};
use crate::components::chat_tile::{ChatTile, ChatTileData, TileLayout};
use crate::components::custom_emoji::{Places, places_in};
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
    let tile = found_tile();
    tile.bind(&data);

    Some(gtk::ListBoxRow::builder().child(&tile.root).build())
}

/// A found message: its chat, or its sender while the search is in one chat, the date, and
/// the text with the query in bold.
pub fn message_row(
    store: &Store,
    message: &Message,
    query: &str,
    is_one_chat: bool,
) -> Option<gtk::ListBoxRow> {
    let chat = store.chats.get(&message.chat_id)?;
    let (text, places) = excerpt(&message_body::formatted_of(message), query);
    let author = store
        .preview_author(chat, message)
        .filter(|_| !is_one_chat)
        .map(|name| format!("{name}: "))
        .unwrap_or_default();
    let who = if is_one_chat {
        ChatTileData {
            title: store.sender_name(&message.sender_id),
            photo: store.sender_photo(&message.sender_id).cloned(),
            ..Default::default()
        }
    } else {
        ChatTileData::from_chat(store, chat, true)
    };
    let data = ChatTileData {
        places: places.shifted(author.len() as u32),
        ..who
    };

    let tile = found_tile();
    let date = gtk::Label::builder()
        .css_classes(["caption", "dim-label", "numeric"])
        .label(format::format_date(message.date))
        .build();
    tile.add_title_end(&date);
    tile.bind(&data);
    let author = glib::markup_escape_text(&author);
    tile.subtitle.set_markup(&format!("{author}{text}"));
    Some(gtk::ListBoxRow::builder().child(&tile.root).build())
}

fn found_tile() -> ChatTile {
    let tile = ChatTile::new(TileLayout {
        avatar_size: 40,
        row_spacing: 0,
        has_subtitle: true,
        is_heading: true,
        has_online_dot: false,
    });
    tile.root.set_margin_all(8);
    tile
}

/// Pango markup of one line of `text` around the first hit of `query`, the hit in bold.
fn excerpt(text: &FormattedText, query: &str) -> (String, Places) {
    let text = rich_text::without_spoilers(text);
    let chars: Vec<char> = text.text.chars().collect();
    let from = find(&chars, query).map_or(0, |at| lead_start(&chars, at));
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

/// Where the text before a hit begins to show: at a word, if one begins there.
fn lead_start(chars: &[char], hit: usize) -> usize {
    let from = hit.saturating_sub(LEAD_CHARS);
    if from == 0 {
        return 0;
    }
    let space = chars[from - 1..hit].iter().position(|c| c.is_whitespace());
    space.map_or(from, |space| from + space)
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

pub fn section_title(title: &str) -> gtk::Label {
    gtk::Label::builder()
        .css_classes(["heading"])
        .label(title)
        .xalign(0.0)
        .margin_start(12)
        .margin_top(8)
        .margin_bottom(4)
        .build()
}

/// What stands above the first row of a section, if anything.
pub fn set_headers(
    results: &gtk::ListBox,
    entries: &Entries,
    header: impl Fn(Section) -> Option<gtk::Widget> + 'static,
) {
    let entries = entries.clone();
    results.set_header_func(move |row, before| {
        let entries = entries.borrow();
        let section = |row: &gtk::ListBoxRow| {
            let index = usize::try_from(row.index()).ok();
            let entry = index.and_then(|index| entries.get(index));
            entry.map_or(Section::Messages, |found| found.section)
        };
        let is_first = before.is_none_or(|before| section(before) != section(row));
        let shown = is_first.then(|| header(section(row))).flatten();
        row.set_header(shown.as_ref());
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lead(text: &str, hit: &str) -> String {
        let chars: Vec<char> = text.chars().collect();
        let at = find(&chars, hit).expect("the text has the hit");
        chars[lead_start(&chars, at)..].iter().collect()
    }

    #[test]
    fn a_near_hit_keeps_the_whole_start() {
        assert_eq!(
            lead("Гірський похід у суботу", "похід"),
            "Гірський похід у суботу"
        );
    }

    #[test]
    fn a_far_hit_starts_at_a_word() {
        assert_eq!(
            lead("We could meet at the old railway station", "station"),
            "at the old railway station"
        );
    }

    #[test]
    fn a_hit_in_a_long_word_is_cut_anywhere() {
        let lead = lead("https://example.com/a/very/long/address/hit", "hit");
        assert_eq!(lead.chars().count(), LEAD_CHARS + "hit".len());
    }
}
