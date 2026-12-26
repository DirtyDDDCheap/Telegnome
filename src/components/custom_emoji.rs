//! Custom emoji: small stickers that stand for an emoji in a text or a reaction.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::{gdk, glib, graphene, pango};
use tdlib_rs::enums::{StickerFullType, Stickers, TextEntityType};
use tdlib_rs::functions;
use tdlib_rs::types::{FormattedText, Sticker};

use crate::components::sticker_view::{StickerView, has_picture};
use crate::features::media::animation::after_layout;
use crate::libs::tdlib::{call, client_id};

/// In a line of text.
pub const SIDE: i32 = 20;
/// TDLib answers for this many at a time.
const REQUEST_LIMIT: usize = 200;

type OnFound = Box<dyn FnOnce(&Sticker)>;

thread_local! {
    static KNOWN: RefCell<HashMap<i64, Rc<Sticker>>> = RefCell::default();
    static WAITING: RefCell<HashMap<i64, Vec<OnFound>>> = RefCell::default();
}

/// The id of a sticker that is a custom emoji.
pub fn id_of(sticker: &Sticker) -> Option<i64> {
    match &sticker.full_type {
        StickerFullType::CustomEmoji(emoji) => Some(emoji.custom_emoji_id),
        _ => None,
    }
}

/// Drawn in one color, which is the text's.
pub fn takes_text_color(sticker: &Sticker) -> bool {
    matches!(&sticker.full_type, StickerFullType::CustomEmoji(emoji) if emoji.needs_repainting)
}

/// Calls back at once with a known emoji. The others are asked for together.
pub fn find(id: i64, on_found: impl FnOnce(&Sticker) + 'static) {
    if let Some(sticker) = KNOWN.with_borrow(|known| known.get(&id).cloned()) {
        on_found(&sticker);
        return;
    }
    let is_first = WAITING.with_borrow_mut(|waiting| {
        waiting.entry(id).or_default().push(Box::new(on_found));
        waiting.len() == 1
    });
    if is_first {
        glib::spawn_future_local(async {
            after_layout().await;
            let mut waiting = WAITING.take();
            let ids: Vec<i64> = waiting.keys().copied().collect();
            for ids in ids.chunks(REQUEST_LIMIT) {
                for sticker in request(ids.to_vec()).await {
                    let Some(id) = id_of(&sticker) else {
                        continue;
                    };
                    let sticker = Rc::new(sticker);
                    KNOWN.with_borrow_mut(|known| known.insert(id, sticker.clone()));
                    for on_found in waiting.remove(&id).unwrap_or_default() {
                        on_found(&sticker);
                    }
                }
            }
        });
    }
}

async fn request(ids: Vec<i64>) -> Vec<Sticker> {
    match call(functions::get_custom_emoji_stickers(ids, client_id())).await {
        Ok(Stickers::Stickers(found)) => found.stickers,
        Err(_) => Vec::new(),
    }
}

/// Shows one custom emoji. It loads when it is first on the screen, not when it is made.
#[derive(Clone)]
pub struct CustomEmoji {
    view: StickerView,
    side: i32,
    id: Rc<Cell<i64>>,
    /// The id that was looked up last.
    loaded: Rc<Cell<i64>>,
}

impl CustomEmoji {
    pub fn new(side: i32) -> Self {
        let this = Self {
            view: StickerView::new(),
            side,
            id: Rc::default(),
            loaded: Rc::default(),
        };
        let (id, loaded) = (this.id.clone(), this.loaded.clone());
        let view = this.view.downgrade();
        this.view.root.connect_map(move |_| {
            if let Some(view) = view.upgrade() {
                let (id, loaded) = (id.clone(), loaded.clone());
                load_later(Self {
                    view,
                    side,
                    id,
                    loaded,
                });
            }
        });
        this
    }

    pub fn root(&self) -> &gtk::Picture {
        &self.view.root
    }

    pub fn show(&self, id: i64) {
        if self.id.replace(id) == id {
            return;
        }
        self.loaded.set(0);
        self.view.clear();
        self.view.root.set_size_request(self.side, self.side);
        if self.view.root.is_mapped() {
            load_later(self.clone());
        }
    }

    pub fn clear(&self) {
        self.id.set(0);
        self.loaded.set(0);
        self.view.clear();
    }

    fn load(self) {
        let id = self.id.get();
        if id == 0 || self.loaded.replace(id) == id {
            return;
        }
        find(id, move |sticker| {
            if self.id.get() == id {
                self.view
                    .show_sticker(sticker, self.side, (self.side, self.side));
            }
        });
    }
}

/// A list maps rows far outside its view for a moment, until they are laid out.
fn load_later(emoji: CustomEmoji) {
    glib::spawn_future_local(async move {
        after_layout().await;
        if emoji.view.root.is_mapped() {
            emoji.load();
        }
    });
}

struct Spot {
    /// The bytes of the emoji that the picture stands for.
    range: Range<u32>,
    picture: CustomEmoji,
}

/// A label with pictures over its custom emoji. The text keeps the plain emoji: it gives the
/// picture its place, is what gets copied, and shows until the picture is there.
#[derive(Clone)]
pub struct EmojiLabel {
    pub root: gtk::Overlay,
    label: gtk::Label,
    spots: Rc<RefCell<Vec<Spot>>>,
    /// Such as a highlight.
    extra: Rc<RefCell<Vec<pango::Attribute>>>,
}

