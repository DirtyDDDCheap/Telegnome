//! The picture with the crop frame over it.

use std::cell::{Cell, RefCell};

use relm4::gtk::prelude::*;
use relm4::gtk::subclass::prelude::*;
use relm4::gtk::{self, gdk, glib, graphene, gsk};

use super::geometry::{Frame, Grip, Size};
use super::render::Crop;

/// Room for the corners outside the picture.
const MARGIN: f64 = 16.0;
/// How near the pointer has to be to an edge.
const REACH: f64 = 16.0;
/// The smallest frame on the screen.
const MIN_SIDE: f64 = 48.0;
const LINE: f32 = 1.5;
const CORNER: (f32, f32) = (20.0, 4.0);
/// Of an arrow key, in parts of the picture's shorter side.
const KEY_STEP: f64 = 0.01;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct CropView {
        pub paintable: RefCell<Option<gdk::Paintable>>,
        /// The paintable's, before turning.
        pub size: Cell<Size>,
        pub turns: Cell<u8>,
        pub is_mirrored: Cell<bool>,
        pub frame: Cell<Frame>,
        pub ratio: Cell<Option<f64>>,
        pub is_round: Cell<bool>,
        pub on_framed: RefCell<Option<Box<dyn Fn()>>>,
        /// The grip and the frame when the drag began.
        pub drag: Cell<Option<(Grip, Frame)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for CropView {
        const NAME: &'static str = "GgramCropView";
        type Type = super::CropView;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for CropView {}

    impl WidgetImpl for CropView {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            self.obj().draw(snapshot);
        }
    }
}

