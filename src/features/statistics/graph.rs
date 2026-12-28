//! A graph as Telegram sends it: columns of numbers with names and colors.

use std::ops::RangeInclusive;

use serde_json::Value;

use super::scale::{Axis, Window};
use crate::libs::emoji;

const HOUR: i64 = 3_600_000;
pub const DAY: i64 = 24 * HOUR;
/// Telegram for macOS starts with the last days of a long graph.
const FIRST_SHOWN: i64 = 60 * DAY;

/// How Telegram for macOS draws a graph, whatever the graph itself asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Lines,
    /// Two lines of steps, each with a scale of its own.
    Pair,
    /// Steps over the hours of a day.
    Hours,
    /// Stacked bars.
    Bars,
    /// Parts of a whole.
    Shares,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub red: f64,
    pub green: f64,
    pub blue: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    pub name: String,
    pub color: Color,
    pub values: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Graph {
    pub kind: Kind,
    /// Milliseconds since 1970, in UTC; since midnight for the hours of a day.
    pub moments: Vec<i64>,
    pub series: Vec<Series>,
}

/// Graphs of reactions have emoji for names.
fn shown_name(name: &str) -> String {
    if name.chars().any(char::is_alphanumeric) {
        name.to_owned()
    } else {
        emoji::as_picture(name)
    }
}

impl Graph {
    /// `None` for a graph without anything to draw.
    pub fn parse(json: &str, kind: Kind) -> Option<Self> {
        let json: Value = serde_json::from_str(json).ok()?;
        let text = |part: &str, id: &str| json[part][id].as_str().unwrap_or_default();
        let mut moments = Vec::new();
        let mut series = Vec::new();
        for column in json["columns"].as_array()? {
            let (id, values) = column.as_array()?.split_first()?;
            let id = id.as_str()?;
            if text("types", id) == "x" || id == "x" {
                moments = values.iter().filter_map(Value::as_i64).collect();
            } else {
                series.push(Series {
                    name: shown_name(text("names", id)),
                    color: Color::parse(text("colors", id)).unwrap_or(Color::GREY),
                    values: values.iter().map(|it| it.as_f64().unwrap_or(0.0)).collect(),
                });
            }
        }
        let is_whole = series.iter().all(|it| it.values.len() == moments.len());
        if moments.is_empty() || series.is_empty() || !is_whole || !moments.is_sorted() {
            return None;
        }
        // Telegram writes the hours of a day as 0 to 23.
        if kind == Kind::Hours && moments.last().is_some_and(|&last| last < 48) {
            moments.iter_mut().for_each(|hour| *hour *= HOUR);
        }
        Some(Self {
            kind,
            moments,
            series,
        })
    }

    /// The time from one value to the next.
    pub fn interval(&self) -> i64 {
        match self.moments[..] {
            [first, second, ..] => second - first,
            _ => DAY,
        }
    }

    pub fn is_by_day(&self) -> bool {
        self.interval() >= DAY
    }

    /// Bars and steps are as wide as the time they stand for; lines go from point to point.
    pub fn width_of_value(&self) -> i64 {
        match self.kind {
            Kind::Lines | Kind::Shares => 0,
            Kind::Pair | Kind::Hours | Kind::Bars => self.interval(),
        }
    }

    pub fn start(&self) -> i64 {
        self.moments[0]
    }

    pub fn span(&self) -> i64 {
        let last = self.moments[self.moments.len() - 1];
        (last - self.start() + self.width_of_value()).max(1)
    }

    pub fn first_window(&self) -> Window {
        Window {
            start: (1.0 - FIRST_SHOWN as f64 / self.span() as f64).max(0.0),
            end: 1.0,
        }
    }

    /// Where a moment is in the whole graph, from 0 to 1.
    pub fn share_of(&self, moment: i64) -> f64 {
        (moment - self.start()) as f64 / self.span() as f64
    }

    /// The values that show at least partly in the window.
    pub fn visible(&self, window: Window) -> RangeInclusive<usize> {
        let last = self.moments.len() - 1;
        let first = self
            .moments
            .partition_point(|&it| self.share_of(it) <= window.start)
            .saturating_sub(1);
        let end = self
            .moments
            .partition_point(|&it| self.share_of(it) < window.end);
        first..=end.clamp(first, last)
    }

    /// The value under a point of the whole graph.
    pub fn index_at(&self, share: f64) -> usize {
        let width = self.width_of_value();
        let last = self.moments.len() - 1;
        if width > 0 {
            let after = self
                .moments
                .partition_point(|&it| self.share_of(it) <= share);
            return after.saturating_sub(1).min(last);
        }
        (0..=last)
            .min_by(|&a, &b| {
                let distance = |i: usize| (self.share_of(self.moments[i]) - share).abs();
                distance(a).total_cmp(&distance(b))
            })
            .unwrap_or_default()
    }

    pub fn total(&self, index: usize, is_shown: &[bool]) -> f64 {
        self.shown(is_shown).map(|(_, it)| it.values[index]).sum()
    }

