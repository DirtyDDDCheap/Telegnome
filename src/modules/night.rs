//! Whether it is time for the dark theme.

use relm4::gtk::glib;

use crate::modules::preferences::{AutoNight, Preferences};

const DAY: i32 = 24 * 60;
/// The sun's upper edge touches the horizon, bent by the air.
const HORIZON: f64 = -0.833;
/// The earth turns by a degree in this many minutes.
const MINUTES_PER_DEGREE: f64 = 4.0;

pub fn is_night(preferences: &Preferences) -> bool {
    let Ok(now) = glib::DateTime::now_local() else {
        return false;
    };
    let hours = match preferences.auto_night {
        AutoNight::Off => return false,
        AutoNight::Hours => (preferences.night_from, preferences.night_to),
        AutoNight::Sun => match preferences.place.map(|place| sun(place, &now)) {
            Some(Sun::Sets { at, rises }) => (at, rises),
            Some(Sun::StaysDown) => return true,
            Some(Sun::StaysUp) | None => return false,
        },
    };
    is_within(now.hour() * 60 + now.minute(), hours)
}

/// The hours may go over midnight.
fn is_within(minute: i32, (from, to): (i32, i32)) -> bool {
    if from <= to {
        (from..to).contains(&minute)
    } else {
        minute >= from || minute < to
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sun {
    /// In minutes after midnight, on the clock of this computer.
    Sets {
        at: i32,
        rises: i32,
    },
    StaysUp,
    StaysDown,
}

/// Of one day at a latitude and longitude, right to a few minutes.
pub fn sun(place: (f64, f64), day: &glib::DateTime) -> Sun {
    let offset = (day.utc_offset().as_seconds() / 60) as i32;
    match sun_utc(place, day.day_of_year()) {
        Sun::Sets { at, rises } => Sun::Sets {
            at: (at + offset).rem_euclid(DAY),
            rises: (rises + offset).rem_euclid(DAY),
        },
        other => other,
    }
}

fn sun_utc((latitude, longitude): (f64, f64), day_of_year: i32) -> Sun {
    let turn = |days: f64| days / 365.0 * std::f64::consts::TAU;
    let day = f64::from(day_of_year);
    let tilt = (-23.44_f64).to_radians() * turn(day + 10.0).cos();
    // A sundial runs ahead of the clock or behind it by this much.
    let around = turn(day - 81.0);
    let ahead = 9.87 * (2.0 * around).sin() - 7.53 * around.cos() - 1.5 * around.sin();
    let noon = f64::from(DAY / 2) - longitude * MINUTES_PER_DEGREE - ahead;

    let latitude = latitude.to_radians();
    let height = HORIZON.to_radians().sin() - latitude.sin() * tilt.sin();
    let half_day = height / (latitude.cos() * tilt.cos());
    if half_day >= 1.0 {
        return Sun::StaysDown;
    }
    if half_day <= -1.0 {
        return Sun::StaysUp;
    }
    let half_day = half_day.acos().to_degrees() * MINUTES_PER_DEGREE;
    let minute = |at: f64| (at.round() as i32).rem_euclid(DAY);
    Sun::Sets {
        at: minute(noon + half_day),
        rises: minute(noon - half_day),
    }
}

#[cfg(test)]
mod tests {
    use super::{Sun, is_within, sun_utc};

    #[test]
    fn a_night_goes_over_midnight() {
        let night = (22 * 60, 8 * 60);
        assert!(is_within(23 * 60, night) && is_within(0, night) && is_within(479, night));
        assert!(!is_within(480, night) && !is_within(12 * 60, night));
        assert!(is_within(60, (0, 120)) && !is_within(120, (0, 120)));
    }

    fn assert_sun(place: (f64, f64), day: i32, expected: (i32, i32)) {
        let Sun::Sets { at, rises } = sun_utc(place, day) else {
            panic!("the sun sets there");
        };
        let is_near = |a: i32, b: i32| (a - b).abs() <= 5;
        assert!(
            is_near(at, expected.0) && is_near(rises, expected.1),
            "sets {at}, rises {rises}"
        );
    }

    #[test]
    fn the_sun_sets_when_the_almanac_says() {
        // London at the solstices: 15:53 and 08:04; 20:21 and 03:43 UTC.
        let london = (51.5, -0.13);
        assert_sun(london, 355, (15 * 60 + 53, 8 * 60 + 4));
        assert_sun(london, 172, (20 * 60 + 21, 3 * 60 + 43));
    }

    #[test]
    fn far_north_it_may_not_set_at_all() {
        let tromso = (69.6, 18.9);
        assert_eq!(sun_utc(tromso, 172), Sun::StaysUp);
        assert_eq!(sun_utc(tromso, 355), Sun::StaysDown);
    }
}
