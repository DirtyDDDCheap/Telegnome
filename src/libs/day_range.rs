//! Whole days in local time, from the first to the last, both included.

use relm4::gtk::glib;

use crate::libs::format;

#[derive(Clone, Debug, PartialEq)]
pub struct DayRange {
    first: glib::DateTime,
    last: glib::DateTime,
}

impl DayRange {
    /// In either order.
    pub fn between(one: &glib::DateTime, other: &glib::DateTime) -> Option<Self> {
        let (first, last) = if one <= other {
            (one, other)
        } else {
            (other, one)
        };
        Some(Self {
            first: midnight(first)?,
            last: midnight(last)?,
        })
    }

    /// `count` days that end `days_ago`.
    pub fn recent(count: i32, days_ago: i32) -> Option<Self> {
        let last = glib::DateTime::now_local().ok()?.add_days(-days_ago).ok()?;
        Self::between(&last.add_days(1 - count).ok()?, &last)
    }

    pub fn first(&self) -> &glib::DateTime {
        &self.first
    }

    pub fn last(&self) -> &glib::DateTime {
        &self.last
    }

    /// The first second, as Telegram counts time.
    pub fn start(&self) -> i32 {
        unix(&self.first)
    }

    /// The last second.
    pub fn end(&self) -> i32 {
        // Not 24 hours later: some days are shorter or longer.
        let next = self.last.add_days(1).as_ref().ok().and_then(midnight);
        next.map_or(i32::MAX, |next| unix(&next) - 1)
    }

    pub fn contains(&self, unix_time: i32) -> bool {
        (self.start()..=self.end()).contains(&unix_time)
    }

    /// "Today", "12 Nov – 3 Dec".
    pub fn label(&self) -> String {
        let first = format::format_day(self.start());
        if self.first == self.last {
            return first;
        }
        format!("{first} – {}", format::format_day(self.end()))
    }
}

fn midnight(date: &glib::DateTime) -> Option<glib::DateTime> {
    let (year, month, day) = date.ymd();
    glib::DateTime::from_local(year, month, day, 0, 0, 0.0).ok()
}

fn unix(date: &glib::DateTime) -> i32 {
    i32::try_from(date.to_unix()).unwrap_or(i32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(day: i32, hour: i32) -> glib::DateTime {
        glib::DateTime::from_local(2026, 12, day, hour, 30, 0.0).unwrap()
    }

    #[test]
    fn a_range_holds_its_days_whole_in_either_order() {
        let range = DayRange::between(&at(12, 9), &at(5, 18)).unwrap();
        assert!(range.contains(unix(&at(5, 0))));
        assert!(range.contains(unix(&at(12, 23))));
        assert!(!range.contains(unix(&at(4, 23))));
        assert!(!range.contains(unix(&at(13, 0))));
    }

    #[test]
    fn recent_days_count_the_last_one() {
        let week = DayRange::recent(7, 0).unwrap();
        assert_eq!(week.last().difference(week.first()).as_days(), 6);
    }
}
