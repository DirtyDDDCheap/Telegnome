//! The small square picture in a reply bar.

use std::cell::Cell;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::prelude::*;
use tdlib_rs::types::File;

use crate::features::media;

const SIZE: i32 = 36;

#[derive(Clone)]
pub struct Thumbnail {
    pub root: gtk::Picture,
    /// The file shown now; a picture that is decoded too late is dropped.
    file_id: Rc<Cell<i32>>,
}

impl Thumbnail {
    pub fn new() -> Self {
        let root = gtk::Picture::builder()
            .css_classes(["reply-thumbnail"])
            .overflow(gtk::Overflow::Hidden)
            .content_fit(gtk::ContentFit::Cover)
            .width_request(SIZE)
            .height_request(SIZE)
            .valign(gtk::Align::Center)
            .can_target(false)
            .visible(false)
            .build();
        Self {
            root,
            file_id: Rc::default(),
        }
    }

    pub fn show(&self, image: Option<&File>) {
        self.root.set_visible(image.is_some());
        self.file_id.set(image.map_or(0, |file| file.id));
        let Some(image) = image else {
            self.root.set_paintable(None::<&gtk::gdk::Paintable>);
            return;
        };

        let (this, file) = (self.clone(), image.clone());
        let texture = media::texture(image, (SIZE, SIZE), move || {
            if this.file_id.get() == file.id {
                let texture = media::texture(&file, (SIZE, SIZE), || {});
                this.root.set_paintable(texture.as_ref());
            }
        });
        self.root.set_paintable(texture.as_ref());
    }
}
