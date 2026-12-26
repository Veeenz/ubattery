//! Numbers, units and times, written the way the language in use writes them.

use jiff::{
    Timestamp, Unit,
    civil::{Date, Weekday},
    tz::{Offset, TimeZone},
};
use rust_i18n::t;

/// "1,234.5", or "1.234,5" where the translation says so.
pub fn number(value: f64, decimals: usize) -> String {
    let text = format!("{:.decimals$}", value.abs());
    let (whole, fraction) = text.split_once('.').unwrap_or((&text, ""));
    let mut out = String::new();
    // No "-0.0" when the value rounds to zero.
    if value < 0. && text.bytes().any(|b| (b'1'..=b'9').contains(&b)) {
        out.push('−');
    }
    for (ix, digit) in whole.chars().enumerate() {
        if ix > 0 && (whole.len() - ix) % 3 == 0 {
            out.push_str(&t!(","));
        }
        out.push(digit);
    }
    if decimals > 0 {
        out.push_str(&t!("."));
        out.push_str(fraction);
    }
    out
}

/// Three significant digits, in the `big` unit or in the `small` one, a thousand times smaller.
fn scaled(value: f64, big: &str, small: &str) -> String {
    let (value, unit) = if value.abs() < 0.9995 {
        (value * 1e3, small)
    } else {
        (value, big)
    };
    let decimals = match value.abs() {
        v if v < 9.995 && unit == big => 2,
        v if v < 99.95 => 1,
        _ => 0,
    };
    format!("{} {unit}", number(value, decimals))
}

/// A part of the whole: 0.265 becomes "26.5%".
pub fn percent(part: f64, decimals: usize) -> String {
    format!("{}%", number(part.max(0.) * 100., decimals))
}

pub fn watts(watts: f64) -> String {
    scaled(watts, "W", "mW")
}

pub fn energy(joules: f64) -> String {
    scaled(joules / 3_600., "Wh", "mWh")
}

pub fn bytes(bytes: f64) -> String {
    let (value, unit) = match bytes {
        b if b >= 999.5e6 => (b / 1e9, "GB"),
        b if b >= 999.5e3 => (b / 1e6, "MB"),
        b => (b / 1e3, "kB"),
    };
    format!(
        "{} {unit}",
        number(value, if value < 9.95 || unit == "GB" { 1 } else { 0 })
    )
}

pub fn duration(secs: f64) -> String {
    let secs = secs.round().max(0.) as u64;
    let (days, hours, minutes) = (secs / 86_400, secs / 3_600 % 24, secs / 60 % 60);
    match (days, hours, minutes) {
        (0, 0, 0) => format!("{secs} s"),
        (0, 0, m) => format!("{m} min"),
        (0, h, 0) => format!("{h} h"),
        (0, h, m) => format!("{h} h {m} min"),
        (d, 0, _) => t!("%{d} d", d = d).into(),
        (d, h, _) => t!("%{d} d %{h} h", d = d, h = h).into(),
    }
}

/// Time of use, always in hours: 96 hours of use are not four days.
pub fn usage(secs: f64) -> String {
    // The slice in progress is never full: 297 seconds are 5 minutes, not 4.
    let secs = if secs < 60. {
        secs
    } else {
        (secs / 60.).round() * 60.
    };
    if secs < 86_400. {
        duration(secs)
    } else {
        format!("{} h", number(secs / 3_600., 0))
    }
}

/// Local time; with the seconds if `seconds`.
pub fn clock(secs: i64, offset: Offset, seconds: bool) -> String {
    let time = offset.to_datetime(Timestamp::from_second(secs).unwrap_or_default());
    let clock = format!("{:02}:{:02}", time.hour(), time.minute());
    if seconds {
        format!("{clock}:{:02}", time.second())
    } else {
        clock
    }
}

/// "Thu 24"
pub fn day(secs: i64, offset: Offset) -> String {
    let date = offset.to_datetime(Timestamp::from_second(secs).unwrap_or_default());
    let day = match date.weekday() {
        Weekday::Monday => t!("Mon"),
        Weekday::Tuesday => t!("Tue"),
        Weekday::Wednesday => t!("Wed"),
        Weekday::Thursday => t!("Thu"),
        Weekday::Friday => t!("Fri"),
        Weekday::Saturday => t!("Sat"),
        Weekday::Sunday => t!("Sun"),
    };
    format!("{day} {}", date.day())
}