    pub fn shown<'a>(&'a self, is_shown: &'a [bool]) -> impl Iterator<Item = (usize, &'a Series)> {
        self.series
            .iter()
            .enumerate()
            .filter(|&(i, _)| is_shown.get(i).copied().unwrap_or(true))
    }

    /// The scale of each series for what the window shows.
    pub fn axes(&self, window: Window, is_shown: &[bool]) -> Vec<Axis> {
        let visible = self.visible(window);
        let around = |values: &mut dyn Iterator<Item = f64>| {
            let (low, high) = values.fold((f64::MAX, f64::MIN), |(low, high), value| {
                (low.min(value), high.max(value))
            });
            if low > high {
                Axis::around(0.0, 1.0)
            } else {
                Axis::around(low, high)
            }
        };
        let axis = match self.kind {
            Kind::Shares => Axis::PERCENT,
            Kind::Bars => {
                let highest = visible.map(|i| self.total(i, is_shown)).fold(0.0, f64::max);
                Axis::around(0.0, highest)
            }
            Kind::Pair => {
                return self
                    .series
                    .iter()
                    .map(|it| around(&mut it.values[visible.clone()].iter().copied()))
                    .collect();
            }
            Kind::Lines | Kind::Hours => around(
                &mut self
                    .shown(is_shown)
                    .flat_map(|(_, it)| it.values[visible.clone()].iter().copied()),
            ),
        };
        vec![axis; self.series.len()]
    }
}

impl Color {
    const GREY: Self = Self {
        red: 0.5,
        green: 0.5,
        blue: 0.5,
    };

    /// "#3497ED", also with a name before it: "BLUE#3497ED".
    fn parse(text: &str) -> Option<Self> {
        let (_, digits) = text.split_once('#')?;
        let number = u32::from_str_radix(digits, 16).ok()?;
        let part = |shift: u32| f64::from(number >> shift & 0xff) / 255.0;
        (digits.len() == 6).then(|| Self {
            red: part(16),
            green: part(8),
            blue: part(0),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const JSON: &str = r##"{"columns":[["x",0,86400000,172800000,259200000],
        ["y0",10,20,30,40],["y1",1,2,3,1]],
        "types":{"x":"x","y0":"line","y1":"line"},"names":{"y0":"Joined","y1":"Left"},
        "colors":{"y0":"GREEN#33CC00","y1":"#ff0000"}}"##;

    #[test]
    fn reads_columns_names_and_colors() {
        let graph = Graph::parse(JSON, Kind::Lines).unwrap();
        assert_eq!(graph.moments, [0, DAY, 2 * DAY, 3 * DAY]);
        assert_eq!(graph.series[0].name, "Joined");
        assert_eq!(graph.series[0].color.green, 0.8);
        assert_eq!(graph.series[1].color.red, 1.0);
        assert_eq!(graph.series[1].values, [1.0, 2.0, 3.0, 1.0]);
    }

    #[test]
    fn refuses_what_cannot_be_drawn() {
        assert_eq!(Graph::parse("", Kind::Lines), None);
        assert_eq!(Graph::parse(r#"{"columns":[["x"]]}"#, Kind::Lines), None);
        let uneven = r#"{"columns":[["x",1,2],["y0",1]]}"#;
        assert_eq!(Graph::parse(uneven, Kind::Lines), None);
    }

    #[test]
    fn hours_become_times_of_a_day() {
        let json = r#"{"columns":[["x",0,1,2],["y0",5,6,7]],"types":{"x":"x"}}"#;
        let graph = Graph::parse(json, Kind::Hours).unwrap();
        assert_eq!(graph.moments, [0, HOUR, 2 * HOUR]);
        assert!(!graph.is_by_day());
    }

    #[test]
    fn finds_what_is_under_the_pointer() {
        let lines = Graph::parse(JSON, Kind::Lines).unwrap();
        assert_eq!(lines.index_at(0.0), 0);
        assert_eq!(lines.index_at(0.30), 1);
        assert_eq!(lines.index_at(1.0), 3);
        let bars = Graph::parse(JSON, Kind::Bars).unwrap();
        assert_eq!(bars.index_at(0.24), 0);
        assert_eq!(bars.index_at(0.26), 1);
        assert_eq!(bars.index_at(1.0), 3);
    }

    #[test]
    fn shows_the_values_of_a_window() {
        let lines = Graph::parse(JSON, Kind::Lines).unwrap();
        assert_eq!(lines.visible(Window::WHOLE), 0..=3);
        let window = Window {
            start: 0.4,
            end: 0.6,
        };
        assert_eq!(lines.visible(window), 1..=2);
    }

    #[test]
    fn hidden_series_dont_count() {
        let bars = Graph::parse(JSON, Kind::Bars).unwrap();
        assert_eq!(bars.total(2, &[true, true]), 33.0);
        assert_eq!(bars.total(2, &[false, true]), 3.0);
        assert!(bars.axes(Window::WHOLE, &[false, true])[0].high() < 10.0);
    }
}
