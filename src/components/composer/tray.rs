//! The files about to be sent: pictures arranged as the chat will show them, other files below.
//! They change places by dragging, or with Ctrl+Shift and the arrows.

use std::cell::{Cell, OnceCell, RefCell};

use relm4::adw::prelude::*;
use relm4::gtk::subclass::prelude::*;
use relm4::gtk::{gdk, glib, graphene, gsk};
use relm4::{adw, gtk};

use crate::components::message_bubble::album;

const ALBUM_GAP: i32 = 12;
const FILE_GAP: i32 = 8;
/// Between the pictures of an album lies the mark of where a dragged one goes.
const MARK: i32 = 3;
const MOVE_MS: u32 = 220;
const DRAG_ICON_MAX: f64 = 200.0;
/// Room for a picture's buttons and a video's length.
const MIN_WIDTH: i32 = 112;
const MIN_HEIGHT: i32 = 80;

#[derive(Clone)]
pub struct Entry {
    pub widget: gtk::Widget,
    /// A picture's size, `None` for a file.
    pub shape: Option<(i32, i32)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Area {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

impl Area {
    fn contains(&self, x: f64, y: f64) -> bool {
        let within = |at: f64, start: i32, length: i32| {
            at >= f64::from(start) && at < f64::from(start + length)
        };
        within(x, self.x, self.width) && within(y, self.y, self.height)
    }

    fn towards(&self, other: &Self, progress: f64) -> Self {
        let mix = |from: i32, to: i32| from + (f64::from(to - from) * progress).round() as i32;
        Self {
            x: mix(self.x, other.x),
            y: mix(self.y, other.y),
            width: mix(self.width, other.width),
            height: mix(self.height, other.height),
        }
    }
}

/// Where the dragged file would go: before or after another one.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    target: usize,
    is_after: bool,
    mark: Area,
}

type OnMove = Box<dyn Fn(&gtk::Widget, &gtk::Widget, bool)>;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Tray {
        pub entries: RefCell<Vec<Entry>>,
        /// Pictures that go in one message.
        pub album: Cell<usize>,
        pub most_height: Cell<i32>,
        pub dragged: Cell<Option<usize>>,
        pub(super) place: Cell<Option<Place>>,
        pub mark: OnceCell<gtk::Widget>,
        /// Where everything was before the last move.
        pub(super) before: RefCell<Vec<(gtk::Widget, Area)>>,
        pub progress: Cell<f64>,
        pub animation: OnceCell<adw::TimedAnimation>,
        pub on_move: OnceCell<OnMove>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Tray {
        const NAME: &'static str = "GgramTray";
        type Type = super::Tray;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_accessible_role(gtk::AccessibleRole::Group);
        }
    }

    impl ObjectImpl for Tray {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().set_up();
        }

        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Tray {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let widgets: Vec<_> = (self.entries.borrow().iter())
                .map(|entry| entry.widget.measure(gtk::Orientation::Horizontal, -1))
                .collect();
            let least = widgets.iter().map(|size| size.0).max().unwrap_or_default();
            match orientation {
                gtk::Orientation::Horizontal => {
                    let natural = widgets.iter().map(|size| size.1).max().unwrap_or_default();
                    (least, natural, -1, -1)
                }
                _ => {
                    let height = self.obj().height_at(for_size.max(least));
                    (height, height, -1, -1)
                }
            }
        }

        fn size_allocate(&self, width: i32, _: i32, _: i32) {
            let areas = self.obj().areas(width).0;
            let (before, progress) = (self.before.borrow(), self.progress.get());
            for (entry, area) in self.entries.borrow().iter().zip(areas) {
                let from = before.iter().find(|(widget, _)| *widget == entry.widget);
                let area = from.map_or(area, |(_, from)| from.towards(&area, progress));
                allocate(&entry.widget, area);
            }
            if let (Some(mark), Some(place)) = (self.mark.get(), self.place.get()) {
                allocate(mark, place.mark);
            }
        }
    }

    fn allocate(widget: &gtk::Widget, area: Area) {
        // GTK warns about a widget without its minimum size.
        let (least_width, ..) = widget.measure(gtk::Orientation::Horizontal, -1);
        let width = area.width.max(least_width);
        let (least_height, ..) = widget.measure(gtk::Orientation::Vertical, width);
        let place = graphene::Point::new(area.x as f32, area.y as f32);
        widget.allocate(
            width,
            area.height.max(least_height),
            -1,
            Some(gsk::Transform::new().translate(&place)),
        );
    }
}

