//! Shapes of messages above the first loaded one, while there are older ones: a fast scroll
//! runs into them, and not into an end that isn't one. They are the header of the list, so
//! messages that arrive come in between and the shown ones keep their places.

use std::cell::Cell;

use relm4::gtk;
use relm4::gtk::prelude::*;

use crate::components::message_bubble;
use crate::components::new_row::part;

/// Widths of the lines of text, and whether the message is an own one. The narrowest chat pane
/// has room for them beside a photo.
const SHAPES: [(&[i32], bool); 10] = [
    (&[220, 160], false),
    (&[130], false),
    (&[190], true),
    (&[220, 210, 90], false),
    (&[110], true),
    (&[180, 220], false),
    (&[170], false),
    (&[220, 120], true),
    (&[200], false),
    (&[220, 150], false),
];
const LINE: i32 = 12;
const PHOTO: i32 = 36;

#[derive(Default)]
pub(super) struct Older(Cell<bool>);

impl Older {
    pub(super) fn show(&self, view: &gtk::ListView, is_shown: bool) {
        if self.0.replace(is_shown) == is_shown {
            return;
        }
        let shapes = is_shown.then(|| {
            let factory = gtk::SignalListItemFactory::new();
            factory.connect_setup(|_, header| {
                if let Some(header) = header.downcast_ref::<gtk::ListHeader>() {
                    header.set_child(Some(&shapes()));
                }
            });
            factory
        });
        view.set_header_factory(shapes.as_ref());
    }
}

/// How much of the list the shapes take up.
pub(super) fn height(view: &gtk::ListView) -> f64 {
    view.first_child()
        .filter(|child| child.css_name() == "header")
        .map_or(0.0, |header| f64::from(header.height()))
}

fn shapes() -> gtk::Box {
    let is_list = message_bubble::is_list_mode();
    let column = part()
        .orientation(gtk::Orientation::Vertical)
        .can_target(false)
        .css_classes(["older"])
        .build();
    for (lines, is_own) in SHAPES {
        column.append(&if is_list {
            line_shape(lines)
        } else {
            bubble_shape(lines, is_own)
        });
    }
    column
}

fn line_shape(widths: &[i32]) -> gtk::Box {
    let row = part().css_classes(["older-row"]).spacing(14).build();
    let photo = part()
        .css_classes(["skeleton-circle"])
        .valign(gtk::Align::Start)
        .build();
    photo.set_size_request(PHOTO, PHOTO);
    row.append(&photo);
    row.append(&text_shape(&[&[110], widths].concat()));
    row
}

fn text_shape(widths: &[i32]) -> gtk::Box {
    let text = part()
        .orientation(gtk::Orientation::Vertical)
        .spacing(10)
        .build();
    for &width in widths {
        let bar = part()
            .css_classes(["skeleton-bar"])
            .halign(gtk::Align::Start)
            .build();
        bar.set_size_request(width, LINE);
        text.append(&bar);
    }
    text
}

fn bubble_shape(widths: &[i32], is_own: bool) -> gtk::Box {
    let (class, side) = if is_own {
        ("outgoing", gtk::Align::End)
    } else {
        ("incoming", gtk::Align::Start)
    };
    let bubble = part()
        .css_classes(["skeleton-bubble", "older-bubble", class])
        .halign(side)
        .build();
    let width = widths.iter().copied().max().unwrap_or_default();
    let height = 16 + 21 * i32::try_from(widths.len()).unwrap_or_default();
    bubble.set_size_request(width, height);
    bubble
}
