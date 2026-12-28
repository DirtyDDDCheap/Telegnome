//! Photos and videos sent together. Each stays a row of its own in the list, so message ids
//! keep working everywhere; the first row draws the whole album and the others take no space.

use std::cell::RefCell;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::prelude::*;
use tdlib_rs::types::FormattedText;

use super::bubble_media::MediaContent;
use super::picking;
use super::stats::{SharedStats, Stamp};
use super::{MessageRow, SharedTranslation};
use crate::components::name_tag;
use crate::components::new_row::part;
use crate::features::media::{Media, MediaKind};

pub const WIDTH: i32 = 400;
pub const GAP: i32 = 3;
const MIN_ROW_HEIGHT: f64 = 90.0;
const MAX_ROW_HEIGHT: f64 = 300.0;
/// A tile is never thinner or flatter than this, whatever the picture is.
const MIN_ASPECT: f64 = 0.67;
const MAX_ASPECT: f64 = 1.8;

#[derive(Clone, PartialEq)]
pub struct Album {
    pub items: Vec<(i64, Media)>,
    /// The caption of the album's message that has one.
    pub markup: String,
    pub plain: String,
    pub formatted: Option<FormattedText>,
    pub is_text_above: bool,
    pub translation: SharedTranslation,
    /// Of the message that carries the album's comments, or else the first.
    pub stats_id: i64,
    pub stats: SharedStats,
    /// Its pictures are in one message.
    pub is_one_message: bool,
}

/// One picture of an album, in whose place a press picks only that one.
const TILE_CLASS: &str = "album-tile";

/// The message whose picture `widget` is, if it is one of an album.
pub fn tile_message(widget: &gtk::Widget) -> Option<i64> {
    widget
        .has_css_class(TILE_CLASS)
        .then(|| name_tag::id(widget))?
}

/// Whether both belong to one album that is drawn as a grid. Albums of files stay separate cards.
pub fn is_same_album(row: &MessageRow, next: &MessageRow) -> bool {
    let is_tile = |row: &MessageRow| {
        row.media
            .as_ref()
            .is_some_and(|media| matches!(media.kind, MediaKind::Photo | MediaKind::Video))
    };
    row.album_id != 0
        && row.album_id == next.album_id
        && row.sender_key == next.sender_key
        && is_tile(row)
        && is_tile(next)
}

/// Turns each run of one album's rows into a leading row with the grid and hidden rows.
pub fn combine(rows: &mut [MessageRow]) {
    let mut start = 0;
    while start < rows.len() {
        let mut end = start + 1;
        while end < rows.len() && is_same_album(&rows[end - 1], &rows[end]) {
            end += 1;
        }
        combine_run(&mut rows[start..end]);
        start = end;
    }
}

fn combine_run(run: &mut [MessageRow]) {
    let ends_group = run.last().is_some_and(|row| row.ends_group);
    let album = (run.len() > 1).then(|| {
        let caption = run.iter().find(|row| !row.plain.is_empty());
        let commented = run
            .iter()
            .find(|row| row.stats.borrow().comments.is_some())
            .unwrap_or(&run[0]);
        Album {
            items: run
                .iter()
                .filter_map(|row| Some((row.id, row.media.clone()?)))
                .collect(),
            markup: caption.map(|row| row.markup.clone()).unwrap_or_default(),
            plain: caption.map(|row| row.plain.clone()).unwrap_or_default(),
            formatted: caption.and_then(|row| row.formatted.clone()),
            is_text_above: caption.is_some_and(|row| row.is_text_above == Some(true)),
            translation: caption.unwrap_or(&run[0]).translation.clone(),
            stats_id: commented.id,
            stats: commented.stats.clone(),
            is_one_message: false,
        }
    });
    let Some((lead, rest)) = run.split_first_mut() else {
        return;
    };
    lead.is_hidden = false;
    lead.ends_group = ends_group;
    lead.album = album.or_else(|| of_paid(lead));
    for row in rest {
        row.is_hidden = true;
        row.album = None;
    }
}

/// Several pictures that are sold together.
fn of_paid(row: &MessageRow) -> Option<Album> {
    (row.paid.len() > 1).then(|| Album {
        items: row.paid.iter().map(|it| (row.id, it.clone())).collect(),
        markup: row.markup.clone(),
        plain: row.plain.clone(),
        formatted: row.formatted.clone(),
        is_text_above: row.is_text_above == Some(true),
        translation: row.translation.clone(),
        stats_id: row.id,
        stats: row.stats.clone(),
        is_one_message: true,
    })
}

/// Rows of tile sizes: each row fills the width, its height follows from its pictures.
pub fn layout(sizes: &[(i32, i32)], full_width: i32) -> Vec<Vec<(i32, i32)>> {
    let scale = f64::from(full_width) / f64::from(WIDTH);
    let aspects: Vec<f64> = sizes
        .iter()
        .map(|&(width, height)| {
            (f64::from(width) / f64::from(height.max(1))).clamp(MIN_ASPECT, MAX_ASPECT)
        })
        .collect();
    let counts: &[usize] = match aspects.len() {
        0 | 1 => &[1],
        2 if aspects.iter().all(|aspect| *aspect > 1.5) => &[1, 1],
        2 => &[2],
        3 if aspects[0] < 1.0 => &[3],
        3 => &[1, 2],
        4 => &[2, 2],
        5 => &[2, 3],
        6 => &[3, 3],
        7 => &[2, 2, 3],
        8 => &[2, 3, 3],
        9 => &[3, 3, 3],
        _ => &[3, 3, 4],
    };

    let mut rest = aspects.as_slice();
    counts
        .iter()
        .map(|&count| {
            let (row, after) = rest.split_at(count.min(rest.len()));
            rest = after;
            let total: f64 = row.iter().sum();
            let width = f64::from(full_width - GAP * (row.len() as i32 - 1));
            let height = (width / total).clamp(MIN_ROW_HEIGHT * scale, MAX_ROW_HEIGHT * scale);
            row.iter()
                .map(|aspect| ((width * aspect / total) as i32, height as i32))
                .collect()
        })
        .collect()
}