glib::wrapper! {
    pub struct Tray(ObjectSubclass<imp::Tray>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Tray {
    /// `on_move` gets the moved file, another one, and whether it goes after that.
    pub fn new(on_move: impl Fn(&gtk::Widget, &gtk::Widget, bool) + 'static) -> Self {
        let this: Self = glib::Object::new();
        let _ = this.imp().on_move.set(Box::new(on_move));
        this
    }

    fn set_up(&self) {
        self.add_css_class("file-tray");
        let mark = gtk::Box::builder()
            .css_classes(["drop-mark"])
            .can_target(false)
            .visible(false)
            .build();
        mark.set_parent(self);
        let _ = self.imp().mark.set(mark.upcast());

        let tray = self.downgrade();
        let step = adw::CallbackAnimationTarget::new(move |progress| {
            if let Some(tray) = tray.upgrade() {
                tray.imp().progress.set(progress);
                tray.queue_allocate();
            }
        });
        let animation = adw::TimedAnimation::new(self, 0.0, 1.0, MOVE_MS, step);
        let tray = self.downgrade();
        animation.connect_done(move |_| {
            if let Some(tray) = tray.upgrade() {
                tray.imp().before.take();
            }
        });
        let _ = self.imp().animation.set(animation);

        self.add_drag();
        self.add_drop();
        self.add_keys();
    }

    /// Shows the entries, pictures first, `album` of them in a message.
    pub fn show(&self, entries: Vec<Entry>, album: usize) {
        let imp = self.imp();
        for old in imp.entries.borrow().iter() {
            if !entries.iter().any(|entry| entry.widget == old.widget) {
                old.widget.unparent();
            }
        }
        let mut before = None;
        for entry in &entries {
            // A widget in its place keeps the focus.
            let is_placed = entry.widget.parent().as_ref() == Some(self.upcast_ref())
                && entry.widget.prev_sibling() == before;
            if !is_placed {
                entry.widget.insert_after(self, before.as_ref());
            }
            before = Some(entry.widget.clone());
        }
        // A cursor of its own tells that it can be dragged.
        for entry in &entries {
            let is_kin = |other: &&Entry| other.shape.is_some() == entry.shape.is_some();
            let can_move = entries.iter().filter(is_kin).count() > 1;
            entry
                .widget
                .set_cursor_from_name(can_move.then_some("grab"));
        }
        imp.entries.replace(entries);
        imp.album.set(album.max(1));
        self.queue_resize();
    }

    /// The highest that a picture sent by itself may get.
    pub fn set_most_height(&self, height: i32) {
        if self.imp().most_height.replace(height) != height {
            self.queue_resize();
        }
    }

    pub fn height_at(&self, width: i32) -> i32 {
        self.areas(width).1
    }

    /// How much of this width the pictures take.
    pub fn used_width(&self, width: i32) -> i32 {
        let areas = self.areas(width).0;
        let start = areas.iter().map(|area| area.x).min();
        let end = areas.iter().map(|area| area.x + area.width).max();
        end.unwrap_or_default() - start.unwrap_or_default()
    }

    /// The next `show` moves everything to its new place slowly.
    pub fn glide(&self) {
        let imp = self.imp();
        let areas = self.areas(self.width()).0;
        let entries = imp.entries.borrow();
        let before = entries.iter().map(|entry| entry.widget.clone()).zip(areas);
        imp.before.replace(before.collect());
        if let Some(animation) = imp.animation.get() {
            animation.play();
        }
    }

    /// Where each entry goes, and the height of all.
    fn areas(&self, width: i32) -> (Vec<Area>, i32) {
        let imp = self.imp();
        let entries = imp.entries.borrow();
        let shapes: Vec<_> = entries.iter().filter_map(|entry| entry.shape).collect();
        let (mut areas, mut height) = picture_areas(
            &shapes,
            imp.album.get().max(1),
            width,
            imp.most_height.get(),
        );
        for entry in entries.iter().filter(|entry| entry.shape.is_none()) {
            if !areas.is_empty() {
                height += FILE_GAP;
            }
            let (_, natural, ..) = entry.widget.measure(gtk::Orientation::Vertical, width);
            areas.push(Area {
                x: 0,
                y: height,
                width,
                height: natural,
            });
            height += natural;
        }
        (areas, height)
    }

    fn add_drag(&self) {
        let drag = gtk::DragSource::builder()
            .actions(gdk::DragAction::MOVE)
            .build();
        let grip = std::rc::Rc::new(Cell::new((0.0, 0.0)));
        let held = grip.clone();
        drag.connect_prepare(move |drag, x, y| {
            let tray = drag.widget().and_downcast::<Self>()?;
            let areas = tray.areas(tray.width()).0;
            let index = areas.iter().position(|area| area.contains(x, y))?;
            if tray.kin_of(index).len() < 2 {
                return None;
            }
            tray.imp().dragged.set(Some(index));
            held.set((x - f64::from(areas[index].x), y - f64::from(areas[index].y)));
            // Not a type that anything else here takes.
            Some(gdk::ContentProvider::for_value(&(index as u32).to_value()))
        });
        drag.connect_drag_begin(move |source, drag| {
            let tray = source.widget().and_downcast::<Self>();
            let Some(widget) = tray.and_then(|tray| tray.dragged_widget()) else {
                return;
            };
            let (width, height) = (f64::from(widget.width()), f64::from(widget.height()));
            let scale = (DRAG_ICON_MAX / width.max(height)).min(1.0);
            let small = gtk::Snapshot::new();
            let image = gtk::WidgetPaintable::new(Some(&widget)).current_image();
            image.snapshot(&small, width * scale, height * scale);
            let picture = gtk::Picture::new();
            picture.set_paintable(small.to_paintable(None).as_ref());
            picture.add_css_class("dragged-file");
            if let Ok(icon) = gtk::DragIcon::for_drag(drag).downcast::<gtk::DragIcon>() {
                icon.set_child(Some(&picture));
            }
            let (x, y) = grip.get();
            drag.set_hotspot((x * scale) as i32, (y * scale) as i32);
            widget.add_css_class("dragged");
        });
        drag.connect_drag_end(|source, _, _| {
            if let Some(tray) = source.widget().and_downcast::<Self>() {
                for entry in tray.imp().entries.borrow().iter() {
                    entry.widget.remove_css_class("dragged");
                }
                tray.imp().dragged.take();
                tray.mark(None);
            }
        });
        self.add_controller(drag);
    }

    fn add_drop(&self) {
        let drop = gtk::DropTarget::new(glib::Type::U32, gdk::DragAction::MOVE);
        let follow = |drop: &gtk::DropTarget, x: f64, y: f64| {
            let Some(tray) = drop.widget().and_downcast::<Self>() else {
                return gdk::DragAction::empty();
            };
            // Between two files the last place stays.
            if let Some(place) = tray.place_at(x, y) {
                tray.mark(place.filter(|place| tray.is_new(place)));
            }
            gdk::DragAction::MOVE
        };
        drop.connect_enter(follow);
        drop.connect_motion(follow);
        drop.connect_leave(|drop| {
            if let Some(tray) = drop.widget().and_downcast::<Self>() {
                tray.mark(None);
            }
        });
        drop.connect_drop(|drop, _, _, _| {
            let Some(tray) = drop.widget().and_downcast::<Self>() else {
                return false;
            };
            let place = tray.imp().place.get();
            tray.mark(None);
            let (Some(dragged), Some(place)) = (tray.imp().dragged.get(), place) else {
                return false;
            };
            tray.request_move(dragged, place.target, place.is_after);
            true
        });
        self.add_controller(drop);
    }

    fn add_keys(&self) {
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(|keys, key, _, state| {
            let wanted = gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::SHIFT_MASK;
            let is_later = match key {
                gdk::Key::Left | gdk::Key::Up => false,
                gdk::Key::Right | gdk::Key::Down => true,
                _ => return glib::Propagation::Proceed,
            };
            let tray = keys.widget().and_downcast::<Self>();
            let Some(tray) = tray.filter(|_| state.contains(wanted)) else {
                return glib::Propagation::Proceed;
            };
            let focus = tray.root().and_then(|root| root.focus());
            let index = focus.and_then(|focus| {
                let entries = tray.imp().entries.borrow();
                entries
                    .iter()
                    .position(|entry| focus == entry.widget || focus.is_ancestor(&entry.widget))
            });
            let Some(index) = index else {
                return glib::Propagation::Proceed;
            };
            let next = if is_later {
                Some(index + 1)
            } else {
                index.checked_sub(1)
            };
            match next.filter(|next| tray.kin_of(index).contains(next)) {
                Some(next) => tray.request_move(index, next, is_later),
                None => tray.error_bell(),
            }
            glib::Propagation::Stop
        });
        self.add_controller(keys);
    }

    fn request_move(&self, from: usize, target: usize, is_after: bool) {
        let widget = |index: usize| {
            let entries = self.imp().entries.borrow();
            entries.get(index).map(|entry| entry.widget.clone())
        };
        if let (Some(moved), Some(target), Some(on_move)) =
            (widget(from), widget(target), self.imp().on_move.get())
        {
            on_move(&moved, &target, is_after);
        }
    }

    fn dragged_widget(&self) -> Option<gtk::Widget> {
        let entries = self.imp().entries.borrow();
        Some(entries.get(self.imp().dragged.get()?)?.widget.clone())
    }

    /// The entries this one can change places with: pictures and files don't mix.
    fn kin_of(&self, index: usize) -> std::ops::Range<usize> {
        let entries = self.imp().entries.borrow();
        let pictures = entries.iter().filter(|entry| entry.shape.is_some()).count();
        if index < pictures {
            0..pictures
        } else {
            pictures..entries.len()
        }
    }

    /// `None` where nothing lies, `Some(None)` over what the dragged one can't be put beside.
    fn place_at(&self, x: f64, y: f64) -> Option<Option<Place>> {
        let areas = self.areas(self.width()).0;
        let target = areas.iter().position(|area| area.contains(x, y))?;
        let dragged = self.imp().dragged.get()?;
        if !self.kin_of(dragged).contains(&target) {
            return Some(None);
        }
        Some(Some(place_beside(&areas, target, x, y)))
    }

    fn is_new(&self, place: &Place) -> bool {
        let Some(dragged) = self.imp().dragged.get() else {
            return false;
        };
        let slot = place.target + usize::from(place.is_after);
        slot != dragged && slot != dragged + 1
    }

    fn mark(&self, place: Option<Place>) {
        if self.imp().place.replace(place) == place {
            return;
        }
        if let Some(mark) = self.imp().mark.get() {
            mark.set_visible(place.is_some());
        }
        self.queue_allocate();
    }
}

/// The half of the target under the pointer decides; the mark lies in the gap beside it.
fn place_beside(areas: &[Area], target: usize, x: f64, y: f64) -> Place {
    let area = areas[target];
    let is_row = areas
        .iter()
        .enumerate()
        .any(|(index, other)| index != target && other.y == area.y);
    let (is_after, mark) = if is_row {
        let is_after = x >= f64::from(area.x) + f64::from(area.width) / 2.0;
        let x = if is_after {
            area.x + area.width
        } else {
            area.x - MARK
        };
        let mark = Area {
            x,
            width: MARK,
            ..area
        };
        (is_after, mark)
    } else {
        let is_after = y >= f64::from(area.y) + f64::from(area.height) / 2.0;
        let y = if is_after {
            area.y + area.height
        } else {
            area.y - MARK
        };
        let mark = Area {
            y,
            height: MARK,
            ..area
        };
        (is_after, mark)
    };
    Place {
        target,
        is_after,
        mark,
    }
}

/// The pictures in their albums, and the height of all.
fn picture_areas(
    shapes: &[(i32, i32)],
    album: usize,
    width: i32,
    most_height: i32,
) -> (Vec<Area>, i32) {
    let mut areas = Vec::with_capacity(shapes.len());
    let mut y = 0;
    for shapes in shapes.chunks(album) {
        if y > 0 {
            y += ALBUM_GAP;
        }
        if let [shape] = shapes {
            let (own_width, height) = shaped(*shape, (width, most_height));
            areas.push(Area {
                x: (width - own_width) / 2,
                y,
                width: own_width,
                height,
            });
            y += height;
            continue;
        }
        let rows = album::layout(shapes, width);
        for (index, row) in rows.iter().enumerate() {
            if index > 0 {
                y += album::GAP;
            }
            let height = row.iter().map(|size| size.1).max().unwrap_or_default();
            let mut x = 0;
            for (index, (own_width, _)) in row.iter().enumerate() {
                // What rounding left over goes to the last one.
                let is_last = index + 1 == row.len();
                let own_width = if is_last { width - x } else { *own_width };
                areas.push(Area {
                    x,
                    y,
                    width: own_width,
                    height,
                });
                x += own_width + album::GAP;
            }
            y += height;
        }
    }
    (areas, y)
}

/// The largest size of this shape within `most`, wide enough for the buttons.
fn shaped(shape: (i32, i32), most: (i32, i32)) -> (i32, i32) {
    let ratio = f64::from(shape.0.max(1)) / f64::from(shape.1.max(1));
    let height = most.1.min((f64::from(most.0) / ratio).round() as i32);
    let width = (f64::from(height) * ratio).round() as i32;
    (
        width.clamp(MIN_WIDTH.min(most.0), most.0.max(1)),
        height.max(MIN_HEIGHT),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_never_overlap_or_leave_the_width() {
        for count in 1..=23 {
            for shape in [(1600, 1000), (1000, 2000), (3000, 100)] {
                for width in [328, 480, 928] {
                    let (areas, height) = picture_areas(&vec![shape; count], 10, width, 700);
                    assert_eq!(areas.len(), count);
                    for (index, area) in areas.iter().enumerate() {
                        assert!(area.x >= 0 && area.x + area.width <= width);
                        assert!(area.width > 0 && area.y + area.height <= height);
                        for other in &areas[index + 1..] {
                            let is_beside = area.x + area.width <= other.x;
                            assert!(is_beside || area.y + area.height <= other.y);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_lone_picture_keeps_its_shape() {
        let (areas, height) = picture_areas(&[(1000, 2000)], 10, 800, 600);
        assert_eq!((areas[0].x, areas[0].width, height), (250, 300, 600));
        let (areas, height) = picture_areas(&[(1600, 1000)], 10, 800, 600);
        assert_eq!((areas[0].x, areas[0].width, height), (0, 800, 500));
    }

    #[test]
    fn the_half_under_the_pointer_decides() {
        let (areas, _) = picture_areas(&[(100, 100); 2], 10, 400, 600);
        assert!(!place_beside(&areas, 1, 210.0, 10.0).is_after);
        assert!(place_beside(&areas, 1, 390.0, 10.0).is_after);
        // One below the other.
        let (areas, _) = picture_areas(&[(1600, 900); 2], 10, 400, 600);
        assert!(!place_beside(&areas, 1, 390.0, f64::from(areas[1].y + 2)).is_after);
    }
}
