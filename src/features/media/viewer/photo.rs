//! A photo that zooms: with a pinch, Ctrl and the wheel, a double click or the buttons.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::adw::prelude::*;
use relm4::gtk::{gdk, gio, glib, graphene, gsk};
use relm4::{adw, gtk};

use super::flight::Place;
use crate::features::media;
use crate::libs::textures;

const MAX_ZOOM: f64 = 8.0;
const DOUBLE_CLICK_ZOOM: f64 = 2.5;
const STEP: f64 = 1.5;
const WHEEL_STEP: f64 = 1.15;
const ZOOM_MS: u32 = 200;
/// Two alike, so that each turn starts the animation of `viewer.css` again.
const TURN_CLASSES: [&str; 2] = ["turned", "turned-again"];

/// What the bars and buttons take of the window, on the left and right and above and below.
#[derive(Clone, Copy, Debug)]
pub struct Room {
    pub sides: i32,
    pub ends: i32,
}

impl Room {
    /// The rest of the window: x, y, width and height.
    pub fn area(self, window: (i32, i32)) -> (f32, f32, f32, f32) {
        let (width, height) = (window.0 - 2 * self.sides, window.1 - 2 * self.ends);
        (
            self.sides as f32,
            self.ends as f32,
            width.max(1) as f32,
            height.max(1) as f32,
        )
    }
}

#[derive(Clone)]
pub struct Photo(Rc<Parts>);

struct Parts {
    scrolled: gtk::ScrolledWindow,
    /// As big as the photo is shown. A picture alone would grow to the size of its texture,
    /// which has more pixels than that on a scaled screen.
    place: gtk::Box,
    picture: gtk::Picture,
    path: Option<String>,
    size: Cell<(i32, i32)>,
    /// Quarters to the left.
    turns: Cell<u8>,
    /// Not turned.
    texture: RefCell<Option<gdk::Paintable>>,
    room: Room,
    zoom: Cell<f64>,
    has_full: Cell<bool>,
    animation: RefCell<Option<adw::TimedAnimation>>,
}

impl Photo {
    /// Shows `first` until the photo at `path` is decoded for a window of the size `window`;
    /// without a path nothing else comes.
    pub fn new(
        path: Option<String>,
        size: (i32, i32),
        room: Room,
        window: (i32, i32),
        first: Option<&gdk::Paintable>,
    ) -> Self {
        let picture = gtk::Picture::builder()
            .content_fit(gtk::ContentFit::Cover)
            .can_shrink(true)
            .build();
        picture.set_paintable(first);
        let place = gtk::Box::default();
        let frame = gtk::Overlay::builder()
            .child(&place)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();
        frame.add_overlay(&picture);
        let scrolled = gtk::ScrolledWindow::builder()
            .child(&frame)
            .hscrollbar_policy(gtk::PolicyType::External)
            .vscrollbar_policy(gtk::PolicyType::External)
            .build();
        let photo = Self(Rc::new(Parts {
            scrolled,
            place,
            picture,
            path,
            size: Cell::new(size),
            turns: Cell::default(),
            texture: RefCell::new(first.cloned()),
            room,
            zoom: Cell::new(1.0),
            has_full: Cell::default(),
            animation: RefCell::default(),
        }));
        photo.resize(window);
        let pixels = |length: i32| (f64::from(length) * textures::pixel_ratio()).ceil() as i32;
        photo.decode(Some((pixels(window.0), pixels(window.1))));
        photo.follow_window();
        photo.add_controllers();
        photo
    }

    pub fn widget(&self) -> &gtk::ScrolledWindow {
        &self.0.scrolled
    }

    pub fn paintable(&self) -> Option<gdk::Paintable> {
        self.0.picture.paintable()
    }

    /// As it is shown, turned or not.
    pub fn size(&self) -> (i32, i32) {
        self.0.size.get()
    }

    pub fn turn_left(&self) {
        let parts = &self.0;
        let turns = (parts.turns.get() + 1) % 4;
        parts.turns.set(turns);
        let (width, height) = parts.size.get();
        parts.size.set((height, width));
        parts.zoom.set(1.0);
        self.draw();
        self.resize((parts.scrolled.width(), parts.scrolled.height()));
        let index = usize::from(turns % 2);
        parts.picture.remove_css_class(TURN_CLASSES[1 - index]);
        parts.picture.add_css_class(TURN_CLASSES[index]);
    }

    fn draw(&self) {
        let texture = self.0.texture.borrow();
        let shown = texture
            .as_ref()
            .and_then(|texture| turned(texture, self.0.turns.get()));
        self.0.picture.set_paintable(shown.as_ref());
    }

    pub fn is_zoomed(&self) -> bool {
        self.0.zoom.get() > 1.001
    }

    pub fn step(&self, is_in: bool) {
        let factor = if is_in { STEP } else { 1.0 / STEP };
        let running = self.0.animation.borrow().clone();
        let zoom = running
            .filter(|glide| glide.state() == adw::AnimationState::Playing)
            .map_or(self.0.zoom.get(), |glide| glide.value_to());
        self.glide_to(zoom * factor, self.middle());
    }

