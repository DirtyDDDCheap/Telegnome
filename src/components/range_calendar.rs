//! Picks a day, or with a second click all days up to another one.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::{self, glib};

use crate::components::widgets::icon_button;
use crate::libs::day_range::DayRange;
use crate::libs::format;

const DAYS_IN_WEEK: i32 = 7;
/// A month reaches into six weeks at most.
const CELLS: i32 = 6 * DAYS_IN_WEEK;

#[derive(Clone)]
pub struct RangeCalendar {
    pub root: gtk::Box,
    parts: Rc<Parts>,
}

struct Parts {
    /// The first day of the shown month.
    month: RefCell<glib::DateTime>,
    range: RefCell<Option<DayRange>>,
    /// The next click ends the range.
    is_open_ended: Cell<bool>,
    month_name: gtk::Label,
    year: gtk::Label,
    next_month: gtk::Button,
    next_year: gtk::Button,
    days: Vec<gtk::Button>,
    on_pick: Box<dyn Fn(DayRange)>,
}

impl RangeCalendar {
    pub fn new(on_pick: impl Fn(DayRange) + 'static) -> Self {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .css_classes(["range-calendar"])
            .build();

        let (month_name, year) = (title(9), title(4));
        let previous_month = icon_button("ggram-back-symbolic", &gettext("Previous Month"));
        let next_month = icon_button("ggram-forward-arrow-symbolic", &gettext("Next Month"));
        let previous_year = icon_button("ggram-back-symbolic", &gettext("Previous Year"));
        let next_year = icon_button("ggram-forward-arrow-symbolic", &gettext("Next Year"));
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        top.append(&previous_month);
        top.append(&month_name);
        top.append(&next_month);
        previous_year.set_hexpand(true);
        previous_year.set_halign(gtk::Align::End);
        top.append(&previous_year);
        top.append(&year);
        top.append(&next_year);
        root.append(&top);

        let grid = gtk::Grid::builder().column_homogeneous(true).build();
        for column in 0..DAYS_IN_WEEK {
            let name = gtk::Label::builder()
                .label(format::weekday_abbreviation(column + 1))
                .css_classes(["weekday"])
                .build();
            grid.attach(&name, column, 0, 1, 1);
        }
        let days: Vec<gtk::Button> = (0..CELLS)
            .map(|cell| {
                let day = gtk::Button::builder().label("").build();
                grid.attach(&day, cell % DAYS_IN_WEEK, 1 + cell / DAYS_IN_WEEK, 1, 1);
                day
            })
            .collect();
        root.append(&grid);

        let parts = Rc::new(Parts {
            month: RefCell::new(today()),
            range: RefCell::default(),
            is_open_ended: Cell::default(),
            month_name,
            year,
            next_month: next_month.clone(),
            next_year: next_year.clone(),
            days,
            on_pick: Box::new(on_pick),
        });
        for (cell, day) in (0..).zip(&parts.days) {
            let parts = Rc::downgrade(&parts);
            day.connect_clicked(move |_| {
                if let Some(parts) = parts.upgrade() {
                    parts.click(cell);
                }
            });
        }
        let steps = [
            (previous_month, -1),
            (next_month, 1),
            (previous_year, -12),
            (next_year, 12),
        ];
        for (button, months) in steps {
            let parts = Rc::downgrade(&parts);
            button.connect_clicked(move |_| {
                if let Some(parts) = parts.upgrade() {
                    parts.turn(months);
                }
            });
        }
        root.append(&presets(&parts));

        let calendar = Self { root, parts };
        calendar.show(None);
        calendar
    }

    pub fn show(&self, range: Option<DayRange>) {
        let shown = range
            .as_ref()
            .map_or_else(today, |range| range.last().clone());
        self.parts.is_open_ended.set(false);
        self.parts.range.replace(range);
        self.parts.show_month(&shown);
    }
}

