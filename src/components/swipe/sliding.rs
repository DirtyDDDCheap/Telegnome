//! A row whose last part a swipe moves sideways. It moves as it is, so what plays in it goes
//! on, and only redraws: nothing is laid out again.

use std::cell::{Cell, RefCell};

use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk;
use relm4::gtk::subclass::prelude::*;
use relm4::gtk::{glib, graphene};

use crate::components::new_row;

const SETTLE_MS: u32 = 220;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Sliding {
        pub offset: Cell<f64>,
        pub settling: RefCell<Option<adw::TimedAnimation>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Sliding {
        const NAME: &'static str = "GgramSliding";
        type Type = super::Sliding;
        type ParentType = gtk::Box;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name(new_row::PART);
        }
    }

    impl ObjectImpl for Sliding {}

    impl WidgetImpl for Sliding {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let offset = self.offset.get();
            if offset == 0.0 {
                self.parent_snapshot(snapshot);
                return;
            }
            let row = self.obj();
            let moving = row.last_child();
            let parts = std::iter::successors(row.first_child(), |part| part.next_sibling());
            for part in parts.filter(|part| Some(part) != moving.as_ref()) {
                row.snapshot_child(&part, snapshot);
            }
            if let Some(moving) = moving {
                snapshot.save();
                snapshot.translate(&graphene::Point::new(offset as f32, 0.0));
                row.snapshot_child(&moving, snapshot);
                snapshot.restore();
            }
        }
    }

    impl BoxImpl for Sliding {}
}

glib::wrapper! {
    pub struct Sliding(ObjectSubclass<imp::Sliding>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl Sliding {
    /// To be filled like any other box, one part below the other.
    pub fn row() -> gtk::Box {
        glib::Object::new::<Self>().upcast()
    }

    pub fn offset(&self) -> f64 {
        self.imp().offset.get()
    }

    pub fn move_to(&self, offset: f64) {
        self.stop();
        self.place(offset);
    }

    fn place(&self, offset: f64) {
        self.imp().offset.set(offset);
        self.queue_draw();
    }

    /// Glides back to where it belongs. `on_move` gets each offset on the way, 0 at the end.
    pub fn settle(&self, on_move: impl Fn(f64) + 'static) {
        self.stop();
        let weak = self.downgrade();
        let target = adw::CallbackAnimationTarget::new(move |offset| {
            if let Some(sliding) = weak.upgrade() {
                sliding.place(offset);
            }
            on_move(offset);
        });
        let animation = adw::TimedAnimation::builder()
            .widget(self)
            .value_from(self.offset())
            .value_to(0.0)
            .duration(SETTLE_MS)
            .easing(adw::Easing::EaseOutCubic)
            .target(&target)
            .build();
        self.imp().settling.replace(Some(animation.clone()));
        animation.play();
    }

    fn stop(&self) {
        let running = self.imp().settling.take();
        if let Some(running) = running {
            running.pause();
        }
    }
}
