use std::cell::{Cell, OnceCell};
use std::rc::Rc;

use relm4::adw::prelude::*;
use relm4::gtk;
use relm4::typed_view::list::RelmListItem;
use tdlib_rs::types::{File, FormattedText, Message};

use crate::components::chat_tile::{ChatTile, ChatTileData, TileLayout};
use crate::components::custom_emoji::{EmojiLabel, PREVIEW_SIDE, places_in};
use crate::components::thumbnail::Thumbnail;
use crate::features::media::{self, ListPicture};
use crate::libs::format;
use crate::modules::message_body::{self, MessageBody};
use crate::modules::{matches, rich_text};

const PICTURE: i32 = 28;
/// Beside two lines of text.
const TILE_PICTURE: i32 = 36;
/// A match further on would be behind the end of the text.
const MAX_BEFORE: usize = 28;
/// The letters that a picture beside them takes the room of.
const PICTURE_CHARS: usize = 8;
const MAX_BEFORE_IN_TWO_LINES: usize = 56;
/// What stays before such a match.
const BEFORE: usize = 12;

pub struct Author {
    pub name: String,
    pub photo: Option<File>,
}

pub struct SearchResultRow {
    pub message_id: i64,
    author: Author,
    /// Whether the messages have different ones.
    has_authors: bool,
    date: String,
    /// The whole text in one line.
    text: FormattedText,
    picture: Option<ListPicture>,
    query: String,
    /// In the panel: a tile with two lines of text. One line otherwise.
    is_docked: Rc<Cell<bool>>,
}

impl SearchResultRow {
    pub fn new(
        message: &Message,
        author: Author,
        has_authors: bool,
        query: &str,
        is_docked: Rc<Cell<bool>>,
    ) -> Self {
        let body = MessageBody::of(&message.content);
        // The picture says already what it is.
        let text = match body.formatted() {
            Some(text) => text.clone(),
            None => message_body::formatted_of(message),
        };
        Self {
            message_id: message.id,
            author,
            has_authors,
            date: format::format_date(message.date),
            text: rich_text::one_line(&rich_text::without_spoilers(&text), usize::MAX),
            picture: media::list_picture(&message.content, TILE_PICTURE),
            query: query.to_owned(),
            is_docked,
        }
    }
}

/// The part of the line that has the first match in view.
fn around_match(line: &FormattedText, query: &str, max_before: usize) -> FormattedText {
    let first = matches::find(&line.text, query).into_iter().next();
    let before = first.map_or(0, |range| line.text[..range.start].chars().count());
    let rest = (before > max_before).then(|| {
        let start = before - BEFORE;
        let from = line.text.char_indices().nth(start)?.0;
        // From the start of a word, if one is near.
        let word = line.text[from..].find(' ').filter(|&at| {
            let skipped = line.text[from..from + at].chars().count();
            skipped < BEFORE
        });
        let skipped = word.map_or(0, |at| at + 1);
        let from = from + skipped;
        let start = line.text[..from].chars().count();
        let (rest, _) = rich_text::part(line, start, &line.text[from..])?;
        Some(rich_text::join([rich_text::plain("…"), rest], ""))
    });
    message_body::formatted_snippet(&rest.flatten().unwrap_or_else(|| line.clone()))
}

#[derive(Default)]
pub struct SearchResultWidgets {
    line: OnceCell<Line>,
    tile: OnceCell<Tile>,
}

struct Line {
    root: gtk::Box,
    picture: Thumbnail,
    author: gtk::Label,
    date: gtk::Label,
    text: gtk::Label,
    places: EmojiLabel,
}

struct Tile {
    tile: ChatTile,
    picture: Thumbnail,
    date: gtk::Label,
}

impl Tile {
    fn new() -> Self {
        let tile = ChatTile::new(TileLayout {
            avatar_size: 40,
            row_spacing: 0,
            has_subtitle: true,
            is_heading: true,
            has_online_dot: false,
        });
        tile.reserve_two_lines();
        tile.subtitle.set_lines(2);
        let picture = Thumbnail::sized(TILE_PICTURE);
        picture.root.set_valign(gtk::Align::Start);
        picture.root.set_margin_top(2);
        picture.root.set_margin_end(4);
        tile.add_subtitle_start(&picture.root);
        let date = gtk::Label::builder()
            .css_classes(["caption", "dim-label", "numeric"])
            .build();
        tile.add_title_end(&date);
        Self {
            tile,
            picture,
            date,
        }
    }

