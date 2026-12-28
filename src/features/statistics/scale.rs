//! The part of a graph that shows, and the numbers beside it.

/// How many lines divide a graph.
pub const LINES: usize = 5;
/// The smallest part that can be shown.
const LEAST: f64 = 0.05;

/// From where to where of the whole graph, 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    pub start: f64,
    pub end: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    Start,
    End,
    Whole,
}

impl Window {
    pub const WHOLE: Self = Self {
        start: 0.0,
        end: 1.0,
    };

    pub fn length(self) -> f64 {
        self.end - self.start
    }

    pub fn dragged(self, grip: Grip, by: f64) -> Self {
        match grip {
            Grip::Start => Self {
                start: (self.start + by).clamp(0.0, (self.end - LEAST).max(0.0)),
                ..self
            },
            Grip::End => Self {
                end: (self.end + by).clamp((self.start + LEAST).min(1.0), 1.0),
                ..self
            },
            Grip::Whole => {
                let by = by.clamp(-self.start, 1.0 - self.end);
                Self {
                    start: self.start + by,
                    end: self.end + by,
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Axis {
    pub low: f64,
    pub step: f64,
}

impl Axis {
    pub const PERCENT: Self = Self {
        low: 0.0,
        step: 20.0,
    };

    /// Round numbers around the values, whole ones: everything here is counted.
    pub fn around(low: f64, high: f64) -> Self {
        let mut step = round_up((high - low) / LINES as f64);
        loop {
            let axis = Self {
                low: (low / step).floor() * step,
                step,
            };
            if axis.high() >= high {
                return axis;
            }
            step = round_up(step * 1.1);
        }
    }

    pub fn high(self) -> f64 {
        self.low + self.step * LINES as f64
    }

    /// How high a value is, 0 to 1.
    pub fn share(self, value: f64) -> f64 {
        (value - self.low) / (self.high() - self.low)
    }

    /// "800", "1.5K", "132.5K": exact, so that no two lines have the same number.
    pub fn label(self, mark: f64) -> String {
        let (unit, suffix) = match mark {
            ..1_000.0 => return mark.to_string(),
            1_000.0..1_000_000.0 => (1_000.0, "K"),
            _ => (1_000_000.0, "M"),
        };
        let digits = (0..3)
            .find(|&digits| {
                let shown = |number: f64| (number / unit * 10_f64.powi(digits)).fract();
                shown(self.step) < 1e-6 && shown(self.low) < 1e-6
            })
            .unwrap_or(3);
        format!("{:.*}{suffix}", digits as usize, mark / unit)
    }

    pub fn marks(self) -> impl Iterator<Item = f64> {
        (0..LINES).map(move |i| self.low + self.step * i as f64)
    }
}

/// The next number that is easy to count in.
fn round_up(number: f64) -> f64 {
    if number <= 1.0 {
        return 1.0;
    }
    let unit = 10_f64.powf(number.log10().floor());
    [1.0, 1.5, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0]
        .into_iter()
        .map(|part| part * unit)
        .find(|&round| round >= number * 0.999 && round.fract() == 0.0)
        .unwrap_or(10.0 * unit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axes_have_round_numbers() {
        let axis = Axis::around(1234.0, 1871.0);
        assert_eq!((axis.low, axis.step), (1200.0, 150.0));
        assert_eq!(Axis::around(0.0, 3.0).step, 1.0);
        assert_eq!(Axis::around(7.0, 7.0).low, 7.0);
    }

    #[test]
    fn lines_have_different_numbers() {
        let labels = |axis: Axis| axis.marks().map(|it| axis.label(it)).collect::<Vec<_>>();
        let by_hundreds = Axis {
            low: 132_000.0,
            step: 500.0,
        };
        assert_eq!(labels(by_hundreds)[..3], ["132.0K", "132.5K", "133.0K"]);
        let small = Axis {
            low: 800.0,
            step: 150.0,
        };
        assert_eq!(labels(small)[..3], ["800", "950", "1.10K"]);
        let round = Axis {
            low: 0.0,
            step: 2_000_000.0,
        };
        assert_eq!(labels(round)[1], "2M");
    }

    #[test]
    fn axes_hold_all_values() {
        for (low, high) in [(0.0, 1.0), (3.0, 104.0), (99.0, 101.0), (0.0, 5_000_001.0)] {
            let axis = Axis::around(low, high);
            assert!(axis.low <= low && axis.high() >= high, "{axis:?}");
        }
    }

    #[test]
    fn windows_stay_inside_the_graph() {
        let window = Window {
            start: 0.5,
            end: 0.9,
        };
        let right = window.dragged(Grip::Whole, 0.4);
        assert!((right.length() - 0.4).abs() < 1e-9 && right.end <= 1.0 + 1e-9);
        assert_eq!(window.dragged(Grip::Start, -2.0).start, 0.0);
        assert!(window.dragged(Grip::Start, 2.0).start < window.end);
        assert!(window.dragged(Grip::End, -2.0).end > window.start);
    }
}
