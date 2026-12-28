//! A row whose last part a swipe moves sideways. It moves as it is, so what plays in it goes
//! on, and only redraws: nothing is laid out again.

use std::cell::{Cell, RefCell};

use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk;
use relm4::gtk::subclass::prelude::*;
use relm4::gtk::{glib, graphene};

use super::folding::FoldingLayout;
use crate::components::new_row;

const SETTLE_MS: u32 = 220;
const FOLD_MS: u32 = 220;

/// Where the part ends that a quote opens to, or closes from.
type End = Box<dyn Fn(&gtk::Widget) -> Option<f32>>;

/// A quote that opens or closes in the row.
pub struct Fold {
    layout: FoldingLayout,
    end: End,
    animation: adw::TimedAnimation,
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Sliding {
        pub offset: Cell<f64>,
        pub settling: RefCell<Option<adw::TimedAnimation>>,
        pub fold: RefCell<Option<Fold>>,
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
            let row = self.obj();
            let fold = self.fold.borrow();
            let cut = fold.as_ref().and_then(|fold| {
                Some(((fold.end)(row.upcast_ref())?, fold.layout.hidden() as f32))
            });
            let Some((end, hidden)) = cut else {
                return self.snapshot_parts(snapshot);
            };
            // What is above the hidden part, and what is below it, moved up to it.
            let (width, height) = (row.width() as f32, row.height() as f32 + hidden);
            let above = graphene::Rect::new(-width, -height, 3.0 * width, height + end - hidden);
            snapshot.push_clip(&above);
            self.snapshot_parts(snapshot);
            snapshot.pop();
            snapshot.save();
            snapshot.translate(&graphene::Point::new(0.0, -hidden));
            snapshot.push_clip(&graphene::Rect::new(-width, end, 3.0 * width, height));
            self.snapshot_parts(snapshot);
            snapshot.pop();
            snapshot.restore();
        }
    }

    impl BoxImpl for Sliding {}

    impl Sliding {
        fn snapshot_parts(&self, snapshot: &gtk::Snapshot) {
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

    /// Hides `hidden.0` pixels above `end`, in the end `hidden.1`. The row has the text of the
    /// open quote meanwhile.
    pub fn fold(&self, hidden: (i32, i32), end: End, on_done: impl Fn() + 'static) {
        self.finish_fold();
        let layout = FoldingLayout::default();
        layout.hide(hidden.0);
        self.set_layout_manager(Some(layout.clone()));
        let (weak, moved) = (self.downgrade(), layout.clone());
        let target = adw::CallbackAnimationTarget::new(move |hidden| {
            moved.hide(hidden.round() as i32);
            if let Some(row) = weak.upgrade() {
                row.queue_draw();
            }
        });
        let animation = adw::TimedAnimation::builder()
            .widget(self)
            .value_from(f64::from(hidden.0))
            .value_to(f64::from(hidden.1))
            .duration(FOLD_MS)
            .easing(adw::Easing::EaseOutCubic)
            .target(&target)
            .build();
        let weak = self.downgrade();
        animation.connect_done(move |_| {
            if let Some(row) = weak.upgrade() {
                row.finish_fold();
            }
            on_done();
        });
        let fold = Fold {
            layout,
            end,
            animation: animation.clone(),
        };
        self.imp().fold.replace(Some(fold));
        animation.play();
    }

    /// The row is laid out like any box again.
    pub fn finish_fold(&self) {
        let fold = self.imp().fold.take();
        if let Some(fold) = fold {
            fold.animation.pause();
            let layout = gtk::BoxLayout::new(gtk::Orientation::Vertical);
            self.set_layout_manager(Some(layout));
        }
    }

    fn stop(&self) {
        let running = self.imp().settling.take();
        if let Some(running) = running {
            running.pause();
        }
    }
}