impl EmojiLabel {
    pub fn new(label: &gtk::Label) -> Self {
        let root = gtk::Overlay::builder().child(label).build();
        label
            .bind_property("visible", &root, "visible")
            .sync_create()
            .build();

        let spots: Rc<RefCell<Vec<Spot>>> = Rc::default();
        let (placed, text) = (spots.clone(), label.clone());
        root.connect_get_child_position(move |_, child| {
            let spots = placed.borrow();
            let spot = spots
                .iter()
                .find(|spot| spot.picture.root().upcast_ref::<gtk::Widget>() == child)?;
            Some(place_of(&text, spot.range.start))
        });
        let this = Self {
            root,
            label: label.clone(),
            spots,
            extra: Rc::default(),
        };
        this.style();
        this
    }

    pub fn set_extra_attributes(&self, extra: Vec<pango::Attribute>) {
        self.extra.replace(extra);
        self.style();
    }

    /// Makes the emoji under the pictures transparent.
    fn style(&self) {
        style(&self.label, &self.spots.borrow(), &self.extra.borrow());
    }

    /// Goes with the label's new text.
    pub fn bind(&self, text: Option<&FormattedText>) {
        let old = self.spots.take();
        let new = text.map(emoji_in).unwrap_or_default();
        if old.is_empty() && new.is_empty() {
            return;
        }
        for spot in old {
            spot.picture.clear();
            self.root.remove_overlay(spot.picture.root());
        }

        let spots = new.into_iter().map(|(range, id)| {
            let picture = CustomEmoji::new(SIDE);
            picture.show(id);
            let (label, extra) = (self.label.downgrade(), self.extra.clone());
            let spots = Rc::downgrade(&self.spots);
            picture.root().connect_paintable_notify(move |_| {
                if let (Some(label), Some(spots)) = (label.upgrade(), spots.upgrade()) {
                    style(&label, &spots.borrow(), &extra.borrow());
                }
            });
            Spot { range, picture }
        });
        self.spots.replace(spots.collect());
        for spot in self.spots.borrow().iter() {
            self.root.add_overlay(spot.picture.root());
        }
        self.style();
    }
}

fn place_of(label: &gtk::Label, index: u32) -> gdk::Rectangle {
    let (left, top) = label.layout_offsets();
    let place = label.layout().index_to_pos(index as i32);
    let units = |size: i32| size / pango::SCALE;
    let (width, height) = (units(place.width().abs()), units(place.height()));
    let x = left + units(place.x().min(place.x() + place.width()));
    let y = top + units(place.y());
    let bounds = label
        .parent()
        .and_then(|parent| label.compute_point(&parent, &graphene::Point::new(0.0, 0.0)));
    let (dx, dy) = bounds.map_or((0, 0), |origin| (origin.x() as i32, origin.y() as i32));
    gdk::Rectangle::new(
        dx + x + (width - SIDE) / 2,
        dy + y + (height - SIDE) / 2,
        SIDE,
        SIDE,
    )
}

fn style(label: &gtk::Label, spots: &[Spot], extra: &[pango::Attribute]) {
    let attributes = pango::AttrList::new();
    attributes.insert(pango::AttrInt::new_insert_hyphens(false));
    for attribute in extra {
        attributes.insert(attribute.clone());
    }
    for spot in spots.iter().filter(|spot| has_picture(spot.picture.root())) {
        let mut hidden = pango::AttrInt::new_foreground_alpha(1);
        hidden.set_start_index(spot.range.start);
        hidden.set_end_index(spot.range.end);
        attributes.insert(hidden);
    }
    label.set_attributes(Some(&attributes));
}

/// The custom emoji of a text and their places in bytes; Telegram counts UTF-16 units.
fn emoji_in(text: &FormattedText) -> Vec<(Range<u32>, i64)> {
    let emoji = text
        .entities
        .iter()
        .filter_map(|entity| match &entity.r#type {
            TextEntityType::CustomEmoji(emoji) => Some((entity, emoji.custom_emoji_id)),
            _ => None,
        });
    emoji
        .map(|(entity, id)| {
            let start = byte_at(&text.text, entity.offset);
            let end = byte_at(&text.text, entity.offset + entity.length);
            (start..end, id)
        })
        .collect()
}

fn byte_at(text: &str, offset: i32) -> u32 {
    let mut units = 0;
    let found = text.char_indices().find(|(_, c)| {
        let is_there = units >= offset;
        units += c.len_utf16() as i32;
        is_there
    });
    found.map_or(text.len(), |(index, _)| index) as u32
}

#[cfg(test)]
mod tests {
    use tdlib_rs::types::{TextEntity, TextEntityTypeCustomEmoji};

    use super::*;

    #[test]
    fn places_in_bytes() {
        let emoji = |offset, custom_emoji_id| TextEntity {
            offset,
            length: 2,
            r#type: TextEntityType::CustomEmoji(TextEntityTypeCustomEmoji { custom_emoji_id }),
        };
        let text = FormattedText {
            text: "Так 😀 і 😎".into(),
            entities: vec![emoji(4, 1), emoji(9, 2)],
        };
        assert_eq!(emoji_in(&text), [(7..11, 1), (15..19, 2)]);
    }
}
