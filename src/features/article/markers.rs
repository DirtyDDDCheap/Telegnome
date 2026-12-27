//! The bullets, numbers and checkboxes in front of the lines of lists.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::prelude::*;

use super::document::Mark;

/// The room for a marker, and how far a nested list goes in.
pub const WIDTH: i32 = 26;
const GAP: i32 = 6;

pub struct Marker {
    pub line: i32,
    pub mark: Mark,
    pub number: i32,
    /// Where the line's text starts.
    pub left: i32,
}

/// Overlays can't be taken out of a text view again: hidden ones wait for the next line.
#[derive(Default)]
pub struct Markers {
    pool: RefCell<Vec<Slot>>,
    on_check: OnCheck,
}

type OnCheck = Rc<RefCell<Option<Box<dyn Fn(i32)>>>>;

struct Slot {
    root: gtk::Box,
    label: gtk::Label,
    check: gtk::CheckButton,
    line: Rc<Cell<i32>>,
    is_changing: Rc<Cell<bool>>,
}

impl Markers {
    /// A click on the checkbox of a line.
    pub fn connect_check(&self, on_check: impl Fn(i32) + 'static) {
        self.on_check.replace(Some(Box::new(on_check)));
    }

    pub fn show(&self, view: &gtk::TextView, markers: &[Marker]) {
        let mut pool = self.pool.borrow_mut();
        while pool.len() < markers.len() {
            let slot = Slot::new(&self.on_check);
            view.add_overlay(&slot.root, 0, 0);
            pool.push(slot);
        }
        for (index, slot) in pool.iter().enumerate() {
            let marker = markers.get(index);
            slot.root.set_visible(marker.is_some());
            let Some(marker) = marker else { continue };
            slot.show(marker);
            let start = view.buffer().iter_at_line(marker.line);
            let Some(start) = start else { continue };
            let place = view.iter_location(&start);
            let (_, height, ..) = slot.root.measure(gtk::Orientation::Vertical, WIDTH);
            let y = place.y() + (place.height() - height) / 2;
            view.move_overlay(&slot.root, marker.left - WIDTH - GAP, y);
        }
    }
}

impl Slot {
    fn new(on_check: &OnCheck) -> Self {
        let root = gtk::Box::builder().width_request(WIDTH).build();
        let label = gtk::Label::builder()
            .halign(gtk::Align::End)
            .hexpand(true)
            .css_classes(["article-marker"])
            .build();
        let check = gtk::CheckButton::builder()
            .halign(gtk::Align::End)
            .hexpand(true)
            .focusable(false)
            .cursor(&gtk::gdk::Cursor::from_name("default", None).expect("a standard cursor"))
            .build();
        root.append(&label);
        root.append(&check);

        let (line, is_changing) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(false)));
        let (at, by_code, on_check) = (line.clone(), is_changing.clone(), on_check.clone());
        check.connect_toggled(move |_| {
            if !by_code.get()
                && let Some(on_check) = &*on_check.borrow()
            {
                on_check(at.get());
            }
        });
        Self {
            root,
            label,
            check,
            line,
            is_changing,
        }
    }

    fn show(&self, marker: &Marker) {
        self.line.set(marker.line);
        let is_check = matches!(marker.mark, Mark::Check(_));
        self.label.set_visible(!is_check);
        self.check.set_visible(is_check);
        self.label.set_label(&match marker.mark {
            Mark::Number => format!("{}.", marker.number),
            _ => "•".to_owned(),
        });
        self.is_changing.set(true);
        self.check.set_active(marker.mark == Mark::Check(true));
        self.is_changing.set(false);
    }
}
