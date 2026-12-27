//! A whole video as a row of pictures, or a voice message as its waveform, with a handle at
//! each end of what is kept.

use std::cell::{Cell, RefCell};
use std::time::Duration;

use relm4::gtk::prelude::*;
use relm4::gtk::subclass::prelude::*;
use relm4::gtk::{self, gdk, glib, graphene, gsk};

use crate::libs::recorder::{MAX_SAMPLE, resample};

const HEIGHT: i32 = 52;
const SOUND_HEIGHT: i32 = 32;
const BAR: f32 = 3.0;
const BAR_STEP: f32 = 5.0;
const HANDLE: f64 = 12.0;
/// How near the pointer has to be to a handle, beside its own width.
const REACH: f64 = 6.0;
const RADIUS: f32 = 8.0;
const LINE: f32 = 3.0;
/// The shortest piece that can be cut out.
const MIN_LENGTH: Duration = Duration::from_secs(1);
const KEY_STEP: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Range {
    pub start: Duration,
    pub end: Duration,
}

impl Range {
    pub fn length(self) -> Duration {
        self.end.saturating_sub(self.start)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Start,
    End,
    Position,
}

/// What the user moved, and where to.
type OnMove = Box<dyn Fn(Part, Duration)>;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct TrimStrip {
        pub pictures: RefCell<Vec<gdk::Texture>>,
        /// Of a sound, instead of pictures.
        pub levels: RefCell<Option<Vec<u8>>>,
        /// How many pictures there will be.
        pub count: Cell<usize>,
        pub duration: Cell<Duration>,
        pub range: Cell<Range>,
        pub position: Cell<Duration>,
        pub drag: Cell<Option<Part>>,
        pub on_move: RefCell<Option<OnMove>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TrimStrip {
        const NAME: &'static str = "GgramTrimStrip";
        type Type = super::TrimStrip;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for TrimStrip {}

    impl WidgetImpl for TrimStrip {
        fn measure(&self, orientation: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            match orientation {
                gtk::Orientation::Vertical => {
                    let is_sound = self.levels.borrow().is_some();
                    let height = if is_sound { SOUND_HEIGHT } else { HEIGHT };
                    (height, height, -1, -1)
                }
                _ => (120, 300, -1, -1),
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            self.obj().draw(snapshot);
        }
    }
}

glib::wrapper! {
    pub struct TrimStrip(ObjectSubclass<imp::TrimStrip>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl TrimStrip {
    pub fn new(count: usize) -> Self {
        let strip: Self = glib::Object::builder()
            .property("focusable", true)
            .property("hexpand", true)
            .build();
        strip.imp().count.set(count);
        strip.connect_pointer();
        strip.connect_keys();
        strip
    }

    pub fn of_sound() -> Self {
        let strip = Self::new(0);
        strip.set_levels(Vec::new());
        strip.add_css_class("trim-strip");
        strip
    }

    pub fn set_levels(&self, levels: Vec<u8>) {
        self.imp().levels.replace(Some(levels));
        self.queue_draw();
    }

    pub fn connect_moved(&self, on_move: impl Fn(Part, Duration) + 'static) {
        self.imp().on_move.replace(Some(Box::new(on_move)));
    }

    pub fn show(&self, duration: Duration, range: Range) {
        self.imp().duration.set(duration);
        self.set_range(range);
    }

    pub fn add_picture(&self, picture: gdk::Texture) {
        self.imp().pictures.borrow_mut().push(picture);
        self.queue_draw();
    }

    pub fn range(&self) -> Range {
        self.imp().range.get()
    }

    pub fn duration(&self) -> Duration {
        self.imp().duration.get()
    }

    pub fn set_range(&self, range: Range) {
        self.imp().range.set(range);
        self.queue_draw();
    }

    pub fn position(&self) -> Duration {
        self.imp().position.get()
    }

    pub fn set_position(&self, position: Duration) {
        if self.imp().position.replace(position) != position {
            self.queue_draw();
        }
    }

    /// Room for the pictures, between the handles at the outermost places.
    fn room(&self) -> f64 {
        (f64::from(self.width()) - 2.0 * HANDLE).max(1.0)
    }

    fn x_of(&self, at: Duration) -> f64 {
        let whole = self.duration().as_secs_f64();
        if whole <= 0.0 {
            return HANDLE;
        }
        HANDLE + self.room() * (at.as_secs_f64() / whole).clamp(0.0, 1.0)
    }

    fn time_at(&self, x: f64) -> Duration {
        self.duration()
            .mul_f64(((x - HANDLE) / self.room()).clamp(0.0, 1.0))
    }

    fn part_at(&self, x: f64) -> Part {
        let range = self.range();
        let (start, end) = (self.x_of(range.start), self.x_of(range.end));
        // Outside first: the handles of a short piece almost touch.
        if (start - HANDLE - REACH..=start + REACH.min((end - start) / 3.0)).contains(&x) {
            Part::Start
        } else if (end - REACH.min((end - start) / 3.0)..=end + HANDLE + REACH).contains(&x) {
            Part::End
        } else {
            Part::Position
        }
    }

    fn change(&self, part: Part, to: Duration) {
        let imp = self.imp();
        let (range, at) = moved(self.range(), part, to, self.duration());
        self.set_range(range);
        imp.position.set(at);
        if let Some(on_move) = &*imp.on_move.borrow() {
            on_move(part, at);
        }
    }

    fn connect_pointer(&self) {
        let motion = gtk::EventControllerMotion::new();
        let weak = self.downgrade();
        motion.connect_motion(move |_, x, _| {
            if let Some(strip) = weak.upgrade()
                && strip.imp().drag.get().is_none()
            {
                let is_handle = strip.part_at(x) != Part::Position;
                strip.set_cursor_from_name(is_handle.then_some("ew-resize"));
            }
        });
        self.add_controller(motion);

        let drag = gtk::GestureDrag::new();
        let weak = self.downgrade();
        drag.connect_drag_begin(move |gesture, x, _| {
            let Some(strip) = weak.upgrade() else {
                return;
            };
            gesture.set_state(gtk::EventSequenceState::Claimed);
            strip.grab_focus();
            let part = strip.part_at(x);
            strip.imp().drag.set(Some(part));
            if part == Part::Position {
                strip.change(part, strip.time_at(x));
            }
        });
        let weak = self.downgrade();
        drag.connect_drag_update(move |gesture, by, _| {
            if let (Some(strip), Some((x, _))) = (weak.upgrade(), gesture.start_point())
                && let Some(part) = strip.imp().drag.get()
            {
                strip.change(part, strip.time_at(x + by));
            }
        });
        let weak = self.downgrade();
        drag.connect_end(move |_, _| {
            if let Some(strip) = weak.upgrade() {
                strip.imp().drag.set(None);
            }
        });
        self.add_controller(drag);
    }

    /// The arrow keys move the start, with Shift the end.
    fn connect_keys(&self) {
        let keys = gtk::EventControllerKey::new();
        let weak = self.downgrade();
        keys.connect_key_pressed(move |_, key, _, state| {
            let Some(strip) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let range = strip.range();
            let (part, from) = if state.contains(gdk::ModifierType::SHIFT_MASK) {
                (Part::End, range.end)
            } else {
                (Part::Start, range.start)
            };
            let to = match key {
                gdk::Key::Left => from.saturating_sub(KEY_STEP),
                gdk::Key::Right => from + KEY_STEP,
                _ => return glib::Propagation::Proceed,
            };
            strip.change(part, to);
            glib::Propagation::Stop
        });
        self.add_controller(keys);
    }

    fn draw(&self, snapshot: &gtk::Snapshot) {
        let imp = self.imp();
        let (width, height) = (self.width() as f32, self.height() as f32);
        let whole = graphene::Rect::new(0.0, 0.0, width, height);
        snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(whole, RADIUS));
        snapshot.append_color(&gdk::RGBA::new(0.5, 0.5, 0.5, 0.25), &whole);
        self.draw_pictures(snapshot, height);
        self.draw_levels(snapshot, height);

        let range = self.range();
        let (start, end) = (self.x_of(range.start) as f32, self.x_of(range.end) as f32);
        let handle = HANDLE as f32;
        let dark = gdk::RGBA::new(0.0, 0.0, 0.0, 0.6);
        let is_sound = imp.levels.borrow().is_some();
        for (from, to) in [(0.0, start - handle), (end + handle, width)] {
            if to > from && !is_sound {
                let area = graphene::Rect::new(from, 0.0, to - from, height);
                snapshot.append_color(&dark, &area);
            }
        }
        snapshot.pop();

        // The style sheet gives it the accent color.
        let color = self.color();
        let kept = graphene::Rect::new(start - handle, 0.0, end - start + 2.0 * handle, height);
        let frame = gsk::RoundedRect::from_rect(kept, RADIUS);
        let widths = [LINE, handle, LINE, handle];
        snapshot.append_border(&frame, &widths, &[color; 4]);
        for x in [start - handle / 2.0, end + handle / 2.0] {
            let grip = graphene::Rect::new(x - 1.0, height / 2.0 - 7.0, 2.0, 14.0);
            snapshot.append_color(&gdk::RGBA::WHITE, &grip);
        }
        // The bars of a sound show how far it is.
        if is_sound {
            return;
        }

        let at = imp.position.get().clamp(range.start, range.end);
        let x = (self.x_of(at) as f32).clamp(start + 1.0, (end - 1.0).max(start + 1.0));
        let line = graphene::Rect::new(x - 1.0, 0.0, 2.0, height);
        snapshot.append_color(&gdk::RGBA::WHITE, &line);
    }

    /// Bars in the accent color, paler where the sound is cut off or hasn't been played.
    fn draw_levels(&self, snapshot: &gtk::Snapshot, height: f32) {
        let levels = self.imp().levels.borrow();
        let Some(levels) = levels.as_ref().filter(|levels| !levels.is_empty()) else {
            return;
        };
        let (range, position) = (self.range(), self.position());
        let count = (self.room() as f32 / BAR_STEP) as usize;
        let samples = resample(levels, count.max(1));
        for (index, level) in samples.iter().enumerate() {
            let x = HANDLE as f32 + index as f32 * BAR_STEP + (BAR_STEP - BAR) / 2.0;
            let at = self.time_at(f64::from(x + BAR / 2.0));
            let alpha = if at < range.start || at > range.end {
                0.25
            } else if at > position {
                0.55
            } else {
                1.0
            };
            let tall = (f32::from(*level) / f32::from(MAX_SAMPLE) * (height - 10.0)).max(BAR);
            let bar = graphene::Rect::new(x, (height - tall) / 2.0, BAR, tall);
            snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(bar, BAR / 2.0));
            snapshot.append_color(&self.color().with_alpha(alpha), &bar);
            snapshot.pop();
        }
    }

    /// Each picture fills its place; its sides are cut off where needed.
    fn draw_pictures(&self, snapshot: &gtk::Snapshot, height: f32) {
        let imp = self.imp();
        let side = self.room() as f32 / imp.count.get().max(1) as f32;
        for (index, picture) in imp.pictures.borrow().iter().enumerate() {
            let place = graphene::Rect::new(HANDLE as f32 + index as f32 * side, 0.0, side, height);
            let (w, h) = (picture.width() as f32, picture.height() as f32);
            let scale = (side / w).max(height / h);
            let shown = graphene::Rect::new(
                place.x() + (side - w * scale) / 2.0,
                (height - h * scale) / 2.0,
                w * scale,
                h * scale,
            );
            snapshot.push_clip(&place);
            snapshot.append_scaled_texture(picture, gsk::ScalingFilter::Trilinear, &shown);
            snapshot.pop();
        }
    }
}

/// The range after one of its parts was moved, and where that part is now.
fn moved(range: Range, part: Part, to: Duration, whole: Duration) -> (Range, Duration) {
    let shortest = MIN_LENGTH.min(whole);
    match part {
        Part::Start => {
            let start = to.min(range.end.saturating_sub(shortest));
            (Range { start, ..range }, start)
        }
        Part::End => {
            let end = to.max(range.start + shortest).min(whole);
            (Range { end, ..range }, end)
        }
        Part::Position => (range, to.clamp(range.start, range.end)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn seconds(count: u64) -> Duration {
        Duration::from_secs(count)
    }

    #[test]
    fn the_ends_keep_apart_and_inside() {
        let range = Range {
            start: seconds(10),
            end: seconds(20),
        };
        let whole = seconds(30);
        let (after, at) = moved(range, Part::Start, seconds(25), whole);
        assert_eq!((after.start, at), (seconds(19), seconds(19)));
        let (after, _) = moved(range, Part::End, seconds(3), whole);
        assert_eq!(after.end, seconds(11));
        let (after, _) = moved(range, Part::End, seconds(99), whole);
        assert_eq!(after.end, whole);
        let (after, at) = moved(range, Part::Position, seconds(2), whole);
        assert_eq!((after, at), (range, seconds(10)));
    }

    #[test]
    fn a_very_short_video_stays_whole() {
        let whole = Duration::from_millis(400);
        let range = Range {
            start: Duration::ZERO,
            end: whole,
        };
        assert_eq!(moved(range, Part::Start, whole, whole).0, range);
        assert_eq!(moved(range, Part::End, Duration::ZERO, whole).0, range);
    }
}