glib::wrapper! {
    pub struct CropView(ObjectSubclass<imp::CropView>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl CropView {
    pub fn new(is_round: bool) -> Self {
        let view: Self = glib::Object::builder()
            .property("focusable", true)
            .property("hexpand", true)
            .property("vexpand", true)
            .build();
        view.imp().is_round.set(is_round);
        view.imp().ratio.set(is_round.then_some(1.0));
        view.connect_pointer();
        view.connect_keys();
        view
    }

    /// Shows the picture as it was cropped before, or whole.
    pub fn show(&self, paintable: &impl IsA<gdk::Paintable>, size: (i32, i32), crop: Option<Crop>) {
        let imp = self.imp();
        // A video changes while it plays.
        let weak = self.downgrade();
        paintable.connect_invalidate_contents(move |_| {
            if let Some(view) = weak.upgrade() {
                view.queue_draw();
            }
        });
        imp.paintable.replace(Some(paintable.clone().upcast()));
        imp.size.set((f64::from(size.0), f64::from(size.1)));
        match crop {
            Some(crop) => {
                imp.turns.set(crop.turns);
                imp.is_mirrored.set(crop.is_mirrored);
                imp.frame.set(crop.frame.scaled(self.picture().0));
                self.queue_draw();
            }
            None => self.reset(),
        }
    }

    pub fn connect_framed(&self, on_framed: impl Fn() + 'static) {
        self.imp().on_framed.replace(Some(Box::new(on_framed)));
    }

    pub fn crop(&self) -> Crop {
        let imp = self.imp();
        Crop {
            turns: imp.turns.get(),
            is_mirrored: imp.is_mirrored.get(),
            frame: imp.frame.get().scaled(1.0 / self.picture().0),
        }
    }

    /// Whether the picture would stay as it is.
    pub fn is_untouched(&self) -> bool {
        let imp = self.imp();
        let (frame, whole) = (imp.frame.get(), Frame::whole(self.picture()));
        imp.turns.get() == 0
            && !imp.is_mirrored.get()
            && (frame.width - whole.width).abs() < 0.5
            && (frame.height - whole.height).abs() < 0.5
    }

    pub fn reset(&self) {
        self.imp().turns.set(0);
        self.imp().is_mirrored.set(false);
        self.set_ratio(self.imp().ratio.get());
    }

    /// `None` lets every edge move on its own.
    pub fn set_ratio(&self, ratio: Option<f64>) {
        let picture = self.picture();
        self.imp().ratio.set(ratio);
        self.set_frame(match ratio {
            Some(ratio) => Frame::with_ratio(picture, ratio),
            None => Frame::whole(picture),
        });
    }

    /// Keeps the frame, and lets every edge move on its own.
    pub fn free_ratio(&self) {
        self.imp().ratio.set(None);
        self.queue_draw();
    }

    pub fn turn(&self) {
        let imp = self.imp();
        let frame = imp.frame.get().turned(self.picture());
        // A turn after mirroring is a turn the other way before it.
        let by = if imp.is_mirrored.get() { 3 } else { 1 };
        imp.turns.set((imp.turns.get() + by) % 4);
        imp.ratio.set(imp.ratio.get().map(|ratio| 1.0 / ratio));
        self.set_frame(frame);
    }

    pub fn mirror(&self) {
        let imp = self.imp();
        imp.is_mirrored.set(!imp.is_mirrored.get());
        self.set_frame(imp.frame.get().mirrored(self.picture()));
    }

    /// The size of the picture as it is shown.
    pub fn picture(&self) -> Size {
        let imp = self.imp();
        let size = if imp.paintable.borrow().is_some() {
            imp.size.get()
        } else {
            (1.0, 1.0)
        };
        if imp.turns.get() % 2 == 1 {
            (size.1, size.0)
        } else {
            size
        }
    }

    fn set_frame(&self, frame: Frame) {
        if self.imp().frame.replace(frame) != frame {
            self.queue_draw();
            if let Some(on_framed) = &*self.imp().on_framed.borrow() {
                on_framed();
            }
        }
    }

    /// The scale and the top left corner of the picture in the widget.
    fn place(&self) -> (f64, Size) {
        let (width, height) = (f64::from(self.width()), f64::from(self.height()));
        let picture = self.picture();
        let scale = ((width - 2.0 * MARGIN) / picture.0)
            .min((height - 2.0 * MARGIN) / picture.1)
            .max(f64::EPSILON);
        let start = (
            (width - picture.0 * scale) / 2.0,
            (height - picture.1 * scale) / 2.0,
        );
        (scale, start)
    }

    fn min_side(&self) -> f64 {
        let picture = self.picture();
        (MIN_SIDE / self.place().0).min(picture.0.min(picture.1))
    }

    fn grip_at(&self, x: f64, y: f64) -> Option<Grip> {
        let (scale, start) = self.place();
        let frame = self.imp().frame.get().scaled(scale);
        let (x, y) = (x - start.0 - frame.x, y - start.1 - frame.y);
        let edge = |at: f64, length: f64| {
            // The nearer one, when the frame is small.
            if at.abs() <= REACH && at < length / 2.0 {
                Some(-1)
            } else if (at - length).abs() <= REACH {
                Some(1)
            } else if (0.0..=length).contains(&at) {
                Some(0)
            } else {
                None
            }
        };
        let grip = Grip {
            x: edge(x, frame.width)?,
            y: edge(y, frame.height)?,
        };
        // An edge alone can't keep the ratio.
        if self.imp().ratio.get().is_some() && !grip.is_corner() {
            return Some(Grip::default());
        }
        Some(grip)
    }

    fn connect_pointer(&self) {
        let motion = gtk::EventControllerMotion::new();
        let weak = self.downgrade();
        motion.connect_motion(move |_, x, y| {
            if let Some(view) = weak.upgrade()
                && view.imp().drag.get().is_none()
            {
                view.set_cursor_from_name(view.grip_at(x, y).map(cursor));
            }
        });
        self.add_controller(motion);

        let drag = gtk::GestureDrag::new();
        let weak = self.downgrade();
        drag.connect_drag_begin(move |gesture, x, y| {
            let Some(view) = weak.upgrade() else {
                return;
            };
            view.grab_focus();
            match view.grip_at(x, y) {
                Some(grip) => {
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                    let start = view.imp().frame.get();
                    view.imp().drag.set(Some((grip, start)));
                    view.queue_draw();
                }
                None => {
                    gesture.set_state(gtk::EventSequenceState::Denied);
                }
            }
        });
        let weak = self.downgrade();
        drag.connect_drag_update(move |_, x, y| {
            if let Some(view) = weak.upgrade()
                && let Some((grip, start)) = view.imp().drag.get()
            {
                let scale = view.place().0;
                view.change(start, grip, (x / scale, y / scale));
            }
        });
        let weak = self.downgrade();
        drag.connect_end(move |_, _| {
            if let Some(view) = weak.upgrade() {
                view.imp().drag.set(None);
                view.queue_draw();
            }
        });
        self.add_controller(drag);
    }

    /// The arrow keys move the frame, with Shift its bottom right corner.
    fn connect_keys(&self) {
        let keys = gtk::EventControllerKey::new();
        let weak = self.downgrade();
        keys.connect_key_pressed(move |_, key, _, state| {
            let Some(view) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let picture = view.picture();
            let step = picture.0.min(picture.1) * KEY_STEP;
            let by = match key {
                gdk::Key::Left => (-step, 0.0),
                gdk::Key::Right => (step, 0.0),
                gdk::Key::Up => (0.0, -step),
                gdk::Key::Down => (0.0, step),
                _ => return glib::Propagation::Proceed,
            };
            let is_resize = state.contains(gdk::ModifierType::SHIFT_MASK);
            let frame = view.imp().frame.get();
            if !is_resize {
                view.change(frame, Grip::default(), by);
            } else if view.imp().ratio.get().is_some() {
                // One key changes both sides.
                let by = by.0 + by.1;
                view.change(frame, Grip { x: 1, y: 1 }, (by, by));
            } else {
                view.change(frame, Grip { x: 1, y: 1 }, by);
            }
            glib::Propagation::Stop
        });
        self.add_controller(keys);
    }

    pub fn change(&self, start: Frame, grip: Grip, by: Size) {
        let picture = self.picture();
        self.set_frame(if grip == Grip::default() {
            start.moved(by, picture)
        } else {
            let ratio = self.imp().ratio.get();
            start.resized(grip, by, picture, ratio, self.min_side())
        });
    }

    fn draw(&self, snapshot: &gtk::Snapshot) {
        let imp = self.imp();
        if imp.paintable.borrow().is_none() {
            return;
        }
        let (scale, start) = self.place();
        snapshot.save();
        snapshot.translate(&graphene::Point::new(start.0 as f32, start.1 as f32));

        let whole = rect(Frame::whole(self.picture()).scaled(scale));
        let area = rect(imp.frame.get().scaled(scale));
        self.draw_picture(snapshot, scale);
        snapshot.append_color(&gdk::RGBA::new(0.0, 0.0, 0.0, 0.6), &whole);
        let radius = if imp.is_round.get() {
            area.width() / 2.0
        } else {
            0.0
        };
        let kept = gsk::RoundedRect::from_rect(area, radius);
        snapshot.push_rounded_clip(&kept);
        self.draw_picture(snapshot, scale);
        snapshot.pop();

        if imp.drag.get().is_some() && !imp.is_round.get() {
            draw_thirds(snapshot, &area);
        }
        let color = gdk::RGBA::WHITE;
        snapshot.append_border(&kept, &[LINE; 4], &[color; 4]);
        draw_corners(snapshot, &area);
        snapshot.restore();
    }

    fn draw_picture(&self, snapshot: &gtk::Snapshot, scale: f64) {
        let imp = self.imp();
        let Some(paintable) = imp.paintable.borrow().clone() else {
            return;
        };
        let size = imp.size.get();
        let shown = self.picture();
        let (width, height) = ((size.0 * scale) as f32, (size.1 * scale) as f32);
        snapshot.save();
        snapshot.translate(&graphene::Point::new(
            (shown.0 * scale / 2.0) as f32,
            (shown.1 * scale / 2.0) as f32,
        ));
        if imp.is_mirrored.get() {
            snapshot.scale(-1.0, 1.0);
        }
        snapshot.rotate(90.0 * f32::from(imp.turns.get()));
        snapshot.translate(&graphene::Point::new(-width / 2.0, -height / 2.0));
        match paintable.downcast_ref::<gdk::Texture>() {
            Some(texture) => snapshot.append_scaled_texture(
                texture,
                gsk::ScalingFilter::Trilinear,
                &graphene::Rect::new(0.0, 0.0, width, height),
            ),
            None => paintable.snapshot(snapshot, width.into(), height.into()),
        }
        snapshot.restore();
    }
}

fn rect(frame: Frame) -> graphene::Rect {
    graphene::Rect::new(
        frame.x as f32,
        frame.y as f32,
        frame.width as f32,
        frame.height as f32,
    )
}

fn cursor(grip: Grip) -> &'static str {
    match (grip.x, grip.y) {
        (0, 0) => "move",
        (0, _) => "ns-resize",
        (_, 0) => "ew-resize",
        (x, y) if x == y => "nwse-resize",
        _ => "nesw-resize",
    }
}

fn draw_thirds(snapshot: &gtk::Snapshot, area: &graphene::Rect) {
    let color = gdk::RGBA::new(1.0, 1.0, 1.0, 0.5);
    for part in [1.0 / 3.0, 2.0 / 3.0] {
        let (x, y) = (
            area.x() + area.width() * part,
            area.y() + area.height() * part,
        );
        snapshot.append_color(
            &color,
            &graphene::Rect::new(x, area.y(), 1.0, area.height()),
        );
        snapshot.append_color(&color, &graphene::Rect::new(area.x(), y, area.width(), 1.0));
    }
}

/// Thick corners around the frame, which say that it can be dragged.
fn draw_corners(snapshot: &gtk::Snapshot, area: &graphene::Rect) {
    let (length, thick) = CORNER;
    let (left, top) = (area.x() - thick / 2.0, area.y() - thick / 2.0);
    let (right, bottom) = (left + area.width(), top + area.height());
    for (x, is_right) in [(left, false), (right, true)] {
        for (y, is_bottom) in [(top, false), (bottom, true)] {
            let across = if is_right { x + thick - length } else { x };
            let down = if is_bottom { y + thick - length } else { y };
            let color = gdk::RGBA::WHITE;
            snapshot.append_color(&color, &graphene::Rect::new(across, y, length, thick));
            snapshot.append_color(&color, &graphene::Rect::new(x, down, thick, length));
        }
    }
}
