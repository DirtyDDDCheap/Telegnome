//! Keeps a picture's shape at any width. In a list its height has to be the smallest it asks for:
//! rows get no more than that.

use std::cell::Cell;

use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use relm4::gtk::subclass::prelude::*;

const MIN_WIDTH: i32 = 48;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Frame {
        /// The largest size.
        pub size: Cell<(i32, i32)>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Frame {
        const NAME: &'static str = "GgramPictureFrame";
        type Type = super::Frame;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Frame {
        fn dispose(&self) {
            if let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Frame {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let (width, height) = self.size.get();
            if orientation == gtk::Orientation::Horizontal {
                return (MIN_WIDTH.min(width), width, -1, -1);
            }
            let ratio = f64::from(height) / f64::from(width);
            let height_at = |shown: i32| (f64::from(shown.min(width)) * ratio).round() as i32;
            if for_size < 0 {
                return (height_at(MIN_WIDTH), height, -1, -1);
            }
            (height_at(for_size), height_at(for_size), -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            let Some(child) = self.obj().first_child() else {
                return;
            };
            // Centers a small picture instead of stretching it.
            let (min, ..) = child.measure(gtk::Orientation::Horizontal, -1);
            let shown = width.min(self.size.get().0).max(min);
            let (min, ..) = child.measure(gtk::Orientation::Vertical, shown);
            let place = gtk::Allocation::new((width - shown) / 2, 0, shown, height.max(min));
            child.size_allocate(&place, -1);
        }
    }
}

glib::wrapper! {
    pub struct Frame(ObjectSubclass<imp::Frame>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Frame {
    pub fn new(child: &impl IsA<gtk::Widget>, (width, height): (i32, i32)) -> Self {
        let frame: Self = glib::Object::new();
        frame.imp().size.set((width.max(1), height.max(1)));
        frame.set_overflow(gtk::Overflow::Hidden);
        child.set_parent(&frame);
        frame
    }

    pub fn set_size(&self, (width, height): (i32, i32)) {
        let size = (width.max(1), height.max(1));
        if self.imp().size.replace(size) != size {
            self.queue_resize();
        }
    }
}
