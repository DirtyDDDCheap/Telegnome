//! A piece of a chat that shows every change of the look at once.

use gettextrs::gettext;
use relm4::gtk;
use relm4::gtk::prelude::*;

use crate::components::message_bubble::sample::{Sample, Samples};
use crate::features::wallpaper::{Backdrop, default_look};
use crate::modules::store::SharedStore;

pub struct Preview {
    pub root: gtk::Overlay,
    backdrop: Backdrop,
    samples: Samples,
    store: SharedStore,
}

impl Preview {
    pub fn new(store: &SharedStore) -> Self {
        let samples = Samples::new();
        let backdrop = Backdrop::new();
        // The app's own wallpaper lies under those of Telegram, as in a chat.
        let ground = gtk::Overlay::builder()
            .css_classes(["chat-ground", "chat-wallpaper"])
            .build();
        ground.add_overlay(backdrop.widget());
        let root = gtk::Overlay::builder()
            .child(&ground)
            .overflow(gtk::Overflow::Hidden)
            .css_classes(["look-preview"])
            .build();
        root.add_overlay(&samples.root);
        root.set_measure_overlay(&samples.root, true);
        root.update_property(&[gtk::accessible::Property::Label(&gettext("Chat Preview"))]);
        Self {
            root,
            backdrop,
            samples,
            store: store.clone(),
        }
    }

    /// `name_color` is the color of the names, if not just any.
    pub fn update(&self, name_color: Option<i32>) {
        self.backdrop.show(default_look(&self.store.borrow()));
        let friend = |text: String, is_reply| Sample {
            text,
            is_own: false,
            author: gettext("Your Name"),
            accent: name_color.unwrap_or(5),
            is_reply,
        };
        self.samples.show(&[
            friend(gettext("Good morning! Can you read this well?"), false),
            Sample {
                text: gettext("Yes, this is just right"),
                is_own: true,
                author: gettext("You"),
                accent: 0,
                is_reply: true,
            },
            friend("👍".to_owned(), false),
        ]);
    }
}
