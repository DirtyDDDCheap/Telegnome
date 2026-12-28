//! Draws graphs with cairo.

use relm4::gtk::cairo;

use super::graph::{Color, Graph, Kind};
use super::scale::{Axis, Window};

const DOT: f64 = 4.0;

/// Where a graph is drawn and which part of it.
pub struct Scene<'a> {
    pub graph: &'a Graph,
    pub is_shown: &'a [bool],
    pub window: Window,
    pub axes: &'a [Axis],
    pub width: f64,
    pub top: f64,
    pub height: f64,
    pub line_width: f64,
}

impl Scene<'_> {
    pub fn x_of(&self, moment: i64) -> f64 {
        let share = self.graph.share_of(moment);
        (share - self.window.start) / self.window.length() * self.width
    }

    pub fn y_of(&self, share: f64) -> f64 {
        self.top + self.height * (1.0 - share)
    }

    /// Where the value of a series is drawn, 0 to 1. Bars and shares lie on each other.
    pub fn level(&self, series: usize, index: usize) -> f64 {
        let value = self.graph.series[series].values[index];
        match self.graph.kind {
            Kind::Lines | Kind::Pair | Kind::Hours => self.axes[series].share(value),
            Kind::Bars | Kind::Shares => self.level_below(series + 1, index),
        }
    }

    /// The height of the series before this one, on each other.
    fn level_below(&self, series: usize, index: usize) -> f64 {
        let below: f64 = self
            .graph
            .shown(self.is_shown)
            .take_while(|&(i, _)| i < series)
            .map(|(_, it)| it.values[index])
            .sum();
        if self.graph.kind == Kind::Shares {
            let total = self.graph.total(index, self.is_shown);
            return if total > 0.0 { below / total } else { 0.0 };
        }
        self.axes[0].share(below)
    }

    pub fn paint(&self, cr: &cairo::Context) {
        for (i, series) in self.graph.shown(self.is_shown) {
            set_color(cr, series.color, 1.0);
            match self.graph.kind {
                Kind::Lines => self.line(cr, i),
                Kind::Pair | Kind::Hours => self.steps(cr, i),
                Kind::Bars => self.bars(cr, i),
                Kind::Shares => self.area(cr, i),
            }
        }
    }

    fn visible(&self) -> std::ops::RangeInclusive<usize> {
        self.graph.visible(self.window)
    }

    fn stroke(&self, cr: &cairo::Context) {
        cr.set_line_width(self.line_width);
        cr.set_line_join(cairo::LineJoin::Round);
        let _ = cr.stroke();
    }

    fn line(&self, cr: &cairo::Context, series: usize) {
        for i in self.visible() {
            let x = self.x_of(self.graph.moments[i]);
            cr.line_to(x, self.y_of(self.level(series, i)));
        }
        self.stroke(cr);
    }

    fn steps(&self, cr: &cairo::Context, series: usize) {
        let width = self.graph.width_of_value();
        for i in self.visible() {
            let (moment, y) = (self.graph.moments[i], self.y_of(self.level(series, i)));
            cr.line_to(self.x_of(moment), y);
            cr.line_to(self.x_of(moment + width), y);
        }
        self.stroke(cr);
    }

    fn bars(&self, cr: &cairo::Context, series: usize) {
        for i in self.visible() {
            let moment = self.graph.moments[i];
            let left = self.x_of(moment);
            let right = self.x_of(moment + self.graph.width_of_value());
            let (low, high) = (
                self.y_of(self.level_below(series, i)),
                self.y_of(self.level(series, i)),
            );
            cr.rectangle(left, high, right - left, low - high);
        }
        // Bars side by side would show the background between them otherwise.
        cr.set_antialias(cairo::Antialias::None);
        let _ = cr.fill();
        cr.set_antialias(cairo::Antialias::Default);
    }

    fn area(&self, cr: &cairo::Context, series: usize) {
        let point = |i: usize, level: f64| (self.x_of(self.graph.moments[i]), self.y_of(level));
        for i in self.visible() {
            let (x, y) = point(i, self.level(series, i));
            cr.line_to(x, y);
        }
        for i in self.visible().rev() {
            let (x, y) = point(i, self.level_below(series, i));
            cr.line_to(x, y);
        }
        cr.close_path();
        let _ = cr.fill();
    }

    /// What the pointer is on: a line with dots, or the only bright bar.
    pub fn mark(&self, cr: &cairo::Context, index: usize, ink: Color) {
        let width = self.graph.width_of_value();
        let left = self.x_of(self.graph.moments[index]);
        if self.graph.kind == Kind::Bars {
            let right = self.x_of(self.graph.moments[index] + width);
            cr.set_operator(cairo::Operator::DestOut);
            cr.set_source_rgba(0.0, 0.0, 0.0, 0.5);
            cr.rectangle(0.0, self.top, left, self.height);
            cr.rectangle(right, self.top, (self.width - right).max(0.0), self.height);
            let _ = cr.fill();
            cr.set_operator(cairo::Operator::Over);
            return;
        }

        let x = left + (self.x_of(self.graph.moments[index] + width) - left) / 2.0;
        set_color(cr, ink, 0.3);
        cr.set_line_width(1.0);
        cr.move_to(x.round() + 0.5, self.top);
        cr.line_to(x.round() + 0.5, self.top + self.height);
        let _ = cr.stroke();
        if self.graph.kind == Kind::Shares {
            return;
        }
        for (i, series) in self.graph.shown(self.is_shown) {
            cr.arc(
                x,
                self.y_of(self.level(i, index)),
                DOT,
                0.0,
                std::f64::consts::TAU,
            );
            // The card shows through the dot.
            cr.set_operator(cairo::Operator::Clear);
            let _ = cr.fill_preserve();
            cr.set_operator(cairo::Operator::Over);
            set_color(cr, series.color, 1.0);
            cr.set_line_width(2.0);
            let _ = cr.stroke();
        }
    }
}

pub fn set_color(cr: &cairo::Context, color: Color, alpha: f64) {
    cr.set_source_rgba(color.red, color.green, color.blue, alpha);
}
