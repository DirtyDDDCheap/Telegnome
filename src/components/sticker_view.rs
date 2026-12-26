//! A small picture of a sticker or a GIF that comes alive when its file is there.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::{gdk, prelude::*};

use crate::features::media::animation::{self, Playback};
use crate::features::media::downloads::{self, Watch};
use crate::features::media::{self, Media};

type Interest = (Option<Watch>, Option<Playback>);

#[derive(Clone)]
pub struct StickerView {
    pub root: gtk::Picture,
    /// Counts what was shown; a picture that is ready too late is dropped.
    turn: Rc<Cell<u32>>,
    /// Keep the downloads and the animation going.
    interest: Rc<RefCell<Interest>>,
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

    pub fn clear(&self) {
        self.turn.set(self.turn.get().wrapping_add(1));
        self.interest.take();
        self.root.set_paintable(None::<&gdk::Paintable>);
    }

    /// Shows `media` in exactly `size`, cut to its shape.
    pub fn show(&self, media: &Media, size: (i32, i32)) {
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
            .map(|motion| animation::play(&self.root, &media.file, motion, size));
        self.interest.replace((watch, playback));

        let Some(image) = media.image.clone() else {
            return;
        };
        let (this, late) = (self.clone(), image.clone());
        let texture = media::texture(&image, size, move || {
            if this.turn.get() == turn
                && let Some(texture) = media::texture(&late, size, || {})
            {
                this.set_still(&texture);
            }
        });
        if let Some(texture) = texture {
            self.set_still(&texture);
        }
    }

    fn set_still(&self, texture: &gdk::Texture) {
        if !animation::is_playing(&self.root) {
            self.root.set_paintable(Some(texture));
        }
    }
}
