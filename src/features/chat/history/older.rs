//! Shapes of messages above the first loaded one, while there are older ones: a fast scroll
//! runs into them, and not into an end that isn't one. They are the header of the list, so
//! messages that arrive come in between and the shown ones keep their places.

use std::cell::Cell;

use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::subclass::prelude::*;
use relm4::gtk::{glib, graphene};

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
/// How many times the shapes repeat: more than a fast swipe gets through before the messages
/// are there.
const REPEATS: i32 = 6;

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
                    header.set_child(Some(&Repeated::new(&shapes())));
                }
            });
            factory
        });
        view.set_header_factory(shapes.as_ref());
    }
}

mod imp {
    use std::cell::RefCell;

    use super::*;

    #[derive(Default)]
    pub struct Repeated(pub RefCell<Option<gtk::Widget>>);

    #[glib::object_subclass]
    impl ObjectSubclass for Repeated {
        const NAME: &'static str = "GgramRepeated";
        type Type = super::Repeated;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Repeated {
        fn dispose(&self) {
            if let Some(child) = self.0.take() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Repeated {
        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let child = self.0.borrow();
            let Some(child) = child.as_ref() else {
                return (0, 0, -1, -1);
            };
            if orientation == gtk::Orientation::Horizontal {
                let (min, natural, ..) = child.measure(orientation, -1);
                return (min, natural, -1, -1);
            }
            let (min, natural, ..) = child.measure(orientation, for_size);
            (min * REPEATS, natural * REPEATS, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            if let Some(child) = &*self.0.borrow() {
                child.allocate(width, height / REPEATS, -1, None);
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let child = self.0.borrow();
            let Some(child) = child.as_ref() else {
                return;
            };
            let height = self.obj().height() / REPEATS;
            for index in 0..REPEATS {
                snapshot.save();
                snapshot.translate(&graphene::Point::new(0.0, (index * height) as f32));
                self.obj().snapshot_child(child, snapshot);
                snapshot.restore();
            }
        }
    }
}

glib::wrapper! {
    /// Draws its child several times, one below the other: hundreds of shapes for the price of
    /// ten.
    pub struct Repeated(ObjectSubclass<imp::Repeated>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Repeated {
    fn new(child: &impl IsA<gtk::Widget>) -> Self {
        let this: Self = glib::Object::new();
        this.set_can_target(false);
        child.set_parent(&this);
        this.imp().0.replace(Some(child.clone().upcast()));
        this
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
