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
use tdlib_rs::types::{
    FormattedText, MessageAnimatedEmoji, Sticker, TextEntity, TextEntityTypeCustomEmoji,
};

use crate::components::spoiler;
use crate::components::sticker_view::{StickerView, has_picture};
use crate::components::text_blocks::{self, Block, Fold};
use crate::features::media::animation::after_layout;
use crate::libs::tdlib::{call, client_id};

/// In a line of text.
pub const SIDE: i32 = 20;
/// In the smaller text of previews.
pub const PREVIEW_SIDE: i32 = 18;
/// Behind what matches a search: amber, which stands out from the blue of links and reads on
/// light and dark bubbles.
const FOUND_COLOR: [u8; 3] = [0xff, 0xb3, 0x00];
const FOUND_ALPHA: u16 = 0x7000;
/// Out of sight.
const NOWHERE: i32 = -10_000;
/// Marks the "…" of a cut text (PANGO_ANALYSIS_FLAG_IS_ELLIPSIS).
const IS_ELLIPSIS: u8 = 1 << 1;
/// TDLib answers for this many at a time.
const REQUEST_LIMIT: usize = 200;

/// What a text has that a label can't show by itself. Places are in bytes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Places {
    /// The custom emoji and where they are.
    pub emoji: Vec<(Range<u32>, i64)>,
    /// What is covered until a click.
    pub hidden: Vec<Range<u32>>,
}

impl Places {
    /// The places in a longer text that has `by` more bytes in front.
    pub fn shifted(mut self, by: u32) -> Self {
        let emoji = self.emoji.iter_mut().map(|(place, _)| place);
        for place in emoji.chain(&mut self.hidden) {
            *place = place.start + by..place.end + by;
        }
        self
    }
}
type OnFound = Box<dyn FnOnce(&Sticker)>;

thread_local! {
    static KNOWN: RefCell<HashMap<i64, Rc<Sticker>>> = RefCell::default();
    static WAITING: RefCell<HashMap<i64, Vec<OnFound>>> = RefCell::default();
}

/// The files of the emoji belong to an account.
pub fn clear() {
    KNOWN.take();
}

/// The id of a sticker that is a custom emoji.
pub fn id_of(sticker: &Sticker) -> Option<i64> {
    match &sticker.full_type {
        StickerFullType::CustomEmoji(emoji) => Some(emoji.custom_emoji_id),
        _ => None,
    }
}

/// The sets of the custom emoji in a text, as far as the emoji are loaded.
pub fn sets_in(text: &FormattedText) -> Vec<i64> {
    let mut sets = Vec::new();
    KNOWN.with_borrow(|known| {
        for (_, id) in places_in(text).emoji {
            let set = known.get(&id).map_or(0, |sticker| sticker.set_id);
            if set != 0 && !sets.contains(&set) {
                sets.push(set);
            }
        }
    });
    sets
}

/// The text of a message with a single emoji, and what draws it when that is no custom emoji:
/// an id that is only known here.
pub fn of_single(message: &MessageAnimatedEmoji) -> (FormattedText, Option<i64>) {
    let mut text = FormattedText {
        text: message.emoji.clone(),
        entities: Vec::new(),
    };
    let Some(sticker) = &message.animated_emoji.sticker else {
        return (text, None);
    };
    if let Some(custom_emoji_id) = id_of(sticker) {
        text.entities.push(TextEntity {
            offset: 0,
            length: text.text.encode_utf16().count() as i32,
            r#type: TextEntityType::CustomEmoji(TextEntityTypeCustomEmoji { custom_emoji_id }),
        });
        return (text, None);
    }
    // Telegram's ids of custom emoji are large.
    let id = i64::from(sticker.sticker.id);
    KNOWN.with_borrow_mut(|known| known.insert(id, Rc::new(sticker.clone())));
    (text, Some(id))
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
    /// Behind the "…" of a cut text.
    is_cut_off: Cell<bool>,
}

/// What a label shows other than its plain text.
#[derive(Default)]
struct Parts {
    spots: RefCell<Vec<Spot>>,
    /// Such as a highlight.
    extra: RefCell<Vec<pango::Attribute>>,
    /// The bytes that match a search.
    found: RefCell<Vec<Range<usize>>>,
    /// In pixels, where it isn't the label's own.
    size: Cell<Option<i32>>,
    /// The bytes of quotes and code.
    boxed: RefCell<Vec<Range<u32>>>,
    /// The bytes that are covered until a click.
    hidden: RefCell<Vec<Range<u32>>>,
}

impl Parts {
    fn is_hidden(&self, range: &Range<u32>) -> bool {
        let hidden = self.hidden.borrow();
        hidden.iter().any(|part| part.contains(&range.start))
    }
}

