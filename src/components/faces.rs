//! Small overlapping photos of the people behind something: comments, reactions, viewers.

use std::cell::Cell;
use std::rc::Rc;

use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk;
use tdlib_rs::enums::MessageSender;
use tdlib_rs::types::File;

use crate::components::avatar;
use crate::components::new_row::part;
use crate::modules::store::Store;

pub const MAX_FACES: usize = 3;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Face {
    pub name: String,
    pub photo: Option<File>,
}

impl Face {
    pub fn of(store: &Store, sender: &MessageSender) -> Self {
        Self {
            name: store.sender_name(sender),
            photo: store.sender_photo(sender).cloned(),
        }
    }
}

pub fn stack() -> gtk::Box {
    part()
        .css_classes(["faces"])
        .valign(gtk::Align::Center)
        .visible(false)
        .build()
}

pub fn fill(stack: &gtk::Box, faces: &[Face], size: i32) {
    while let Some(child) = stack.first_child() {
        stack.remove(&child);
    }
    stack.set_visible(!faces.is_empty());
    for face in faces {
        let picture = adw::Avatar::new(size, Some(&face.name), true);
        avatar::bind(&picture, &Rc::new(Cell::new(0)), face.photo.as_ref());
        stack.append(&picture);
    }
}
