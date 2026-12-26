//! Shows the pictures of custom emoji in the text box, over the plain emoji they stand for.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::{gdk, glib};

use super::rich_text::RichText;
use crate::components::custom_emoji::{CustomEmoji, SIDE};
use crate::components::sticker_view::has_picture;

/// Pango takes no opacity at all for no color.
const HIDDEN: gdk::RGBA = gdk::RGBA::new(0.0, 0.0, 0.0, 0.001);

struct Pictures {
    text: RichText,
    shown: RefCell<Vec<Picture>>,
    is_waiting: Cell<bool>,
}

pub fn install(view: &gtk::TextView, text: &RichText) {
    let pictures = Rc::new(Pictures {
        text: text.clone(),
        shown: RefCell::default(),
        is_waiting: Cell::default(),
    });
    let place = {
        let view = view.downgrade();
        move || {
            if let Some(view) = view.upgrade() {
                pictures.place_later(&view);
            }
        }
    };
    let (on_tag, on_width) = (place.clone(), place.clone());
    text.buffer.connect_changed(move |_| place());
    text.buffer.connect_apply_tag(move |_, _, _, _| on_tag());
    // Another width breaks the lines in other places.
    if let Some(adjustment) = view.hadjustment() {
        adjustment.connect_page_size_notify(move |_| on_width());
    }
}

impl Pictures {
    /// Once the text has its new layout.
    fn place_later(self: &Rc<Self>, view: &gtk::TextView) {
        let has_work = !self.shown.borrow().is_empty() || self.text.has_custom_emoji();
        if !has_work || self.is_waiting.replace(true) {
            return;
        }
        let this = self.clone();
        let is_laid_out = Cell::new(false);
        view.add_tick_callback(move |view, _| {
            if !is_laid_out.replace(true) {
                return glib::ControlFlow::Continue;
            }
            this.is_waiting.set(false);
            this.place(view);
            glib::ControlFlow::Break
        });
    }

    fn place(&self, view: &gtk::TextView) {
        let emoji = self.text.custom_emoji();
        let mut shown = self.shown.borrow_mut();
        for picture in shown.iter() {
            let is_there = |tag: &gtk::TextTag| emoji.iter().any(|(_, _, other)| other == tag);
            if !picture.tag.borrow().as_ref().is_none_or(is_there) {
                picture.tag.take();
                picture.emoji.clear();
                picture.emoji.root().set_visible(false);
            }
        }

        for (start, id, tag) in emoji {
            let place = view.iter_location(&start);
            let x = place.x() + (place.width() - SIDE) / 2;
            let y = place.y() + (place.height() - SIDE) / 2;
            let own = shown
                .iter()
                .find(|picture| picture.tag.borrow().as_ref() == Some(&tag));
            if let Some(picture) = own {
                view.move_overlay(picture.emoji.root(), x, y);
                continue;
            }

            let free = shown.iter().position(|p| p.tag.borrow().is_none());
            let index = free.unwrap_or_else(|| {
                let picture = Picture::new();
                view.add_overlay(picture.emoji.root(), x, y);
                shown.push(picture);
                shown.len() - 1
            });
            let picture = &shown[index];
            picture.tag.replace(Some(tag));
            view.move_overlay(picture.emoji.root(), x, y);
            picture.emoji.root().set_visible(true);
            picture.emoji.show(id);
        }
    }
}

/// Stays in the view when its emoji is gone, for the next one: GTK can't take it out again.
struct Picture {
    emoji: CustomEmoji,
    tag: Rc<RefCell<Option<gtk::TextTag>>>,
}

impl Picture {
    fn new() -> Self {
        let emoji = CustomEmoji::new(SIDE);
        let tag: Rc<RefCell<Option<gtk::TextTag>>> = Rc::default();
        let covered = tag.clone();
        emoji.root().connect_paintable_notify(move |root| {
            if let Some(tag) = covered.borrow().as_ref()
                && has_picture(root)
            {
                tag.set_foreground_rgba(Some(&HIDDEN));
            }
        });
        Self { emoji, tag }
    }
}
