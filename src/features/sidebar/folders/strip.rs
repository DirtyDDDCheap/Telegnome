//! The folder tabs with the raised segment behind the selected one, which slides from tab to tab.

use std::cell::{Cell, OnceCell, RefCell};

use relm4::adw::prelude::*;
use relm4::gtk;
use relm4::gtk::subclass::prelude::*;
use relm4::gtk::{glib, graphene, gsk};

use crate::components::widgets::animations_enabled;
use crate::features::sidebar::SWITCH_MS;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct TabStrip {
        pub thumb: OnceCell<gtk::Box>,
        pub tabs: OnceCell<gtk::Box>,
        pub selected: glib::WeakRef<gtk::Widget>,
        /// Start and width of the segment: where it left from, and where it was last drawn.
        pub from: Cell<Option<(f32, f32)>>,
        pub shown: Cell<Option<(f32, f32)>>,
        pub progress: Cell<f64>,
        pub tick: RefCell<Option<gtk::TickCallbackId>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TabStrip {
        const NAME: &'static str = "GgramTabStrip";
        type Type = super::TabStrip;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for TabStrip {
        fn constructed(&self) {
            self.parent_constructed();
            // The segment is the first child, so the tabs are drawn over it.
            let thumb = gtk::Box::builder()
                .css_classes(["folder-thumb"])
                .can_target(false)
                .build();
            let tabs = gtk::Box::builder()
                .css_classes(["folder-tabs"])
                .spacing(3)
                .build();
            thumb.set_parent(&*self.obj());
            tabs.set_parent(&*self.obj());
            let _ = self.thumb.set(thumb);
            let _ = self.tabs.set(tabs);
        }

        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for TabStrip {
        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            self.tabs().measure(orientation, for_size)
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.tabs().allocate(width, height, baseline, None);

            let thumb = self.thumb.get().expect("built with the widget");
            let bounds = self
                .selected
                .upgrade()
                .and_then(|tab| tab.compute_bounds(&*self.obj()));
            thumb.set_child_visible(bounds.is_some());
            let Some(bounds) = bounds else { return };

            // The tabs' widths can change on the way, so the goal is read each time.
            let progress = self.progress.get() as f32;
            let (x, tab_width) = match self.from.get() {
                Some((x, from_width)) => (
                    x + (bounds.x() - x) * progress,
                    from_width + (bounds.width() - from_width) * progress,
                ),
                None => (bounds.x(), bounds.width()),
            };
            self.shown.set(Some((x, tab_width)));
            // GTK wants a widget measured before it is allocated.
            thumb.measure(gtk::Orientation::Horizontal, -1);
            let place = graphene::Point::new(x, bounds.y());
            thumb.allocate(
                tab_width.round() as i32,
                bounds.height() as i32,
                -1,
                Some(gsk::Transform::new().translate(&place)),
            );
        }
    }

    impl TabStrip {
        pub fn tabs(&self) -> &gtk::Box {
            self.tabs.get().expect("built with the widget")
        }
    }
}

glib::wrapper! {
    pub struct TabStrip(ObjectSubclass<imp::TabStrip>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl TabStrip {
    pub fn new() -> Self {
        glib::Object::new()
    }

    pub fn append(&self, tab: &impl IsA<gtk::Widget>) {
        self.imp().tabs().append(tab);
    }

    pub fn clear(&self) {
        let imp = self.imp();
        while let Some(child) = imp.tabs().first_child() {
            imp.tabs().remove(&child);
        }
        imp.selected.set(None);
        imp.from.set(None);
        imp.shown.set(None);
    }

    /// The segment stays where it is until [`Self::slide`]. The first tab gets it at once.
    pub fn select(&self, tab: &impl IsA<gtk::Widget>) {
        let imp = self.imp();
        self.stop();
        imp.selected.set(Some(tab.upcast_ref()));
        imp.from.set(imp.shown.get().filter(|_| self.is_mapped()));
        imp.progress.set(0.0);
        self.queue_allocate();
        if imp.from.get().is_none() {
            let weak = self.downgrade();
            // The tabs are allocated after this.
            glib::idle_add_local_once(move || {
                if let Some(strip) = weak.upgrade() {
                    strip.scroll_from(0.0, 1.0);
                }
            });
        }
    }

    /// Slides the segment to the selected tab and scrolls it into view. In step with a GtkStack
    /// that changes its child at the same time: that one too skips a frame, which laying out the
    /// new child makes slow, counts from the one after it, and eases the same.
    pub fn slide(&self) {
        let imp = self.imp();
        self.stop();
        let scrolled = self.adjustment().map_or(0.0, |it| it.value());
        if !self.is_mapped() || !animations_enabled() {
            imp.progress.set(1.0);
            self.queue_allocate();
            self.scroll_from(scrolled, 1.0);
            return;
        }

        let is_first = Cell::new(true);
        let started = Cell::new(None);
        let duration = f64::from(SWITCH_MS) * 1000.0;
        let tick = self.add_tick_callback(move |strip, clock| {
            if is_first.replace(false) {
                return glib::ControlFlow::Continue;
            }
            let now = clock.frame_time();
            let start = started.get().unwrap_or(now);
            started.set(Some(start));
            let time = ((now - start) as f64 / duration).min(1.0);
            let progress = 1.0 - (1.0 - time).powi(3);
            strip.imp().progress.set(progress);
            strip.queue_allocate();
            strip.scroll_from(scrolled, progress);
            if time < 1.0 {
                return glib::ControlFlow::Continue;
            }
            strip.imp().tick.take();
            glib::ControlFlow::Break
        });
        imp.tick.replace(Some(tick));
    }

    fn stop(&self) {
        if let Some(tick) = self.imp().tick.take() {
            tick.remove();
        }
    }

    fn adjustment(&self) -> Option<gtk::Adjustment> {
        let scroller = self.ancestor(gtk::ScrolledWindow::static_type())?;
        let scroller = scroller.downcast::<gtk::ScrolledWindow>().ok()?;
        Some(scroller.hadjustment())
    }

    /// Goes from the old place as far to the selected tab as the progress says.
    fn scroll_from(&self, value: f64, progress: f64) {
        let selected = self.imp().selected.upgrade();
        let (Some(adjustment), Some(bounds)) = (
            self.adjustment(),
            selected.and_then(|tab| tab.compute_bounds(self)),
        ) else {
            return;
        };
        let start = f64::from(bounds.x());
        let end = start + f64::from(bounds.width());
        let goal = value.max(end - adjustment.page_size()).min(start);
        adjustment.set_value(value + (goal - value) * progress);
    }
}
