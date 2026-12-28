//! The layout of a row while a quote in it opens or closes: its parts one below the other, less
//! what is still hidden.

use std::cell::Cell;

use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::subclass::prelude::*;
use relm4::gtk::{glib, graphene, gsk};

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct FoldingLayout {
        pub hidden: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for FoldingLayout {
        const NAME: &'static str = "GgramFoldingLayout";
        type Type = super::FoldingLayout;
        type ParentType = gtk::LayoutManager;
    }

    impl ObjectImpl for FoldingLayout {}

    impl LayoutManagerImpl for FoldingLayout {
        fn request_mode(&self, _widget: &gtk::Widget) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(
            &self,
            widget: &gtk::Widget,
            orientation: gtk::Orientation,
            for_size: i32,
        ) -> (i32, i32, i32, i32) {
            let sizes = parts(widget).map(|part| part.measure(orientation, for_size));
            if orientation == gtk::Orientation::Horizontal {
                let (min, natural) = sizes.fold((0, 0), |(min, natural), size| {
                    (min.max(size.0), natural.max(size.1))
                });
                return (min, natural, -1, -1);
            }
            let (min, natural) = sizes.fold((0, 0), |(min, natural), size| {
                (min + size.0, natural + size.1)
            });
            let hidden = self.hidden.get();
            ((min - hidden).max(0), (natural - hidden).max(0), -1, -1)
        }

        fn allocate(&self, widget: &gtk::Widget, width: i32, _height: i32, _baseline: i32) {
            let mut y = 0;
            for part in parts(widget) {
                let (_, height, _, _) = part.measure(gtk::Orientation::Vertical, width);
                let place = gsk::Transform::new().translate(&graphene::Point::new(0.0, y as f32));
                part.allocate(width, height, -1, Some(place));
                y += height;
            }
        }
    }
}

fn parts(widget: &gtk::Widget) -> impl Iterator<Item = gtk::Widget> + use<> {
    std::iter::successors(widget.first_child(), |part| part.next_sibling())
        .filter(|part| part.should_layout())
}

glib::wrapper! {
    pub struct FoldingLayout(ObjectSubclass<imp::FoldingLayout>)
        @extends gtk::LayoutManager;
}

impl Default for FoldingLayout {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl FoldingLayout {
    pub fn hidden(&self) -> i32 {
        self.imp().hidden.get()
    }

    pub fn hide(&self, hidden: i32) {
        self.imp().hidden.set(hidden);
        self.layout_changed();
    }
}
