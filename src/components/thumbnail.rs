//! The small square picture in a reply bar.

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use tdlib_rs::types::File;

use crate::features::media;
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
    /// Of the decoded picture: sharp on screens with twice the pixels too.
    size: (i32, i32),
    /// The file shown now; a picture that is decoded too late is dropped.
    file_id: Rc<Cell<i32>>,
}

impl Thumbnail {
    pub fn new() -> Self {
        Self::sized(SIZE)
    }

    pub fn sized(side: i32) -> Self {
        let picture = gtk::Picture::builder()
            .content_fit(gtk::ContentFit::Cover)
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
            size: (2 * side, 2 * side),
            file_id: Rc::default(),
        }
    }

    pub fn show_path(&self, path: &Path) {
        self.show(None);
        self.file_id.set(LOCAL);
        let (this, path) = (self.clone(), path.to_string_lossy().into_owned());
        glib::spawn_future_local(async move {
            let texture = textures::decode_file(path, this.size).await;
            if this.file_id.get() == LOCAL {
                this.picture.set_paintable(texture.as_ref());
                this.root.set_visible(texture.is_some());
            }
        });
    }

    pub fn show(&self, image: Option<&File>) {
        self.root.set_visible(image.is_some());
        self.file_id.set(image.map_or(0, |file| file.id));
        let Some(image) = image else {
            self.picture.set_paintable(None::<&gtk::gdk::Paintable>);
            return;
        };

        let (this, file) = (self.clone(), image.clone());
        let texture = media::texture(image, self.size, move || {
            if this.file_id.get() == file.id {
                let texture = media::texture(&file, this.size, || {});
                this.picture.set_paintable(texture.as_ref());
            }
        });
        self.picture.set_paintable(texture.as_ref());
    }
}
