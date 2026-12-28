//! Places a message beside its sender's photo or its time. A `gtk::Box` would do, but it takes
//! the height that a part asks for without a width as its least one: a picture is highest then,
//! so a narrow chat would leave a gap under every picture.

use std::cell::Cell;

use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use relm4::gtk::subclass::prelude::*;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct RowLayout {
        pub spacing: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for RowLayout {
        const NAME: &'static str = "GgramRowLayout";
        type Type = super::RowLayout;
        type ParentType = gtk::LayoutManager;
    }

    impl ObjectImpl for RowLayout {}

    impl LayoutManagerImpl for RowLayout {
        fn request_mode(&self, _widget: &gtk::Widget) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(
            &self,
            widget: &gtk::Widget,
            orientation: gtk::Orientation,
            for_size: i32,
        ) -> (i32, i32, i32, i32) {
            if orientation == gtk::Orientation::Horizontal {
                let mut size = (0, 0);
                for (index, part) in parts(widget).enumerate() {
                    let spacing = if index > 0 { self.spacing.get() } else { 0 };
                    let (min, natural, ..) = part.measure(orientation, -1);
                    size = (size.0 + min + spacing, size.1 + natural + spacing);
                }
                return (size.0, size.1, -1, -1);
            }
            let sizes = self.widths(widget, for_size);
            let (min, natural) = sizes.iter().fold((0, 0), |most, (part, width)| {
                let (min, natural, ..) = part.measure(orientation, *width);
                (most.0.max(min), most.1.max(natural))
            });
            (min, natural, -1, -1)
        }

        fn allocate(&self, widget: &gtk::Widget, width: i32, height: i32, _baseline: i32) {
            let is_mirrored = widget.direction() == gtk::TextDirection::Rtl;
            let mut x = 0;
            for (part, part_width) in self.widths(widget, width) {
                let left = if is_mirrored {
                    width - x - part_width
                } else {
                    x
                };
                part.size_allocate(&gtk::Allocation::new(left, 0, part_width, height), -1);
                x += part_width + self.spacing.get();
            }
        }
    }

    impl RowLayout {
        /// The part that expands gets what the others leave. Without a width each says how wide
        /// it is.
        fn widths(&self, widget: &gtk::Widget, width: i32) -> Vec<(gtk::Widget, i32)> {
            let parts: Vec<_> = parts(widget).collect();
            if width < 0 {
                return parts.into_iter().map(|part| (part, -1)).collect();
            }
            let across = gtk::Orientation::Horizontal;
            let expands = |part: &gtk::Widget| part.compute_expand(across);
            let taken: i32 = parts
                .iter()
                .filter(|part| !expands(part))
                .map(|part| part.measure(across, -1).1)
                .sum();
            let gaps = self.spacing.get() * (parts.len() as i32 - 1).max(0);
            let rest = width - taken - gaps;
            let sized = parts.into_iter().map(|part| {
                let (min, natural, ..) = part.measure(across, -1);
                let width = if expands(&part) {
                    rest.max(min)
                } else {
                    natural
                };
                (part, width)
            });
            sized.collect()
        }
    }
}

fn parts(widget: &gtk::Widget) -> impl Iterator<Item = gtk::Widget> + use<> {
    std::iter::successors(widget.first_child(), |part| part.next_sibling())
        .filter(|part| part.should_layout())
}

glib::wrapper! {
    pub struct RowLayout(ObjectSubclass<imp::RowLayout>)
        @extends gtk::LayoutManager;
}

impl RowLayout {
    pub fn new(spacing: i32) -> Self {
        let layout: Self = glib::Object::new();
        layout.imp().spacing.set(spacing);
        layout
    }
}