#[derive(Clone)]
struct Tile {
    content: MediaContent,
    check: gtk::Image,
}

impl Tile {
    fn new() -> Self {
        let content = MediaContent::new();
        let check = gtk::Image::builder()
            .icon_name("ggram-check-symbolic")
            .pixel_size(14)
            .css_classes(["selection-check"])
            .halign(gtk::Align::End)
            .valign(gtk::Align::Start)
            .can_target(false)
            .build();
        content.add_over_picture(&check);
        Self { content, check }
    }

    fn show_pick(&self) {
        let is_picked = picking::is_picked(self.content.message_id.get());
        for (class, is_set) in [("shown", picking::is_on()), ("picked", is_picked)] {
            if is_set {
                self.check.add_css_class(class);
            } else {
                self.check.remove_css_class(class);
            }
        }
    }
}

/// The grid's widgets. The tiles are reused by the messages that this row shows later.
#[derive(Clone)]
pub struct AlbumContent {
    pub root: gtk::Box,
    tiles: Rc<RefCell<Vec<Tile>>>,
}

impl AlbumContent {
    pub fn new() -> Self {
        let root = part()
            .orientation(gtk::Orientation::Vertical)
            .spacing(GAP)
            .css_classes(["album"])
            .overflow(gtk::Overflow::Hidden)
            .hexpand(false)
            .hexpand_set(true)
            .visible(false)
            .build();
        Self {
            root,
            tiles: Rc::default(),
        }
    }

    /// Returns whether the time is on the last picture instead of in the text row.
    pub fn bind(&self, album: Option<&Album>, can_stamp: bool, date: &Stamp) -> bool {
        self.unbind();
        self.root.set_visible(album.is_some());
        let Some(album) = album else {
            return false;
        };

        let mut tiles = self.tiles.borrow_mut();
        while tiles.len() < album.items.len() {
            tiles.push(Tile::new());
        }
        let sizes: Vec<(i32, i32)> = album.items.iter().map(|(_, media)| media.size).collect();
        let mut tiles = album.items.iter().zip(tiles.iter()).enumerate();
        let has_stamp = can_stamp && (album.plain.is_empty() || album.is_text_above);
        for row_sizes in layout(&sizes, WIDTH) {
            let row = part().spacing(GAP).build();
            for (size, (index, ((id, media), tile))) in row_sizes.into_iter().zip(&mut tiles) {
                let media = Media {
                    size,
                    ..media.clone()
                };
                let is_last = index + 1 == album.items.len();
                let content = &tile.content;
                content
                    .part
                    .set(album.is_one_message.then_some(index as i32));
                content.bind(*id, Some(&media), is_last && has_stamp, date);
                content.picture_box.set_hexpand(true);
                content.picture_box.add_css_class(TILE_CLASS);
                name_tag::set(&content.picture_box, id.to_string());
                tile.show_pick();
                row.append(&content.picture_box);
            }
            self.root.append(&row);
        }
        has_stamp
    }

    /// The message whose picture `widget` belongs to.
    pub fn message_at(&self, widget: &gtk::Widget) -> Option<i64> {
        self.tiles
            .borrow()
            .iter()
            .map(|tile| &tile.content)
            .find(|tile| widget.is_ancestor(&tile.picture_box) || widget == &tile.picture_box)
            .map(|tile| tile.message_id.get())
    }

    pub fn set_views(&self, count: i32) {
        for tile in self.tiles.borrow().iter() {
            tile.content.set_views(count);
        }
    }

    /// Shows which pictures are picked now.
    pub fn show_picks(&self) {
        self.tiles.borrow().iter().for_each(Tile::show_pick);
    }

    /// Lights up the picture of one message, or none.
    pub fn light_up(&self, message_id: Option<i64>) {
        for Tile { content: tile, .. } in self.tiles.borrow().iter() {
            let is_lit = message_id == Some(tile.message_id.get());
            super::set_lit(&tile.picture_box, is_lit);
        }
    }

    pub fn unbind(&self) {
        for Tile { content: tile, .. } in self.tiles.borrow().iter() {
            tile.unbind();
            if let Some(row) = tile.picture_box.parent().and_downcast::<gtk::Box>() {
                row.remove(&tile.picture_box);
            }
        }
        while let Some(row) = self.root.first_child() {
            self.root.remove(&row);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_picture_gets_a_tile() {
        for count in 1..=10 {
            for size in [(400, 300), (300, 400), (1000, 100), (100, 1000)] {
                let rows = layout(&vec![size; count], WIDTH);
                assert_eq!(rows.iter().map(Vec::len).sum::<usize>(), count);
                for row in rows {
                    let width: i32 = row.iter().map(|(width, _)| width).sum();
                    let gaps = GAP * (row.len() as i32 - 1);
                    assert!(width + gaps <= WIDTH && width + gaps > WIDTH - 10);
                    assert!(row.iter().all(|(_, height)| *height >= 90));
                }
            }
        }
    }
}