    fn show(&self, row: &SearchResultRow) {
        let text = around_match(&row.text, &row.query, MAX_BEFORE_IN_TWO_LINES);
        self.tile.bind(&ChatTileData {
            title: row.author.name.clone(),
            photo: row.author.photo.clone(),
            places: places_in(&text),
            subtitle: text.text.clone(),
            ..Default::default()
        });
        self.tile.set_found(matches::find(&text.text, &row.query));
        self.picture.show_list_picture(row.picture.as_ref());
        self.date.set_label(&row.date);
    }
}

impl Line {
    fn new() -> Self {
        let label = |classes: &[&str]| {
            gtk::Label::builder()
                .css_classes(classes.to_vec())
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .single_line_mode(true)
                .build()
        };
        let picture = Thumbnail::sized(PICTURE);
        let author = label(&["heading"]);
        author.set_max_width_chars(16);
        let text = label(&[]);
        let places = EmojiLabel::new(&text, PREVIEW_SIDE);
        places.root.set_hexpand(true);
        let date = label(&["caption", "dim-label", "numeric"]);
        date.set_ellipsize(gtk::pango::EllipsizeMode::None);

        let root = gtk::Box::builder().spacing(8).build();
        root.append(&author);
        root.append(&picture.root);
        root.append(&places.root);
        root.append(&date);
        Self {
            root,
            picture,
            author,
            date,
            text,
            places,
        }
    }

    fn show(&self, row: &SearchResultRow) {
        let room = match row.picture {
            Some(_) => MAX_BEFORE - PICTURE_CHARS,
            None => MAX_BEFORE,
        };
        let text = around_match(&row.text, &row.query, room);
        self.picture.show_list_picture(row.picture.as_ref());
        self.author.set_visible(row.has_authors);
        self.author.set_label(&row.author.name);
        self.date.set_label(&row.date);
        self.text.set_label(&text.text);
        self.places.set_found(matches::find(&text.text, &row.query));
        self.places.bind(places_in(&text));
    }
}

impl RelmListItem for SearchResultRow {
    type Root = gtk::Box;
    type Widgets = SearchResultWidgets;

    fn setup(_item: &gtk::ListItem) -> (gtk::Box, SearchResultWidgets) {
        (gtk::Box::default(), SearchResultWidgets::default())
    }

    fn bind(&mut self, widgets: &mut SearchResultWidgets, root: &mut gtk::Box) {
        let is_docked = self.is_docked.get();
        if is_docked {
            let tile = widgets.tile.get_or_init(|| {
                let tile = Tile::new();
                root.append(&tile.tile.root);
                tile
            });
            tile.show(self);
        } else {
            let line = widgets.line.get_or_init(|| {
                let line = Line::new();
                root.append(&line.root);
                line
            });
            line.show(self);
        }
        if let Some(tile) = widgets.tile.get() {
            tile.tile.root.set_visible(is_docked);
        }
        if let Some(line) = widgets.line.get() {
            line.root.set_visible(!is_docked);
        }
    }

    fn unbind(&mut self, widgets: &mut SearchResultWidgets, _root: &mut gtk::Box) {
        if let Some(tile) = widgets.tile.get() {
            tile.picture.show_list_picture(None);
        }
        if let Some(line) = widgets.line.get() {
            line.picture.show_list_picture(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_match_moves_to_the_start_of_the_line() {
        let text = rich_text::plain("Перші слова довгого повідомлення про щось і youtube далі");
        assert_eq!(
            around_match(&text, "youtube", MAX_BEFORE).text,
            "…про щось і youtube далі"
        );
        let early = rich_text::plain("Нове на youtube");
        let shown = |query| around_match(&early, query, MAX_BEFORE).text;
        assert_eq!(shown("youtube"), "Нове на youtube");
        assert_eq!(shown(""), "Нове на youtube");
    }
}
