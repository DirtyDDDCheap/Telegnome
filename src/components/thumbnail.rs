//! The small square picture in a reply bar or a chat row.

use std::cell::{Cell, OnceCell};
use std::path::Path;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::{gdk, glib};
use tdlib_rs::types::File;

use crate::features::media::{self, ListPicture, Preview};
use crate::libs::textures;

const SIZE: i32 = 36;
/// In `file_id`: a file that isn't Telegram's yet.
const LOCAL: i32 = -1;

#[derive(Clone)]
pub struct Thumbnail {
    /// Always as wide as the picture's place: a picture alone asks for more when it is given
    /// more height.
    pub root: gtk::Overlay,
    picture: gtk::Picture,
    side: i32,
    /// Made for the first video.
    play_mark: Rc<OnceCell<gtk::Image>>,
    /// The file shown now; a picture that is decoded too late is dropped.
    file_id: Rc<Cell<i32>>,
}

impl Thumbnail {
    pub fn new() -> Self {
        Self::sized(SIZE)
    }

    pub fn sized(side: i32) -> Self {
        let picture = gtk::Picture::builder()
            // It is cut to fill its place already; a sticker keeps its shape.
            .content_fit(gtk::ContentFit::Contain)
            .build();
        let place = gtk::Box::builder()
            .width_request(side)
            .height_request(side)
            .build();
        let root = gtk::Overlay::builder()
            .child(&place)
            .css_classes(["reply-thumbnail"])
            .overflow(gtk::Overflow::Hidden)
            .valign(gtk::Align::Center)
            .can_target(false)
            .visible(false)
            .build();
        root.add_overlay(&picture);
        Self {
            root,
            picture,
            side,
            play_mark: Rc::default(),
            file_id: Rc::default(),
        }
    }

    pub fn show_path(&self, path: &Path) {
        self.show(None);
        self.file_id.set(LOCAL);
        let (this, path) = (self.clone(), path.to_string_lossy().into_owned());
        glib::spawn_future_local(async move {
            let ratio = textures::pixel_ratio();
            let size = (this.side, this.side);
            let texture = textures::decode_sharp(path, size, ratio).await;
            if this.file_id.get() == LOCAL {
                this.picture.set_paintable(texture.as_ref());
                this.root.set_visible(texture.is_some());
            }
        });
    }

    pub fn show_preview(&self, preview: Option<&Preview>) {
        self.set_round(preview.is_some_and(|preview| preview.is_round));
        self.show(preview.map(|preview| &preview.file));
    }

    pub fn set_round(&self, is_round: bool) {
        if is_round {
            self.root.add_css_class("round");
        } else {
            self.root.remove_css_class("round");
        }
    }

    fn mark_as_video(&self, is_video: bool) {
        if is_video {
            self.play_mark.get_or_init(|| {
                let mark = gtk::Image::builder()
                    .icon_name("ggram-play-symbolic")
                    .pixel_size(self.side / 2)
                    .halign(gtk::Align::Center)
                    .valign(gtk::Align::Center)
                    .css_classes(["play-mark"])
                    .build();
                self.root.add_overlay(&mark);
                mark
            });
        }
        if let Some(mark) = self.play_mark.get() {
            mark.set_visible(is_video);
        }
    }

    pub fn show(&self, image: Option<&File>) {
        self.root.set_visible(image.is_some());
        self.picture.set_paintable(gdk::Paintable::NONE);
        self.load(image, (self.side, self.side));
    }

    /// Shows the tiny picture that came with the message until the real one is there.
    pub fn show_list_picture(&self, picture: Option<&ListPicture>) {
        self.set_round(picture.is_some_and(|picture| picture.is_round));
        self.mark_as_video(picture.is_some_and(|picture| picture.is_video));
        self.root.set_visible(picture.is_some());
        self.picture.set_paintable(gdk::Paintable::NONE);
        let Some(shown) = picture else {
            self.file_id.set(0);
            return;
        };
        if self.load(shown.file.as_ref(), shown.size) {
            return;
        }

        let Some(mini) = shown.mini.clone() else {
            return;
        };
        let (this, size) = (self.clone(), shown.size);
        let id = self.file_id.get();
        let show = move |texture: Option<gdk::Paintable>| {
            let is_waiting = this.file_id.get() == id && this.picture.paintable().is_none();
            if is_waiting {
                this.picture.set_paintable(texture.as_ref());
            }
        };
        let (later, bytes) = (show.clone(), mini.clone());
        show(media::mini_texture(&mini, size, move || {
            later(media::mini_texture(&bytes, size, || {}));
        }));
    }

    /// Returns whether the picture shows already.
    fn load(&self, image: Option<&File>, size: (i32, i32)) -> bool {
        self.file_id.set(image.map_or(0, |file| file.id));
        let Some(image) = image else {
            return false;
        };

        let (this, file) = (self.clone(), image.clone());
        let texture = media::texture(image, size, &self.picture, move || {
            if this.file_id.get() == file.id
                && let Some(texture) = media::ready_texture(&file, size)
            {
                this.picture.set_paintable(Some(&texture));
            }
        });
        if let Some(texture) = &texture {
            self.picture.set_paintable(Some(texture));
        }
        texture.is_some()
    }
}
