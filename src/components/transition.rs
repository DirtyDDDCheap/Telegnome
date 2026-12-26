//! Hides how a list finds its new place after a jump. The old view stays on the screen until
//! the list has settled, then the list slides or fades in.

use std::cell::{Cell, RefCell};
use std::time::Duration;

use relm4::adw::prelude::*;
use relm4::gtk::subclass::prelude::*;
use relm4::gtk::{glib, graphene, gsk};
use relm4::{adw, gtk};

const DURATION_MS: u32 = 280;
/// Loading that takes longer shows its placeholders.
const MAX_HOLD: Duration = Duration::from_millis(300);

/// How the new view takes the old one's place.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Motion {
    #[default]
    None,
    /// Both views show some of the same rows, this much further down in the new one.
    Slide(f64),
    /// Nothing in common: a fade that moves this far down.
    Fade(f64),
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Transition {
        /// The old view, while it is still seen.
        pub old: RefCell<Option<gsk::RenderNode>>,
        /// The last drawn frame. A GtkWidgetPaintable's image is empty while the widget waits for
        /// a redraw, as it does after each click.
        pub seen: RefCell<Option<gsk::RenderNode>>,
        /// `None` while the old view is held.
        pub motion: Cell<Option<Motion>>,
        pub progress: Cell<f64>,
        pub animation: RefCell<Option<adw::TimedAnimation>>,
        pub timeout: RefCell<Option<glib::SourceId>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Transition {
        const NAME: &'static str = "GgramTransition";
        type Type = super::Transition;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_layout_manager_type::<gtk::BinLayout>();
        }
    }

    impl ObjectImpl for Transition {
        fn dispose(&self) {
            self.obj().cancel();
            if let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Transition {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let drawing = gtk::Snapshot::new();
            self.draw(&drawing);
            let node = drawing.to_node();
            if let Some(node) = &node {
                snapshot.append_node(node);
            }
            self.seen.replace(node);
        }
    }

    impl Transition {
        fn draw(&self, snapshot: &gtk::Snapshot) {
            let Some(child) = self.obj().first_child() else {
                return;
            };
            let old = self.old.borrow();
            let Some(old) = old.as_ref() else {
                self.obj().snapshot_child(&child, snapshot);
                return;
            };

            let (width, height) = (f64::from(child.width()), f64::from(child.height()));
            let draw_old = |y: f64| {
                snapshot.save();
                snapshot.translate(&graphene::Point::new(0.0, y as f32));
                snapshot.append_node(old);
                snapshot.restore();
            };
            let draw_new = |y: f64| {
                snapshot.save();
                snapshot.translate(&graphene::Point::new(0.0, y as f32));
                self.obj().snapshot_child(&child, snapshot);
                snapshot.restore();
            };
            let progress = self.progress.get();
            match self.motion.get() {
                None => draw_old(0.0),
                Some(Motion::None) => draw_new(0.0),
                Some(Motion::Slide(distance)) => {
                    let moved = (distance * progress).round();
                    let new = moved - distance;
                    // The old view only where the new one isn't yet.
                    let (top, bottom) = if distance > 0.0 {
                        (height + new, height)
                    } else {
                        (0.0, new)
                    };
                    let rest = (bottom - top).max(0.0);
                    snapshot.push_clip(&graphene::Rect::new(
                        0.0,
                        top as f32,
                        width as f32,
                        rest as f32,
                    ));
                    draw_old(moved);
                    snapshot.pop();
                    draw_new(new);
                }
                Some(Motion::Fade(distance)) => {
                    snapshot.push_opacity(1.0 - progress);
                    draw_old(distance * progress);
                    snapshot.pop();
                    snapshot.push_opacity(progress);
                    draw_new(distance * (progress - 1.0));
                    snapshot.pop();
                }
            }
        }
    }
}

glib::wrapper! {
    pub struct Transition(ObjectSubclass<imp::Transition>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Transition {
    pub fn new(child: &impl IsA<gtk::Widget>) -> Self {
        let transition: Self = glib::Object::new();
        transition.set_overflow(gtk::Overflow::Hidden);
        child.set_parent(&transition);
        transition
    }

    /// Keeps what is seen now on the screen, whatever happens to the child. A view that is
    /// held already gets more time.
    pub fn hold(&self) {
        let imp = self.imp();
        if !self.is_held() {
            let seen = imp.seen.borrow().clone();
            // A list without messages draws nothing.
            let seen = seen.unwrap_or_else(|| gsk::ContainerNode::new(&[]).upcast());
            self.cancel();
            imp.old.replace(Some(seen));
            imp.motion.set(None);
        }
        stop_timeout(imp);
        let weak = self.downgrade();
        let timeout = glib::timeout_add_local_once(MAX_HOLD, move || {
            if let Some(transition) = weak.upgrade() {
                transition.imp().timeout.take();
                transition.release(Motion::Fade(0.0));
            }
        });
        imp.timeout.replace(Some(timeout));
        self.queue_draw();
    }

    pub fn is_held(&self) -> bool {
        self.imp().old.borrow().is_some() && self.imp().motion.get().is_none()
    }

    /// Shows the child again; nothing without a [`Self::hold`].
    pub fn release(&self, motion: Motion) {
        if !self.is_held() {
            return;
        }
        if motion == Motion::None {
            self.cancel();
            return;
        }

        let imp = self.imp();
        stop_timeout(imp);
        imp.motion.set(Some(motion));
        imp.progress.set(0.0);
        let weak = self.downgrade();
        let target = adw::CallbackAnimationTarget::new(move |progress| {
            if let Some(transition) = weak.upgrade() {
                transition.imp().progress.set(progress);
                transition.queue_draw();
            }
        });
        let animation = adw::TimedAnimation::builder()
            .widget(self)
            .value_from(0.0)
            .value_to(1.0)
            .duration(DURATION_MS)
            .easing(adw::Easing::EaseOutCubic)
            .target(&target)
            .build();
        let weak = self.downgrade();
        animation.connect_done(move |_| {
            if let Some(transition) = weak.upgrade() {
                transition.imp().old.take();
                transition.queue_draw();
            }
        });
        imp.animation.replace(Some(animation.clone()));
        animation.play();
    }

    /// Shows the child at once.
    pub fn cancel(&self) {
        let imp = self.imp();
        stop_timeout(imp);
        if let Some(animation) = imp.animation.take() {
            animation.pause();
        }
        imp.old.take();
        self.queue_draw();
    }
}

fn stop_timeout(imp: &imp::Transition) {
    if let Some(timeout) = imp.timeout.take() {
        timeout.remove();
    }
}