    fn fitted(&self, window: (i32, i32)) -> (f64, f64) {
        let place = Place::fitted(self.0.size.get(), self.0.room.area(window));
        (f64::from(place.width), f64::from(place.height))
    }

    fn resize(&self, window: (i32, i32)) {
        let ((width, height), zoom) = (self.fitted(window), self.0.zoom.get());
        self.0.place.set_size_request(
            (width * zoom).round() as i32,
            (height * zoom).round() as i32,
        );
    }

    fn follow_window(&self) {
        let shown = &self.0.scrolled;
        for adjustment in [shown.hadjustment(), shown.vadjustment()] {
            let photo = Rc::downgrade(&self.0);
            adjustment.connect_page_size_notify(move |_| {
                let photo = photo.clone();
                // Not while the sizes are being given out.
                glib::idle_add_local_once(move || {
                    if let Some(photo) = photo.upgrade().map(Self) {
                        photo.resize((photo.0.scrolled.width(), photo.0.scrolled.height()));
                    }
                });
            });
        }
    }

    fn decode(&self, max: Option<(i32, i32)>) {
        let photo = Rc::downgrade(&self.0);
        let Some(path) = self.0.path.clone() else {
            return;
        };
        glib::spawn_future_local(async move {
            let texture = match max {
                Some(max) => media::decode_fit(path, max).await,
                None => gio::spawn_blocking(move || gdk::Texture::from_filename(path).ok())
                    .await
                    .ok()
                    .flatten(),
            };
            let (Some(photo), Some(texture)) = (photo.upgrade(), texture) else {
                return;
            };
            if max.is_none() || !photo.has_full.get() {
                let (width, height) = (texture.width(), texture.height());
                let is_on_side = photo.turns.get() % 2 == 1;
                photo.texture.replace(Some(texture.upcast()));
                let photo = Self(photo);
                photo.draw();
                photo.follow_shape(if is_on_side {
                    (height, width)
                } else {
                    (width, height)
                });
            }
        });
    }

    /// Telegram may have another shape for a photo than the file really has, or none.
    fn follow_shape(&self, real: (i32, i32)) {
        let ratio = |size: (i32, i32)| f64::from(size.0) / f64::from(size.1.max(1));
        let shown = &self.0.scrolled;
        if (ratio(real) / ratio(self.0.size.get()) - 1.0).abs() > 0.02 {
            self.0.size.set(real);
            self.resize((shown.width(), shown.height()));
        }
    }

    fn middle(&self) -> (f64, f64) {
        let shown = &self.0.scrolled;
        (
            f64::from(shown.width()) / 2.0,
            f64::from(shown.height()) / 2.0,
        )
    }

    /// Zooms and keeps the point at `anchor` where it is.
    fn zoom_to(&self, zoom: f64, anchor: (f64, f64)) {
        let parts = &self.0;
        let window = (parts.scrolled.width(), parts.scrolled.height());
        let old = parts.zoom.get();
        let zoom = zoom.clamp(1.0, MAX_ZOOM);
        parts.zoom.set(zoom);
        if zoom > 1.0 && !parts.has_full.replace(true) {
            self.decode(None);
        }
        self.resize(window);

        let fitted = self.fitted(window);
        for (adjustment, anchor, fitted, shown) in [
            (parts.scrolled.hadjustment(), anchor.0, fitted.0, window.0),
            (parts.scrolled.vadjustment(), anchor.1, fitted.1, window.1),
        ] {
            let (before, after, shown) = (fitted * old, fitted * zoom, f64::from(shown));
            let value = kept_offset(adjustment.value(), anchor, before, after, shown);
            // The new size counts only from the next layout on.
            adjustment.set_upper(after.max(shown));
            adjustment.set_value(value);
        }
    }

    fn glide_to(&self, zoom: f64, anchor: (f64, f64)) {
        let photo = Rc::downgrade(&self.0);
        let target = adw::CallbackAnimationTarget::new(move |zoom| {
            if let Some(photo) = photo.upgrade() {
                Self(photo).zoom_to(zoom, anchor);
            }
        });
        let to = zoom.clamp(1.0, MAX_ZOOM);
        let glide = adw::TimedAnimation::builder()
            .widget(&self.0.scrolled)
            .value_from(self.0.zoom.get())
            .value_to(to)
            .duration(ZOOM_MS)
            .easing(adw::Easing::EaseOutCubic)
            .target(&target)
            .build();
        if let Some(running) = self.0.animation.replace(Some(glide.clone())) {
            running.pause();
        }
        glide.play();
    }