/// "Jun 11, 2025"
pub fn date(date: Date) -> String {
    date.strftime(&*t!("%b %-d, %Y")).to_string()
}

/// "yesterday at 21:05"
pub fn moment(secs: i64, now: i64, zone: &TimeZone) -> String {
    // One for each: the clocks may have changed in between.
    let offset = |secs| zone.to_offset(Timestamp::from_second(secs).unwrap_or_default());
    let midnight = |secs: i64| (secs + i64::from(offset(secs).seconds())).div_euclid(86_400);
    let day = match midnight(now) - midnight(secs) {
        0 => t!("today"),
        1 => t!("yesterday"),
        _ => day(secs, offset(secs)).into(),
    };
    let time = clock(secs, offset(secs), false);
    t!("%{day} at %{time}", day = day, time = time).into()
}

/// "1 year and 3 months"
pub fn age(since: Date, now: Date) -> String {
    let span = since.until((Unit::Year, now)).unwrap_or_default();
    let years = match span.get_years() {
        ..=0 => None,
        1 => Some(t!("1 year")),
        n => Some(t!("%{n} years", n = n)),
    };
    let months = match span.get_months() {
        ..=0 => None,
        1 => Some(t!("1 month")),
        n => Some(t!("%{n} months", n = n)),
    };
    match (years, months) {
        (Some(years), Some(months)) => {
            t!("%{years} and %{months}", years = years, months = months)
        }
        (years, months) => years.or(months).unwrap_or_else(|| t!("less than a month")),
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_have_separators_and_units() {
        assert_eq!(number(1_234_567.891, 2), "1,234,567.89");
        assert_eq!(number(-0.04, 1), "0.0");
        assert_eq!(number(-123.4, 0), "−123");
        assert_eq!(
            [0.0004, 0.0457, 0.64, 0.9996, 6.236, 24.96, 151.2].map(watts),
            [
                "0.4 mW", "45.7 mW", "640 mW", "1.00 W", "6.24 W", "25.0 W", "151 W"
            ]
        );
        assert_eq!(
            [3_600., 1_800., 74.5 * 3_600.].map(energy),
            ["1.00 Wh", "500 mWh", "74.5 Wh"]
        );
        assert_eq!(
            [800., 45_600., 3.2e6, 1.26e9].map(bytes),
            ["0.8 kB", "46 kB", "3.2 MB", "1.3 GB"]
        );
        assert_eq!(
            [12., 300., 7_200., 8_040., 273_600.].map(duration),
            ["12 s", "5 min", "2 h", "2 h 14 min", "3 d 4 h"]
        );
        assert_eq!(
            [45., 297., 8_040., 273_600.].map(usage),
            ["45 s", "5 min", "2 h 14 min", "76 h"]
        );
    }

    #[test]
    fn times_are_local() {
        let (noon, rome) = (1_798_113_600, jiff::tz::offset(1));
        assert_eq!(clock(noon + 65, rome, false), "13:01");
        assert_eq!(clock(noon + 65, rome, true), "13:01:05");
        assert_eq!(day(noon, rome), "Thu 24");
        assert_eq!(day(noon + 11 * 3_600, rome), "Fri 25");
        let rome = TimeZone::posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap();
        // Midnight in Rome is 23:00 UTC.
        assert_eq!(
            [-46_800, -46_801, -133_201].map(|ago| moment(noon + ago, noon, &rome)),
            ["today at 00:00", "yesterday at 23:59", "Tue 22 at 23:59"]
        );
        // Noon of the Sundays when summer time starts and ends: that night the offset was another.
        let (march, october) = (1_806_228_000, 1_792_926_000);
        assert_eq!(moment(march - 41_400, march, &rome), "yesterday at 23:30");
        assert_eq!(moment(october - 45_000, october, &rome), "today at 00:30");
    }

    #[test]
    fn ages_count_whole_months() {
        let ages = [(2026, 12, 1), (2026, 10, 11), (2025, 12, 24), (2024, 9, 30)];
        let now = jiff::civil::date(2026, 12, 24);
        assert_eq!(
            ages.map(|(y, m, d)| age(jiff::civil::date(y, m, d), now)),
            [
                "less than a month",
                "2 months",
                "1 year",
                "2 years and 2 months"
            ]
        );
        assert_eq!(date(now), "Dec 24, 2026");
    }
}
