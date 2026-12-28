use std::sync::atomic::{AtomicBool, Ordering};

use gettextrs::{gettext, ngettext, pgettext};
use relm4::gtk::glib;

/// The desktop's clock has 12 hours.
static HAS_12_HOURS: AtomicBool = AtomicBool::new(false);

pub fn use_12_hours(has_12_hours: bool) {
    HAS_12_HOURS.store(has_12_hours, Ordering::Relaxed);
}

pub fn has_12_hours() -> bool {
    HAS_12_HOURS.load(Ordering::Relaxed)
}

/// "1 member", "1,234 members".
pub fn members(count: i32) -> String {
    counted(
        ngettext("{count} member", "{count} members", plural_count(count)),
        count,
    )
}

/// "1 subscriber", "1,234 subscribers".
pub fn subscribers(count: i32) -> String {
    counted(
        ngettext(
            "{count} subscriber",
            "{count} subscribers",
            plural_count(count),
        ),
        count,
    )
}

/// "1 view", "1,234 views".
pub fn views(count: i32) -> String {
    counted(
        ngettext("{count} view", "{count} views", plural_count(count)),
        count,
    )
}

/// "1 play", "1,234 plays", of a voice or video message.
pub fn plays(count: i32) -> String {
    counted(
        ngettext("{count} play", "{count} plays", plural_count(count)),
        count,
    )
}

/// "1 reaction", "1,234 reactions".
pub fn reactions(count: i32) -> String {
    counted(
        ngettext("{count} reaction", "{count} reactions", plural_count(count)),
        count,
    )
}

/// "1 share", "1,234 shares".
pub fn shares(count: i32) -> String {
    counted(
        ngettext("{count} share", "{count} shares", plural_count(count)),
        count,
    )
}

/// "1 comment", "1,234 comments".
pub fn comments(count: i32) -> String {
    counted(
        ngettext("{count} comment", "{count} comments", plural_count(count)),
        count,
    )
}

pub fn messages(count: i32) -> String {
    counted(
        ngettext("{count} message", "{count} messages", plural_count(count)),
        count,
    )
}

/// "987", "1.2K", "34K", "5.6M". Rounded down, like the official apps.
pub fn short_count(count: i32) -> String {
    let (unit, suffix) = match count {
        ..1_000 => return count.to_string(),
        1_000..1_000_000 => (1_000, "K"),
        _ => (1_000_000, "M"),
    };
    let (whole, tenth) = (count / unit, count % unit * 10 / unit);
    if whole < 100 && tenth > 0 {
        format!("{whole}.{tenth}{suffix}")
    } else {
        format!("{whole}{suffix}")
    }
}

fn plural_count(count: i32) -> u32 {
    u32::try_from(count).unwrap_or_default()
}

/// Fills `{count}` with the digits grouped by thousands.
fn counted(template: String, count: i32) -> String {
    template.replace("{count}", &grouped(count))
}