    fn add_controllers(&self) {
        let click = gtk::GestureClick::new();
        let photo = Rc::downgrade(&self.0);
        click.connect_pressed(move |gesture, presses, x, y| {
            let Some(photo) = photo.upgrade().map(Self).filter(|_| presses == 2) else {
                return;
            };
            gesture.set_state(gtk::EventSequenceState::Claimed);
            let zoom = if photo.is_zoomed() {
                1.0
            } else {
                DOUBLE_CLICK_ZOOM
            };
            photo.glide_to(zoom, (x, y));
        });
        self.0.scrolled.add_controller(click);

        let pinch = gtk::GestureZoom::new();
        let start = Rc::new(Cell::new(1.0));
        let (photo, before) = (Rc::downgrade(&self.0), start.clone());
        pinch.connect_begin(move |_, _| {
            if let Some(photo) = photo.upgrade() {
                before.set(photo.zoom.get());
            }
        });
        let photo = Rc::downgrade(&self.0);
        pinch.connect_scale_changed(move |pinch, scale| {
            if let Some(photo) = photo.upgrade().map(Self) {
                let at = pinch.bounding_box_center().unwrap_or(photo.middle());
                photo.zoom_to(start.get() * scale, at);
            }
        });
        self.0.scrolled.add_controller(pinch);

        let pointer = Rc::new(Cell::new(None));
        let motion = gtk::EventControllerMotion::new();
        let at = pointer.clone();
        motion.connect_motion(move |_, x, y| at.set(Some((x, y))));
        self.0.scrolled.add_controller(motion);
        let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        wheel.set_propagation_phase(gtk::PropagationPhase::Capture);
        let photo = Rc::downgrade(&self.0);
        wheel.connect_scroll(move |wheel, _, dy| {
            let has_ctrl = wheel
                .current_event_state()
                .contains(gdk::ModifierType::CONTROL_MASK);
            let Some(photo) = photo.upgrade().map(Self) else {
                return glib::Propagation::Proceed;
            };
            if !has_ctrl && wheel.unit() != gdk::ScrollUnit::Wheel {
                return glib::Propagation::Proceed;
            }
            let at = pointer.get().unwrap_or(photo.middle());
            let steps = match wheel.unit() {
                gdk::ScrollUnit::Wheel => dy,
                _ => dy / 25.0,
            };
            photo.zoom_to(photo.0.zoom.get() * WHEEL_STEP.powf(-steps), at);
            glib::Propagation::Stop
        });
        self.0.scrolled.add_controller(wheel);

        let drag = gtk::GestureDrag::new();
        let from = Rc::new(Cell::new((0.0, 0.0)));
        let (photo, start) = (Rc::downgrade(&self.0), from.clone());
        drag.connect_drag_begin(move |drag, _, _| {
            match photo.upgrade() {
                Some(photo) if photo.zoom.get() > 1.0 => {
                    start.set((
                        photo.scrolled.hadjustment().value(),
                        photo.scrolled.vadjustment().value(),
                    ));
                }
                // The viewer moves the whole picture then.
                _ => {
                    drag.set_state(gtk::EventSequenceState::Denied);
                }
            }
        });
        let photo = Rc::downgrade(&self.0);
        drag.connect_drag_update(move |drag, x, y| {
            let Some(photo) = photo.upgrade() else { return };
            if x.hypot(y) > 4.0 {
                drag.set_state(gtk::EventSequenceState::Claimed);
            }
            let (left, top) = from.get();
            photo.scrolled.hadjustment().set_value(left - x);
            photo.scrolled.vadjustment().set_value(top - y);
        });
        self.0.scrolled.add_controller(drag);
    }
}

/// How far to scroll after a zoom so that the point `anchor` pixels into the window stays there.
/// Pictures smaller than the window sit in its middle.
fn kept_offset(offset: f64, anchor: f64, before: f64, after: f64, shown: f64) -> f64 {
    let margin = |size: f64| ((shown - size) / 2.0).max(0.0);
    let point = (offset + anchor - margin(before)) / before.max(1.0);
    point * after + margin(after) - anchor
}

fn turned(texture: &gdk::Paintable, turns: u8) -> Option<gdk::Paintable> {
    if turns == 0 {
        return Some(texture.clone());
    }
    let (width, height) = (texture.intrinsic_width(), texture.intrinsic_height());
    let (w, h) = (width as f32, height as f32);
    // Where the turn leaves the top left corner of what is seen.
    let (corner, size) = match turns {
        1 => ((0.0, w), (h, w)),
        2 => ((w, h), (w, h)),
        _ => ((h, 0.0), (h, w)),
    };
    let snapshot = gtk::Snapshot::new();
    let turn = gsk::Transform::new()
        .translate(&graphene::Point::new(corner.0, corner.1))
        .rotate(-90.0 * f32::from(turns));
    snapshot.transform(Some(&turn));
    texture.snapshot(&snapshot, width.into(), height.into());
    snapshot.to_paintable(Some(&graphene::Size::new(size.0, size.1)))
}

#[cfg(test)]
mod tests {
    use super::kept_offset;

    #[test]
    fn the_point_under_the_pointer_stays() {
        // Twice as big: what was 100 px in is 200 px in now.
        assert_eq!(kept_offset(0.0, 100.0, 400.0, 800.0, 400.0), 100.0);
        // The picture had 100 px of black beside it.
        assert_eq!(kept_offset(0.0, 200.0, 200.0, 800.0, 400.0), 200.0);
    }
}
