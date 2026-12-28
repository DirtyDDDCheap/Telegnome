//! The numbers at the top: what it is now and how it changed.

use gettextrs::gettext;
use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk;
use tdlib_rs::types::StatisticalValue;

use crate::libs::format;

const COLUMNS: usize = 2;

#[derive(Debug, PartialEq)]
pub(super) struct Tile {
    title: String,
    value: String,
    change: Option<Change>,
}

#[derive(Debug, PartialEq)]
struct Change {
    text: String,
    is_growth: bool,
}

impl Tile {
    pub fn new(title: String, value: String) -> Self {
        Self {
            title,
            value,
            change: None,
        }
    }

    /// `None` for a zero, which Telegram for macOS leaves out.
    pub fn of(title: String, value: &StatisticalValue) -> Option<Self> {
        (value.value > 0.0).then(|| Self {
            change: Change::of(value),
            ..Self::new(title, format::short_count(value.value as i32))
        })
    }

    pub fn percent(title: String, percent: f64) -> Option<Self> {
        (percent > 0.0).then(|| Self::new(title, format!("{percent:.2}%")))
    }
}

impl Change {
    fn of(value: &StatisticalValue) -> Option<Self> {
        let by = value.value - value.previous_value;
        let count = by.abs() as i32;
        if count == 0 {
            return None;
        }
        let sign = if by > 0.0 { '+' } else { '−' };
        let mut text = format!("{sign}{}", format::short_count(count));
        if value.previous_value > 0.0 {
            let percent = (by / value.previous_value * 100.0).abs();
            text.push_str(&format!(" ({percent:.2}%)"));
        }
        Some(Self {
            text,
            is_growth: by > 0.0,
        })
    }
}

pub(super) fn group(tiles: impl IntoIterator<Item = Tile>) -> adw::PreferencesGroup {
    let grid = gtk::Grid::builder()
        .column_homogeneous(true)
        .column_spacing(8)
        .row_spacing(8)
        .build();
    for (i, tile) in tiles.into_iter().enumerate() {
        let (column, row) = (i % COLUMNS, i / COLUMNS);
        grid.attach(&widget(&tile), column as i32, row as i32, 1, 1);
    }
    let group = adw::PreferencesGroup::builder()
        .title(gettext("Overview"))
        .build();
    group.add(&grid);
    group
}

fn widget(tile: &Tile) -> gtk::Box {
    let label = |text: &str, classes: Vec<&str>| {
        gtk::Label::builder()
            .label(text)
            .css_classes(classes)
            .xalign(0.0)
            .build()
    };
    let numbers = adw::WrapBox::builder().child_spacing(6).build();
    numbers.append(&label(&tile.value, vec!["title-3", "numeric"]));
    if let Some(change) = &tile.change {
        let class = if change.is_growth { "success" } else { "error" };
        let change = label(&change.text, vec!["caption", "numeric", class]);
        change.set_valign(gtk::Align::Center);
        numbers.append(&change);
    }
    let title = label(&tile.title, vec!["caption", "dim-label"]);
    title.set_wrap(true);
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(2)
        .css_classes(["card", "statistics-tile"])
        .build();
    content.append(&numbers);
    content.append(&title);
    content
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(value: f64, previous_value: f64) -> StatisticalValue {
        StatisticalValue {
            value,
            previous_value,
            growth_rate_percentage: 0.0,
        }
    }

    #[test]
    fn a_change_has_its_sign_and_share() {
        let text = |now, before| Change::of(&value(now, before)).map(|it| it.text);
        assert_eq!(text(110.0, 100.0).unwrap(), "+10 (10.00%)");
        assert_eq!(text(90.0, 120.0).unwrap(), "−30 (25.00%)");
        assert_eq!(text(5.0, 0.0).unwrap(), "+5");
        assert_eq!(text(5.0, 5.0), None);
    }

    #[test]
    fn zeros_have_no_tile() {
        assert_eq!(Tile::of(String::new(), &value(0.0, 3.0)), None);
        assert_eq!(Tile::percent(String::new(), 0.0), None);
    }
}