/// A label with pictures over its custom emoji, and grain over its hidden parts. The text keeps
/// the plain emoji: it gives the picture its place, is what gets copied, and shows until the
/// picture is there.
#[derive(Clone)]
pub struct EmojiLabel {
    pub root: gtk::Overlay,
    label: gtk::Label,
    side: Rc<Cell<i32>>,
    parts: Rc<Parts>,
    /// The grain over the hidden parts.
    cover: Rc<RefCell<Option<gtk::DrawingArea>>>,
    /// The boxes of quotes and code.
    boxes: Rc<RefCell<Option<Boxes>>>,
}

type Boxes = (gtk::DrawingArea, Vec<Block>);

impl EmojiLabel {
    pub fn new(label: &gtk::Label, side: i32) -> Self {
        let root = gtk::Overlay::builder().child(label).build();
        label
            .bind_property("visible", &root, "visible")
            .sync_create()
            .build();

        let parts: Rc<Parts> = Rc::default();
        let (placed, text) = (parts.clone(), label.clone());
        let side = Rc::new(Cell::new(side));
        let own_side = side.clone();
        root.connect_get_child_position(move |_, child| {
            let spots = placed.spots.borrow();
            let spot = spots
                .iter()
                .find(|spot| spot.picture.root().upcast_ref::<gtk::Widget>() == child)?;
            let side = own_side.get();
            let is_cut_off = is_cut_off(&text.layout(), spot.range.start);
            if spot.is_cut_off.replace(is_cut_off) != is_cut_off {
                // Not now: the label is being laid out.
                let (text, parts) = (text.clone(), placed.clone());
                glib::idle_add_local_once(move || style(&text, &parts));
            }
            Some(if is_cut_off || placed.is_hidden(&spot.range) {
                gdk::Rectangle::new(NOWHERE, NOWHERE, side, side)
            } else {
                place_of(&text, spot.range.start, side)
            })
        });
        let this = Self {
            root,
            label: label.clone(),
            side,
            parts,
            cover: Rc::default(),
            boxes: Rc::default(),
        };
        let boxes = this.boxes.clone();
        this.root.connect_get_child_position(move |root, child| {
            let boxes = boxes.borrow();
            let (area, _) = boxes.as_ref()?;
            let (across, down) = text_blocks::REACH;
            let (width, height) = (root.width() + 2 * across, root.height() + 2 * down);
            (area.upcast_ref::<gtk::Widget>() == child)
                .then(|| gdk::Rectangle::new(-across, -down, width, height))
        });
        this.style();
        this
    }

    /// The size of the emoji, and of the text where it isn't the label's own. Goes before the
    /// new text.
    pub fn set_size(&self, side: i32, text: Option<i32>) {
        if (self.side.get(), self.parts.size.get()) == (side, text) {
            return;
        }
        // Those in place have the old size.
        self.bind(Places::default());
        self.side.set(side);
        self.parts.size.set(text);
        self.style();
    }

    /// Goes with the label's new text.
    pub fn set_blocks(&self, blocks: Vec<Block>) {
        let is_same = match &*self.boxes.borrow() {
            Some((area, old)) if *old == blocks => {
                // Another text can have them in other lines.
                area.queue_draw();
                true
            }
            old => old.is_none() && blocks.is_empty(),
        };
        if is_same {
            return;
        }
        if let Some((old, _)) = self.boxes.take() {
            self.root.remove_overlay(&old);
        }
        let ranges = blocks.iter().map(|block| block.range.clone());
        self.parts.boxed.replace(ranges.collect());
        self.style();
        if blocks.is_empty() {
            return;
        }
        let area = gtk::DrawingArea::builder()
            .can_target(false)
            .css_classes(["text-blocks"])
            .build();
        let (label, drawn) = (self.label.downgrade(), blocks.clone());
        area.set_draw_func(move |area, cr, width, _| {
            if let Some(label) = label.upgrade() {
                text_blocks::draw(&label, &drawn, area, cr, width);
            }
        });
        self.root.add_overlay(&area);
        self.boxes.replace(Some((area, blocks)));
    }