/// "1,234".
pub fn grouped(count: i32) -> String {
    let digits = count.to_string();
    let mut grouped = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

/// Day separator text: "Today", "Yesterday", "12 Nov", "12 Nov 2024".
pub fn format_day(unix_time: i32) -> String {
    let Ok(date) = glib::DateTime::from_unix_local(unix_time.into()) else {
        return String::new();
    };
    let Ok(now) = glib::DateTime::now_local() else {
        return String::new();
    };
    let yesterday = now.add_days(-1).map(|d| d.ymd()).ok();

    if date.ymd() == now.ymd() {
        return gettext("Today");
    }
    if Some(date.ymd()) == yesterday {
        return gettext("Yesterday");
    }

    let day = short_day_month(&date);
    if date.year() == now.year() {
        day
    } else {
        format!("{day} {}", date.year())
    }
}

/// "12 Nov 2024".
pub fn full_date(unix_time: i32) -> String {
    glib::DateTime::from_unix_local(unix_time.into())
        .map(|date| format!("{} {}", short_day_month(&date), date.year()))
        .unwrap_or_default()
}

pub fn is_today(unix_time: i32) -> bool {
    let day = glib::DateTime::from_unix_local(unix_time.into()).map(|date| date.ymd());
    let today = glib::DateTime::now_local().map(|now| now.ymd());
    matches!((day, today), (Ok(day), Ok(today)) if day == today)
}

/// "14:05" today, "Fri" within the last six days, "12 Nov" before that.
pub fn format_date(unix_time: i32) -> String {
    let Ok(date) = glib::DateTime::from_unix_local(unix_time.into()) else {
        return String::new();
    };
    let Ok(now) = glib::DateTime::now_local() else {
        return String::new();
    };
    if date.ymd() == now.ymd() {
        return clock(&date);
    }

    let days_ago = (now.to_unix() - date.to_unix()) / SECONDS_PER_DAY;
    if (1..WEEK_DAYS).contains(&days_ago) {
        return weekday_abbreviation(date.day_of_week());
    }
    short_day_month(&date)
}

/// "12 Nov" as Telegram's statistics count days.
pub fn utc_day(unix_time: i64) -> String {
    glib::DateTime::from_unix_utc(unix_time)
        .map(|date| short_day_month(&date))
        .unwrap_or_default()
}

pub fn utc_time(unix_time: i64) -> String {
    glib::DateTime::from_unix_utc(unix_time)
        .map(|date| clock(&date))
        .unwrap_or_default()
}

/// "14:05", whatever the day: message bubbles show the day in separators.
pub fn format_time(unix_time: i32) -> String {
    glib::DateTime::from_unix_local(unix_time.into())
        .map(|date| clock(&date))
        .unwrap_or_default()
}

/// Minutes after midnight as a time of the day.
pub fn clock_time(minutes: i32) -> String {
    clock_text(minutes / 60, minutes % 60, has_12_hours())
}

fn clock(date: &glib::DateTime) -> String {
    clock_text(date.hour(), date.minute(), has_12_hours())
}

/// "14:05" or "2:05 PM". Telegram's own apps don't translate AM and PM either.
fn clock_text(hour: i32, minute: i32, has_12_hours: bool) -> String {
    if !has_12_hours {
        return format!("{hour:02}:{minute:02}");
    }
    let (hour, is_pm) = to_12_hours(hour);
    format!("{hour}:{minute:02} {}", if is_pm { "PM" } else { "AM" })
}

/// The hour on a clock face, and whether it is after noon.
pub fn to_12_hours(hour: i32) -> (i32, bool) {
    let on_face = hour % 12;
    (if on_face == 0 { 12 } else { on_face }, hour >= 12)
}

pub fn from_12_hours(on_face: i32, is_pm: bool) -> i32 {
    on_face % 12 + if is_pm { 12 } else { 0 }
}

/// "at 14:05" for today, "12 Nov" for older dates.
pub fn format_last_seen(unix_time: i32) -> String {
    let Ok(date) = glib::DateTime::from_unix_local(unix_time.into()) else {
        return String::new();
    };
    let Ok(now) = glib::DateTime::now_local() else {
        return String::new();
    };
    if date.ymd() == now.ymd() {
        return gettext("at {time}").replace("{time}", &clock(&date));
    }
    short_day_month(&date)
}

const SECONDS_PER_DAY: i64 = 24 * 60 * 60;
const WEEK_DAYS: i64 = 7;

/// "12 Nov": the day and the abbreviated month from the catalog, not the C locale.
fn short_day_month(date: &glib::DateTime) -> String {
    format!(
        "{} {}",
        date.day_of_month(),
        month_abbreviation(date.month())
    )
}

/// Translated like the rest of the interface, so Ukrainian shows "лис", not "Nov".
fn month_abbreviation(month: i32) -> String {
    match month {
        1 => gettext("Jan"),
        2 => gettext("Feb"),
        3 => gettext("Mar"),
        4 => gettext("Apr"),
        5 => gettext("May"),
        6 => gettext("Jun"),
        7 => gettext("Jul"),
        8 => gettext("Aug"),
        9 => gettext("Sep"),
        10 => gettext("Oct"),
        11 => gettext("Nov"),
        12 => gettext("Dec"),
        _ => String::new(),
    }
}

pub fn month_name(month: i32) -> String {
    match month {
        1 => gettext("January"),
        2 => gettext("February"),
        3 => gettext("March"),
        4 => gettext("April"),
        // The abbreviation of May is the same word.
        5 => pgettext("full month name", "May"),
        6 => gettext("June"),
        7 => gettext("July"),
        8 => gettext("August"),
        9 => gettext("September"),
        10 => gettext("October"),
        11 => gettext("November"),
        12 => gettext("December"),
        _ => String::new(),
    }
}

/// `day_of_week` counts from Monday as 1.
pub fn weekday_abbreviation(day_of_week: i32) -> String {
    match day_of_week {
        1 => gettext("Mon"),
        2 => gettext("Tue"),
        3 => gettext("Wed"),
        4 => gettext("Thu"),
        5 => gettext("Fri"),
        6 => gettext("Sat"),
        7 => gettext("Sun"),
        _ => String::new(),
    }
}

/// How long messages stay: "1 day", "1 week", "1 month". Timers count in whole days.
pub fn format_timer(seconds: i32) -> String {
    let (unit, count) = timer_parts(seconds);
    let text = match unit {
        TimerUnit::Day => ngettext("{count} day", "{count} days", count),
        TimerUnit::Week => ngettext("{count} week", "{count} weeks", count),
        TimerUnit::Month => ngettext("{count} month", "{count} months", count),
        TimerUnit::Year => ngettext("{count} year", "{count} years", count),
    };
    text.replace("{count}", &count.to_string())
}

/// The same for a small button: "1d", "1w", "1M".
pub fn format_timer_short(seconds: i32) -> String {
    let (unit, count) = timer_parts(seconds);
    let text = match unit {
        TimerUnit::Day => gettext("{count}d"),
        TimerUnit::Week => gettext("{count}w"),
        TimerUnit::Month => gettext("{count}M"),
        TimerUnit::Year => gettext("{count}y"),
    };
    text.replace("{count}", &count.to_string())
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum TimerUnit {
    Day,
    Week,
    Month,
    Year,
}

/// Apps differ on whether a month has 30 or 31 days.
fn timer_parts(seconds: i32) -> (TimerUnit, u32) {
    let days = (seconds.max(0) as u32).div_ceil(24 * 60 * 60);
    match days {
        365.. => (TimerUnit::Year, days / 365),
        28.. => (TimerUnit::Month, (days / 30).max(1)),
        7.. if days.is_multiple_of(7) => (TimerUnit::Week, days / 7),
        _ => (TimerUnit::Day, days),
    }
}

/// Telegram's currency for its Stars.
pub const STARS: &str = "XTR";

/// `amount` is in the smallest units of the currency: 1250 is "$12.50".
pub fn format_price(amount: i64, currency: &str) -> String {
    if currency == STARS {
        return ngettext(
            "{count} Star",
            "{count} Stars",
            amount.unsigned_abs() as u32,
        )
        .replace("{count}", &amount.to_string());
    }
    let digits = match currency {
        "CLP" | "ISK" | "JPY" | "KRW" | "PYG" | "UGX" | "VND" => 0,
        "BHD" | "IQD" | "JOD" | "KWD" | "LYD" | "OMR" | "TND" => 3,
        _ => 2,
    };
    let unit = 10_u64.pow(digits);
    let (whole, part) = (amount.unsigned_abs() / unit, amount.unsigned_abs() % unit);
    let sign = if amount < 0 { "-" } else { "" };
    let number = if part == 0 {
        whole.to_string()
    } else {
        format!("{whole}.{part:0width$}", width = digits as usize)
    };
    match currency {
        "USD" => format!("{sign}${number}"),
        "EUR" => format!("{sign}€{number}"),
        "GBP" => format!("{sign}£{number}"),
        "UAH" => format!("{sign}{number}\u{a0}₴"),
        _ => format!("{sign}{number}\u{a0}{currency}"),
    }
}

/// "0:05", "1:05", "1:02:03".
pub fn format_duration(seconds: i32) -> String {
    let seconds = seconds.max(0);
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);

    if hours > 0 {
        return format!("{hours}:{minutes:02}:{seconds:02}");
    }
    format!("{minutes}:{seconds:02}")
}

/// "512 B", "1.5 KB", "3.2 MB".
pub fn format_distance(meters: f64) -> String {
    if meters < 1000.0 {
        gettext("{count} m").replace("{count}", &format!("{:.0}", meters.max(1.0)))
    } else {
        gettext("{count} km").replace("{count}", &format!("{:.1}", meters / 1000.0))
    }
}

pub fn format_file_size(bytes: i64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];

    let mut value = bytes.max(0) as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }

    if unit == 0 {
        return format!("{} {}", value as i64, UNITS[0]);
    }
    format!("{value:.1} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timers_read_in_their_largest_unit() {
        let day = 24 * 60 * 60;
        for (days, parts) in [
            (1, (TimerUnit::Day, 1)),
            (7, (TimerUnit::Week, 1)),
            (10, (TimerUnit::Day, 10)),
            (30, (TimerUnit::Month, 1)),
            (31, (TimerUnit::Month, 1)),
            (62, (TimerUnit::Month, 2)),
            (365, (TimerUnit::Year, 1)),
        ] {
            assert_eq!(timer_parts(days * day), parts);
        }
    }

    #[test]
    fn prices_have_the_digits_of_their_currency() {
        for (amount, currency, text) in [
            (1250, "USD", "$12.50"),
            (900, "EUR", "€9"),
            (-505, "GBP", "-£5.05"),
            (1250, "JPY", "1250\u{a0}JPY"),
            (1250, "KWD", "1.250\u{a0}KWD"),
            (9900, "UAH", "99\u{a0}₴"),
            (50, STARS, "50 Stars"),
        ] {
            assert_eq!(format_price(amount, currency), text);
        }
    }

    #[test]
    fn a_clock_with_12_hours_has_two_twelves() {
        let times = [(0, 5), (9, 30), (12, 0), (23, 59)];
        assert_eq!(
            times.map(|(hour, minute)| clock_text(hour, minute, true)),
            ["12:05 AM", "9:30 AM", "12:00 PM", "11:59 PM"]
        );
        assert_eq!(clock_text(9, 5, false), "09:05");
        for hour in 0..24 {
            let (on_face, is_pm) = to_12_hours(hour);
            assert_eq!(from_12_hours(on_face, is_pm), hour);
        }
    }

    #[test]
    fn counts_get_shorter() {
        let counts = [0, 999, 1_000, 1_250, 34_000, 99_990, 123_456, 5_670_000];
        assert_eq!(
            counts.map(short_count),
            ["0", "999", "1K", "1.2K", "34K", "99.9K", "123K", "5.6M"]
        );
    }
}
