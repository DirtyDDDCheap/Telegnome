//! A small picture of a sticker or a GIF that comes alive when its file is there.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use relm4::gtk;
use relm4::gtk::{gdk, glib, prelude::*};
use tdlib_rs::types::Sticker;

use crate::components::custom_emoji;
use crate::features::media::animation::{self, Playback};
use crate::features::media::downloads::{self, Watch};
use crate::features::media::{self, Media, MediaKind};
use crate::modules::power::Motion;

type Interest = (Option<Watch>, Option<Playback>);

#[derive(Clone)]
pub struct StickerView {
    pub root: gtk::Picture,
    /// Counts what was shown; a picture that is ready too late is dropped.
    turn: Rc<Cell<u32>>,
    /// Keep the downloads and the animation going.
    interest: Rc<RefCell<Interest>>,
}

/// Lets a handler of the picture reach the view without keeping it.
pub struct WeakStickerView(
    glib::WeakRef<gtk::Picture>,
    Weak<Cell<u32>>,
    Weak<RefCell<Interest>>,
);

impl WeakStickerView {
    pub fn upgrade(&self) -> Option<StickerView> {
        Some(StickerView {
            root: self.0.upgrade()?,
            turn: self.1.upgrade()?,
            interest: self.2.upgrade()?,
        })
    }
}

impl StickerView {
    pub fn new() -> Self {
        let root = gtk::Picture::builder()
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .can_target(false)
            .build();
        Self {
            root,
            turn: Rc::default(),
            interest: Rc::default(),
        }
    }

    pub fn downgrade(&self) -> WeakStickerView {
        let (turn, interest) = (Rc::downgrade(&self.turn), Rc::downgrade(&self.interest));
        WeakStickerView(self.root.downgrade(), turn, interest)
    }

    pub fn clear(&self) {
        self.turn.set(self.turn.get().wrapping_add(1));
        self.interest.take();
        self.root.set_paintable(None::<&gdk::Paintable>);
    }

    /// `size` is the place it takes, or else its own size within `side`.
    pub fn show_sticker(&self, sticker: &Sticker, side: i32, size: impl Into<Option<(i32, i32)>>) {
        let media = media::sticker_media(sticker, side);
        let class = "text-colored";
        if custom_emoji::takes_text_color(sticker) {
            self.root.add_css_class(class);
        } else {
            self.root.remove_css_class(class);
        }
        let motion = if custom_emoji::id_of(sticker).is_some() {
            Motion::Emoji
        } else {
            Motion::Stickers
        };
        self.show_moving(&media, size.into().unwrap_or(media.size), motion);
    }

    /// Shows `media` in exactly `size`, cut to its shape.
    pub fn show(&self, media: &Media, size: (i32, i32)) {
        let motion = match media.kind {
            MediaKind::Animation => Motion::Gifs,
            _ => Motion::Stickers,
        };
        self.show_moving(media, size, motion);
    }

    fn show_moving(&self, media: &Media, size: (i32, i32), motion: Motion) {
        self.clear();
        let turn = self.turn.get();
        self.root.set_size_request(size.0, size.1);
        self.root.set_paintable(Some(&media::placeholder(size)));

        let watch = media
            .image
            .as_ref()
            .map(|image| downloads::watch(image, |_| {}));
        let playback = media
            .motion
            .map(|format| animation::play(&self.root, &media.file, format, size, motion));
        self.interest.replace((watch, playback));

        let Some(image) = media.image.clone() else {
            return;
        };
        let (this, late) = (self.clone(), image.clone());
        let texture = media::texture(&image, size, &self.root, move || {
            if this.turn.get() == turn
                && let Some(texture) = media::ready_texture(&late, size)
            {
                this.set_still(&texture);
            }
        });
        if let Some(texture) = texture {
            self.set_still(&texture);
        }
    }

    fn set_still(&self, texture: &gdk::Paintable) {
        if !animation::is_playing(&self.root) {
            self.root.set_paintable(Some(texture));
        }
    }
}

/// Whether there is something to see, not just its place.
pub fn has_picture(root: &gtk::Picture) -> bool {
    let empty = gdk::Paintable::new_empty(0, 0).type_();
    let shown = root.paintable();
    shown.is_some_and(|shown| shown.type_() != empty) || animation::is_playing(root)
}