    /// Calls `on_click` at a click on a quote that can be folded, unless it selected something
    /// or was on a link.
    pub fn connect_fold(&self, on_click: impl Fn(&gtk::Label) + 'static) {
        let click = gtk::GestureClick::builder()
            .button(gdk::BUTTON_PRIMARY)
            .propagation_phase(gtk::PropagationPhase::Capture)
            .build();
        let (label, boxes) = (self.label.downgrade(), Rc::downgrade(&self.boxes));
        // In the label, and in the window as the release has it.
        let pressed = Rc::new(Cell::new(None));
        let start = pressed.clone();
        click.connect_pressed(move |click, presses, x, y| {
            let place = click.current_event().and_then(|event| event.position());
            start.set(place.filter(|_| presses == 1).map(|place| ((x, y), place)));
        });
        // The label takes the presses for its selection, and gestures learn of no release then.
        let release = gtk::EventControllerLegacy::builder()
            .propagation_phase(gtk::PropagationPhase::Capture)
            .build();
        let on_release = move |event: &gdk::Event| {
            let (Some(label), Some(boxes)) = (label.upgrade(), boxes.upgrade()) else {
                return;
            };
            let (Some(((x, y), from)), Some(to)) = (pressed.take(), event.position()) else {
                return;
            };
            let is_click = (from.0 - to.0).hypot(from.1 - to.1) < 4.0;
            if !is_click || label.current_uri().is_some() {
                return;
            }
            let foldable: Vec<Range<u32>> = match &*boxes.borrow() {
                Some((_, blocks)) => blocks
                    .iter()
                    .filter(|block| block.fold != Fold::Never)
                    .map(|block| block.range.clone())
                    .collect(),
                None => return,
            };
            if spoiler::is_over(&label, &foldable, x, y) {
                on_click(&label);
            }
        };
        release.connect_event(move |_, event| {
            if event.event_type() == gdk::EventType::ButtonRelease {
                on_release(event);
            }
            glib::Propagation::Proceed
        });
        self.root.add_controller(click);
        self.root.add_controller(release);
    }

    /// Where the last quote that can be folded ends, in the widget that it gets.
    pub fn fold_end(&self) -> impl Fn(&gtk::Widget) -> Option<f32> + use<> {
        let (label, boxes) = (self.label.downgrade(), Rc::downgrade(&self.boxes));
        move |widget| {
            let (label, boxes) = (label.upgrade()?, boxes.upgrade()?);
            let boxes = boxes.borrow();
            let (_, blocks) = boxes.as_ref()?;
            let end = text_blocks::fold_end(&label, blocks)?;
            let end = label.compute_point(widget, &graphene::Point::new(0.0, end))?;
            Some(end.y())
        }
    }

    pub fn set_extra_attributes(&self, extra: Vec<pango::Attribute>) {
        self.parts.extra.replace(extra);
        self.style();
    }

    /// Marks the places that match a search.
    pub fn set_found(&self, found: Vec<Range<usize>>) {
        if *self.parts.found.borrow() != found {
            self.parts.found.replace(found);
            self.style();
        }
    }

    /// Makes what is under the pictures and the grain transparent.
    fn style(&self) {
        style(&self.label, &self.parts);
    }

    fn uncover(&self) {
        if let Some(old) = self.cover.take() {
            self.root.remove_overlay(&old);
        }
    }

    fn hide(&self, hidden: Vec<Range<u32>>) {
        self.uncover();
        if hidden.is_empty() && self.parts.hidden.borrow().is_empty() {
            return;
        }
        self.parts.hidden.replace(hidden.clone());
        self.style();
        self.root.queue_allocate();
        if hidden.is_empty() {
            return;
        }

        let cover = gtk::DrawingArea::builder().can_target(false).build();
        let label = self.label.downgrade();
        cover.set_draw_func(move |cover, cr, _, _| {
            if let Some(label) = label.upgrade() {
                spoiler::draw_over_text(&label, &hidden, cover, cr);
            }
        });
        self.root.add_overlay(&cover);
        self.cover.replace(Some(cover));
    }

    /// Uncovers the hidden parts at a click on them, unless `on_click` says no.
    pub fn uncover_on_click(&self, on_click: impl Fn() -> bool + 'static) {
        // Before the label, which would start a selection or open a link.
        let click = gtk::GestureClick::builder()
            .button(gdk::BUTTON_PRIMARY)
            .propagation_phase(gtk::PropagationPhase::Capture)
            .build();
        let (label, parts) = (self.label.downgrade(), Rc::downgrade(&self.parts));
        let cover = Rc::downgrade(&self.cover);
        click.connect_pressed(move |click, _, x, y| {
            let (Some(label), Some(parts), Some(cover)) =
                (label.upgrade(), parts.upgrade(), cover.upgrade())
            else {
                return;
            };
            if !spoiler::is_over(&label, &parts.hidden.borrow(), x, y) || !on_click() {
                return;
            }
            click.set_state(gtk::EventSequenceState::Claimed);
            parts.hidden.take();
            style(&label, &parts);
            if let Some(root) = label.parent() {
                root.queue_allocate();
            }
            let cover = cover.borrow().clone();
            if let Some(cover) = cover {
                let gone = cover.downgrade();
                spoiler::fade_out(&cover, move || {
                    if let Some(cover) = gone.upgrade() {
                        cover.set_visible(false);
                    }
                });
            }
        });
        self.root.add_controller(click);
    }

