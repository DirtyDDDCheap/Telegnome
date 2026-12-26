//! A count in a pill. A GtkLabel places the line, with its room for accents and descenders, so
//! digits sit off the middle by an amount that depends on the font. This centers what is seen.

use std::cell::RefCell;

use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::subclass::prelude::*;
use relm4::gtk::{glib, graphene, pango};

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Badge {
        pub text: RefCell<String>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Badge {
        const NAME: &'static str = "GgramBadge";
        type Type = super::Badge;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_accessible_role(gtk::AccessibleRole::Label);
        }
    }

    impl ObjectImpl for Badge {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().add_css_class("unread-badge");
        }
    }

    impl WidgetImpl for Badge {
        fn measure(&self, orientation: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            let ink = ink_of(&self.layout());
            let size = match orientation {
                gtk::Orientation::Horizontal => ink.width(),
                _ => ink.height(),
            };
            let size = size.ceil() as i32;
            (size, size, -1, -1)
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            let layout = self.layout();
            let ink = ink_of(&layout);
            snapshot.translate(&graphene::Point::new(
                (widget.width() as f32 - ink.width()) / 2.0 - ink.x(),
                (widget.height() as f32 - ink.height()) / 2.0 - ink.y(),
            ));
            snapshot.append_layout(&layout, &widget.color());
        }
    }

    impl Badge {
        fn layout(&self) -> pango::Layout {
            self.obj().create_pango_layout(Some(&self.text.borrow()))
        }
    }

    fn ink_of(layout: &pango::Layout) -> graphene::Rect {
        let (ink, _) = layout.extents();
        let pixels = |units: i32| units as f32 / pango::SCALE as f32;
        graphene::Rect::new(
            pixels(ink.x()),
            pixels(ink.y()),
            pixels(ink.width()),
            pixels(ink.height()),
        )
    }
}

glib::wrapper! {
    pub struct Badge(ObjectSubclass<imp::Badge>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for Badge {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl Badge {
    pub fn set_label(&self, text: &str) {
        if *self.imp().text.borrow() == text {
            return;
        }
        self.imp().text.replace(text.to_owned());
        self.update_property(&[gtk::accessible::Property::Label(text)]);
        self.queue_resize();
    }

    /// A count of zero is hidden.
    pub fn set_count(&self, count: i32) {
        self.set_label(&count.to_string());
        self.set_visible(count > 0);
    }
}