fn presets(parts: &Rc<Parts>) -> gtk::Grid {
    let grid = gtk::Grid::builder()
        .column_homogeneous(true)
        .column_spacing(6)
        .row_spacing(6)
        .build();
    let presets = [
        (gettext("Today"), 1, 0),
        (gettext("Yesterday"), 1, 1),
        (gettext("Last 7 Days"), 7, 0),
        (gettext("Last 30 Days"), 30, 0),
    ];
    for (index, (label, count, days_ago)) in (0..).zip(presets) {
        let button = gtk::Button::builder()
            .label(&label)
            .css_classes(["preset"])
            .build();
        let parts = Rc::downgrade(parts);
        button.connect_clicked(move |_| {
            if let (Some(parts), Some(range)) = (parts.upgrade(), DayRange::recent(count, days_ago))
            {
                parts.is_open_ended.set(false);
                parts.pick(range);
            }
        });
        grid.attach(&button, index % 2, index / 2, 1, 1);
    }
    grid
}

/// As wide as the longest text, so the arrows stay under the pointer.
fn title(width: i32) -> gtk::Label {
    gtk::Label::builder()
        .css_classes(["heading"])
        .width_chars(width)
        .build()
}

fn today() -> glib::DateTime {
    glib::DateTime::now_local()
        .unwrap_or_else(|_| glib::DateTime::from_unix_utc(0).expect("the epoch is a valid time"))
}

impl Parts {
    fn turn(&self, months: i32) {
        let shown = self.month.borrow().add_months(months);
        if let Ok(shown) = shown {
            // Next year may be a year with fewer months to show so far.
            self.show_month(&shown.min(today()));
        }
    }

    fn show_month(&self, date: &glib::DateTime) {
        let first = glib::DateTime::from_local(date.year(), date.month(), 1, 0, 0, 0.0);
        if let Ok(first) = first {
            self.month.replace(first);
            self.update();
        }
    }

    /// The day of a cell; the cells before the first day of the month reach into the last one.
    fn day_at(&self, cell: i32) -> Option<glib::DateTime> {
        let month = self.month.borrow();
        let day = month.add_days(cell + 1 - month.day_of_week()).ok()?;
        (day.month() == month.month()).then_some(day)
    }

    fn click(&self, cell: i32) {
        let Some(day) = self.day_at(cell) else {
            return;
        };
        let is_end = self.is_open_ended.replace(!self.is_open_ended.get());
        let start = self
            .range
            .borrow()
            .as_ref()
            .map(|range| range.first().clone());
        let start = start.filter(|_| is_end).unwrap_or_else(|| day.clone());
        if let Some(range) = DayRange::between(&start, &day) {
            self.pick(range);
        }
    }

    fn pick(&self, range: DayRange) {
        self.range.replace(Some(range.clone()));
        if self.is_open_ended.get() {
            self.update();
        } else {
            self.show_month(range.last());
        }
        (self.on_pick)(range);
    }

    fn update(&self) {
        let today = today();
        let month = self.month.borrow().clone();
        self.month_name
            .set_label(&format::month_name(month.month()));
        self.year.set_label(&month.year().to_string());
        self.next_year.set_sensitive(month.year() < today.year());
        self.next_month
            .set_sensitive((month.year(), month.month()) < (today.year(), today.month()));

        let range = self.range.borrow();
        for (cell, button) in (0..).zip(&self.days) {
            let day = self.day_at(cell);
            button.set_opacity(if day.is_some() { 1.0 } else { 0.0 });
            button.set_sensitive(day.as_ref().is_some_and(|day| *day <= today));
            let Some(day) = day else {
                button.set_css_classes(&["flat", "day"]);
                continue;
            };
            button.set_label(&day.day_of_month().to_string());
            let mut classes = vec!["flat", "day", "numeric"];
            if day.ymd() == today.ymd() {
                classes.push("today");
            }
            if let Some(range) = range
                .as_ref()
                .filter(|range| (range.first()..=range.last()).contains(&&day))
            {
                classes.push("chosen");
                if day == *range.first() {
                    classes.push("first");
                }
                if day == *range.last() {
                    classes.push("last");
                }
            }
            button.set_css_classes(&classes);
        }
    }
}