    /// Goes with the label's new text.
    pub fn bind(&self, new: Places) {
        self.hide(new.hidden);
        let new = new.emoji;
        let is_same = {
            let old = self.parts.spots.borrow();
            let old = old.iter().map(|spot| (&spot.range, spot.picture.id.get()));
            old.eq(new.iter().map(|(range, id)| (range, *id)))
        };
        if is_same {
            return;
        }
        let old = self.parts.spots.take();
        for spot in old {
            spot.picture.clear();
            self.root.remove_overlay(spot.picture.root());
        }

        let spots = new.into_iter().map(|(range, id)| {
            let picture = CustomEmoji::new(self.side.get());
            picture.show(id);
            let (label, parts) = (self.label.downgrade(), Rc::downgrade(&self.parts));
            picture.root().connect_paintable_notify(move |_| {
                if let (Some(label), Some(parts)) = (label.upgrade(), parts.upgrade()) {
                    style(&label, &parts);
                }
            });
            Spot {
                range,
                picture,
                is_cut_off: Cell::default(),
            }
        });
        self.parts.spots.replace(spots.collect());
        for spot in self.parts.spots.borrow().iter() {
            self.root.add_overlay(spot.picture.root());
        }
        self.style();
    }
}

fn place_of(label: &gtk::Label, index: u32, side: i32) -> gdk::Rectangle {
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
        dx + x + (width - side) / 2,
        dy + y + (height - side) / 2,
        side,
        side,
    )
}

fn is_cut_off(layout: &pango::Layout, index: u32) -> bool {
    if !layout.is_ellipsized() {
        return false;
    }
    let mut runs = layout.iter();
    loop {
        if let Some(run) = runs.run_readonly() {
            let item = run.item();
            let hidden = item.offset()..item.offset() + item.length();
            if item.analysis().flags() & IS_ELLIPSIS != 0 && hidden.contains(&(index as i32)) {
                return true;
            }
        }
        if !runs.next_run() {
            return false;
        }
    }
}

fn style(label: &gtk::Label, parts: &Parts) {
    let attributes = pango::AttrList::new();
    attributes.insert(pango::AttrInt::new_insert_hyphens(false));
    if let Some(size) = parts.size.get() {
        attributes.insert(pango::AttrSize::new_size_absolute(size * pango::SCALE));
    }
    for attribute in parts.extra.borrow().iter() {
        attributes.insert(attribute.clone());
    }
    for range in parts.found.borrow().iter() {
        let [red, green, blue] = FOUND_COLOR.map(|channel| u16::from(channel) * 257);
        let (start, end) = (range.start as u32, range.end as u32);
        let mut background = pango::AttrColor::new_background(red, green, blue);
        background.set_start_index(start);
        background.set_end_index(end);
        attributes.insert(background);
        let mut alpha = pango::AttrInt::new_background_alpha(FOUND_ALPHA);
        alpha.set_start_index(start);
        alpha.set_end_index(end);
        attributes.insert(alpha);
    }
    for range in parts.boxed.borrow().iter() {
        let mut taller = pango::AttrFloat::new_line_height(text_blocks::LINE_HEIGHT);
        taller.set_start_index(range.start);
        taller.set_end_index(range.end);
        attributes.insert(taller);
    }
    // The "…" looks like the first thing it hides, which must not be transparent.
    let is_replaced = |spot: &&Spot| !spot.is_cut_off.get() && has_picture(spot.picture.root());
    let (spots, hidden) = (parts.spots.borrow(), parts.hidden.borrow());
    let replaced = spots.iter().filter(is_replaced).map(|spot| &spot.range);
    for range in replaced.chain(hidden.iter()) {
        let mut unseen = pango::AttrInt::new_foreground_alpha(1);
        unseen.set_start_index(range.start);
        unseen.set_end_index(range.end);
        attributes.insert(unseen);
    }
    label.set_attributes(Some(&attributes));
}

/// The custom emoji and hidden parts of a text; Telegram counts UTF-16 units.
pub fn places_in(text: &FormattedText) -> Places {
    let emoji = text
        .entities
        .iter()
        .filter_map(|entity| match &entity.r#type {
            TextEntityType::CustomEmoji(emoji) => Some((entity, emoji.custom_emoji_id)),
            _ => None,
        });
    let emoji = emoji.map(|(entity, id)| {
        let start = byte_at(&text.text, entity.offset);
        let end = byte_at(&text.text, entity.offset + entity.length);
        (start..end, id)
    });
    Places {
        emoji: emoji.collect(),
        hidden: spoiler::parts_of(text),
    }
}

pub fn byte_at(text: &str, offset: i32) -> u32 {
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
        assert_eq!(places_in(&text).emoji, [(7..11, 1), (15..19, 2)]);
    }
}
