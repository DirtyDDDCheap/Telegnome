//! A song's album cover, with the icon of its button on top.

use relm4::gtk;
use relm4::gtk::prelude::*;
use tdlib_rs::types::File;

use super::thumbnail::Thumbnail;

const WITH_PICTURE: &str = "with-picture";

#[derive(Clone)]
pub struct Cover {
    pub root: gtk::Overlay,
    thumbnail: Thumbnail,
    icon: gtk::Image,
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
        }
    }

    pub fn show(&self, image: Option<&File>) {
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
