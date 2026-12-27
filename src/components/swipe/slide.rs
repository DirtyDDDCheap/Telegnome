//! A still of a row that is moved sideways. It only redraws: the row itself, which stays where it
//! is, is hidden meanwhile and nothing is laid out again.

use std::cell::{Cell, RefCell};

use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk;
use relm4::gtk::subclass::prelude::*;
use relm4::gtk::{gdk, glib, graphene};

const SETTLE_MS: u32 = 220;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Still {
        pub picture: RefCell<Option<gdk::Paintable>>,
        pub place: Cell<Option<graphene::Rect>>,
        pub offset: Cell<f32>,
        pub ground: Cell<Option<gdk::RGBA>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Still {
        const NAME: &'static str = "GgramStill";
        type Type = super::Still;
        type Interfaces = (gdk::Paintable,);
    }

    impl ObjectImpl for Still {}

    impl PaintableImpl for Still {
        fn snapshot(&self, snapshot: &gdk::Snapshot, width: f64, height: f64) {
            let picture = self.picture.borrow();
            let (Some(picture), Some(place), Some(snapshot)) = (
                &*picture,
                self.place.get(),
                snapshot.downcast_ref::<gtk::Snapshot>(),
            ) else {
                return;
            };
            let area = graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
            snapshot.push_clip(&area);
            snapshot.translate(&graphene::Point::new(
                place.x() + self.offset.get(),
                place.y(),
            ));
            if let Some(ground) = self.ground.get() {
                let row = graphene::Rect::new(0.0, 0.0, place.width(), place.height());
                snapshot.append_color(&ground, &row);
            }
            picture.snapshot(snapshot, place.width().into(), place.height().into());
            snapshot.pop();
        }
    }
}

glib::wrapper! {
    pub struct Still(ObjectSubclass<imp::Still>) @implements gdk::Paintable;
}

/// Lies over the list whose rows it moves.
pub struct Slide {
    pub root: gtk::Picture,
    still: Still,
    row: RefCell<Option<glib::WeakRef<gtk::Widget>>>,
    settling: RefCell<Option<adw::TimedAnimation>>,
}

impl Slide {
    pub fn new(classes: &[&str]) -> Self {
        let still: Still = glib::Object::new();
        let root = gtk::Picture::builder()
            .paintable(&still)
            .content_fit(gtk::ContentFit::Fill)
            .can_target(false)
            .visible(false)
            .css_classes(classes.to_vec())
            .build();
        Self {
            root,
            still,
            row: RefCell::default(),
            settling: RefCell::default(),
        }
    }

    /// Takes the place of `row`, as seen from `stage`, which this lies over in full.
    /// With `has_ground` it covers what is behind it, in the text color of `root`.
    pub fn lift(
        &self,
        row: &gtk::Widget,
        stage: &gtk::Widget,
        has_ground: bool,
    ) -> Option<graphene::Rect> {
        self.drop_row();
        let place = row.compute_bounds(stage)?;
        let still = self.still.imp();
        still
            .picture
            .replace(Some(gtk::WidgetPaintable::new(Some(row)).current_image()));
        still.place.set(Some(place));
        still.offset.set(0.0);
        still.ground.set(has_ground.then(|| self.root.color()));
        self.still.invalidate_contents();
        self.root.set_visible(true);
        row.set_opacity(0.0);
        self.row.replace(Some(row.downgrade()));
        Some(place)
    }

    pub fn row(&self) -> Option<gtk::Widget> {
        self.row.borrow().as_ref()?.upgrade()
    }

    pub fn offset(&self) -> f64 {
        self.still.imp().offset.get().into()
    }

    pub fn move_to(&self, offset: f64) {
        self.still.imp().offset.set(offset as f32);
        self.still.invalidate_contents();
    }

    /// Glides to `offset`.
    pub fn settle(&self, offset: f64, on_end: impl Fn() + 'static) {
        self.stop();
        let still = self.still.downgrade();
        let target = adw::CallbackAnimationTarget::new(move |value| {
            if let Some(still) = still.upgrade() {
                still.imp().offset.set(value as f32);
                still.invalidate_contents();
            }
        });
        let animation = adw::TimedAnimation::builder()
            .widget(&self.root)
            .value_from(self.offset())
            .value_to(offset)
            .duration(SETTLE_MS)
            .easing(adw::Easing::EaseOutCubic)
            .target(&target)
            .build();
        animation.connect_done(move |_| on_end());
        let running = animation.clone();
        self.settling.replace(Some(animation));
        running.play();
    }

    /// Shows the row itself again.
    pub fn drop_row(&self) {
        self.stop();
        let row = self.row.take().and_then(|row| row.upgrade());
        if let Some(row) = row {
            row.set_opacity(1.0);
        }
        self.still.imp().picture.replace(None);
        self.root.set_visible(false);
    }

    /// Its end is not told then.
    fn stop(&self) {
        let running = self.settling.take();
        if let Some(running) = running {
            running.pause();
        }
    }
}
