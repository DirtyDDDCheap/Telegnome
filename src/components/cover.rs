//! A song's album cover, with the icon of its button on top.

use std::cell::Cell;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::prelude::*;
use tdlib_rs::types::File;

use super::thumbnail::Thumbnail;
use crate::features::media::song_cover;

const WITH_PICTURE: &str = "with-picture";

#[derive(Clone)]
pub struct Cover {
    pub root: gtk::Overlay,
    thumbnail: Thumbnail,
    icon: gtk::Image,
    /// The file of the song: a cover that is found too late is dropped.
    song_id: Rc<Cell<i32>>,
}

impl Cover {
    pub fn new(side: i32) -> Self {
        let place = gtk::Box::builder()
            .width_request(side)
            .height_request(side)
            .build();
        let root = gtk::Overlay::builder()
            .child(&place)
            .css_classes(["cover"])
            .overflow(gtk::Overflow::Hidden)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();
        let thumbnail = Thumbnail::sized(side);
        let icon = gtk::Image::new();
        root.add_overlay(&thumbnail.root);
        root.add_overlay(&icon);
        Self {
            root,
            thumbnail,
            icon,
            song_id: Rc::default(),
        }
    }

    /// `image`, or what is inside the file of a song; `on_found` runs if that takes a while.
    /// Returns whether there is a cover yet.
    pub fn show_song(
        &self,
        image: Option<&File>,
        song: Option<&File>,
        on_found: impl FnOnce() + 'static,
    ) -> bool {
        let song_id = song.map_or(0, |song| song.id);
        self.song_id.set(song_id);
        let this = self.clone();
        let inside = song.filter(|_| image.is_none()).and_then(|song| {
            song_cover::find(song, move |cover| {
                if this.song_id.get() == song_id {
                    this.show(Some(cover));
                    on_found();
                }
            })
        });
        let image = image.or(inside.as_ref());
        self.show(image);
        image.is_some()
    }

    fn show(&self, image: Option<&File>) {
        self.thumbnail.show(image);
        if image.is_some() {
            self.root.add_css_class(WITH_PICTURE);
        } else {
            self.root.remove_css_class(WITH_PICTURE);
        }
    }

    pub fn set_icon(&self, icon: Option<&str>) {
        self.icon.set_icon_name(icon);
        self.icon.set_visible(icon.is_some());
    }
}
