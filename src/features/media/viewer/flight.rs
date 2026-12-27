//! The picture on its way between the chat and the middle of the window, over the black that
//! comes and goes with it. It only redraws: nothing is laid out again while it moves.

use std::cell::RefCell;

use relm4::gtk::prelude::*;
use relm4::gtk::subclass::prelude::*;
use relm4::gtk::{gdk, glib, graphene, gsk};

/// How dark it gets behind the picture.
const SHADE: f32 = 0.94;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub radius: f32,
    pub opacity: f32,
    /// From 0, the window as it was, to 1.
    pub shade: f32,
}

impl Place {
    /// The biggest place for a picture of `size` in the middle of `area` (x, y, width, height).
    pub fn fitted(size: (i32, i32), area: (f32, f32, f32, f32)) -> Self {
        let (x, y, width, height) = area;
        let (own_width, own_height) = (size.0.max(1) as f32, size.1.max(1) as f32);
        let scale = (width / own_width).min(height / own_height).max(0.0);
        let (fit_width, fit_height) = (own_width * scale, own_height * scale);
        Self {
            x: x + (width - fit_width) / 2.0,
            y: y + (height - fit_height) / 2.0,
            width: fit_width,
            height: fit_height,
            radius: 0.0,
            opacity: 1.0,
            shade: 1.0,
        }
    }

    pub fn scaled(self, scale: f32) -> Self {
        Self {
            x: self.x + self.width * (1.0 - scale) / 2.0,
            y: self.y + self.height * (1.0 - scale) / 2.0,
            width: self.width * scale,
            height: self.height * scale,
            ..self
        }
    }

    pub fn moved(self, x: f32, y: f32) -> Self {
        Self {
            x: self.x + x,
            y: self.y + y,
            ..self
        }
    }

    pub fn between(self, to: Self, progress: f32) -> Self {
        let mix = |from: f32, to: f32| from + (to - from) * progress;
        Self {
            x: mix(self.x, to.x),
            y: mix(self.y, to.y),
            width: mix(self.width, to.width),
            height: mix(self.height, to.height),
            radius: mix(self.radius, to.radius),
            opacity: mix(self.opacity, to.opacity),
            shade: mix(self.shade, to.shade),
        }
    }
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Flight {
        pub picture: RefCell<Option<gdk::Paintable>>,
        pub place: RefCell<Option<Place>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Flight {
        const NAME: &'static str = "GgramFlight";
        type Type = super::Flight;
        type Interfaces = (gdk::Paintable,);
    }

    impl ObjectImpl for Flight {}

    impl PaintableImpl for Flight {
        fn snapshot(&self, snapshot: &gdk::Snapshot, width: f64, height: f64) {
            let (Some(place), Some(snapshot)) = (
                *self.place.borrow(),
                snapshot.downcast_ref::<relm4::gtk::Snapshot>(),
            ) else {
                return;
            };
            let window = graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
            snapshot.append_color(&gdk::RGBA::new(0.0, 0.0, 0.0, SHADE * place.shade), &window);
            let picture = self.picture.borrow();
            let Some(picture) = &*picture else { return };

            let bounds = graphene::Rect::new(place.x, place.y, place.width, place.height);
            snapshot.push_opacity(f64::from(place.opacity));
            snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(bounds, place.radius));
            let covering = covering(&place, picture.intrinsic_aspect_ratio() as f32);
            snapshot.translate(&graphene::Point::new(covering.0, covering.1));
            picture.snapshot(snapshot, f64::from(covering.2), f64::from(covering.3));
            snapshot.pop();
            snapshot.pop();
        }
    }
}

/// Where a picture that covers the place goes: a tile of an album shows only a part of it.
fn covering(place: &Place, ratio: f32) -> (f32, f32, f32, f32) {
    let ratio = if ratio > 0.0 {
        ratio
    } else {
        place.width / place.height.max(1.0)
    };
    let width = place.width.max(place.height * ratio);
    let height = width / ratio.max(f32::MIN_POSITIVE);
    (
        place.x + (place.width - width) / 2.0,
        place.y + (place.height - height) / 2.0,
        width,
        height,
    )
}

glib::wrapper! {
    pub struct Flight(ObjectSubclass<imp::Flight>) @implements gdk::Paintable;
}

impl Default for Flight {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl Flight {
    pub fn set_picture(&self, picture: Option<gdk::Paintable>) {
        self.imp().picture.replace(picture);
        self.invalidate_contents();
    }

    pub fn has_picture(&self) -> bool {
        self.imp().picture.borrow().is_some()
    }

    pub fn place(&self) -> Option<Place> {
        *self.imp().place.borrow()
    }

    pub fn move_to(&self, place: Place) {
        self.imp().place.replace(Some(place));
        self.invalidate_contents();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_fits_in_the_middle() {
        let place = Place::fitted((200, 100), (10.0, 20.0, 400.0, 400.0));
        assert_eq!((place.x, place.y), (10.0, 120.0));
        assert_eq!((place.width, place.height), (400.0, 200.0));
    }

    #[test]
    fn a_flight_ends_where_it_should() {
        let from = Place::fitted((100, 100), (0.0, 0.0, 50.0, 50.0));
        let to = Place::fitted((100, 100), (0.0, 0.0, 500.0, 500.0));
        assert_eq!(from.between(to, 0.0), from);
        assert_eq!(from.between(to, 1.0), to);
    }

    #[test]
    fn a_wide_picture_covers_a_square_tile() {
        let tile = Place::fitted((100, 100), (0.0, 0.0, 100.0, 100.0));
        assert_eq!(covering(&tile, 2.0), (-50.0, 0.0, 200.0, 100.0));
        assert_eq!(covering(&tile, 0.5), (0.0, -50.0, 100.0, 200.0));
    }
}
