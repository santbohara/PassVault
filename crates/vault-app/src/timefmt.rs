//! Dates and times as shown to the user.
//!
//! Everything is in UTC: the standard library has no way to ask for the local time zone, and adding a
//! library (or `unsafe` code) for it is not worth it when the display is only precise to the day. The
//! dates in the interface say so where it matters (the editor's expiry field).

use std::time::{SystemTime, UNIX_EPOCH};

use vault_core::Timestamp;

const DAY: i64 = 86_400;
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// The current time as Unix seconds. Falls back to 0 if the clock is before 1970.
#[must_use]
pub fn now() -> Timestamp {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(0)
}

/// Days since 1970-01-01 to (year, month 1-12, day 1-31). Howard Hinnant's `civil_from_days`.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// The inverse of [`civil_from_days`].
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `08 Nov 2026`.
#[must_use]
pub fn date(timestamp: Timestamp) -> String {
    let (year, month, day) = civil_from_days(timestamp.div_euclid(DAY));
    let name = usize::try_from(month - 1)
        .ok()
        .and_then(|i| MONTHS.get(i))
        .copied()
        .unwrap_or("???");
    format!("{day:02} {name} {year}")
}

/// `2026-11-08`, the form the expiry field uses.
#[must_use]
pub fn iso_date(timestamp: Timestamp) -> String {
    let (year, month, day) = civil_from_days(timestamp.div_euclid(DAY));
    format!("{year:04}-{month:02}-{day:02}")
}

/// Parses `YYYY-MM-DD` to the **last second of that day** (so an entry "expiring on the 1st" is still
/// usable all day).
///
/// # Errors
/// A message for the user if the text is not a real calendar date between 1970 and 9999.
pub fn parse_date_end_of_day(text: &str) -> Result<Timestamp, String> {
    let bad = || "The expiry date must look like 2027-03-01.".to_owned();
    let mut parts = text.trim().split('-');
    let (Some(y), Some(m), Some(d), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(bad());
    };
    let year: i64 = y.parse().map_err(|_| bad())?;
    let month: i64 = m.parse().map_err(|_| bad())?;
    let day: i64 = d.parse().map_err(|_| bad())?;
    if !(1970..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return Err(bad());
    }
    let days = days_from_civil(year, month, day);
    // Reject 31 February and friends: converting back must give the same date.
    if civil_from_days(days) != (year, month, day) {
        return Err(bad());
    }
    Ok(days * DAY + DAY - 1)
}

/// How an expiry is shown, and how urgent it is: 0 not near, 1 soon (within 30 days), 2 expired.
#[must_use]
pub fn expiry(expires_at: Option<Timestamp>, now: Timestamp) -> (String, i32) {
    let Some(at) = expires_at else {
        return (String::new(), 0);
    };
    if at < now {
        return ("expired".to_owned(), 2);
    }
    let days = (at - now) / DAY;
    match days {
        0 => ("today".to_owned(), 1),
        1 => ("1 day".to_owned(), 1),
        2..=30 => (format!("{days} days"), 1),
        _ => (date(at), 0),
    }
}

/// "just now", "5 minutes ago", "3 weeks ago", ... for the strength line and the status bar.
#[must_use]
pub fn ago(timestamp: Timestamp, now: Timestamp) -> String {
    let seconds = (now - timestamp).max(0);
    let (n, unit) = match seconds {
        0..=59 => return "just now".to_owned(),
        60..=3599 => (seconds / 60, "minute"),
        3600..=86_399 => (seconds / 3600, "hour"),
        86_400..=1_209_599 => (seconds / DAY, "day"),
        1_209_600..=5_183_999 => (seconds / (7 * DAY), "week"),
        5_184_000..=63_071_999 => (seconds / (30 * DAY), "month"),
        _ => (seconds / (365 * DAY), "year"),
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2026-11-08 00:00:00 UTC
    const NOV_8_2026: Timestamp = 1_794_096_000;

    #[test]
    fn formats_dates() {
        assert_eq!(date(0), "01 Jan 1970");
        assert_eq!(date(NOV_8_2026), "08 Nov 2026");
        assert_eq!(iso_date(NOV_8_2026 + 86_399), "2026-11-08");
        assert_eq!(date(-1), "31 Dec 1969");
    }

    #[test]
    fn parses_dates_to_the_end_of_the_day() {
        let t = parse_date_end_of_day("2026-11-08").unwrap();
        assert_eq!(t, NOV_8_2026 + 86_399);
        assert_eq!(parse_date_end_of_day(" 2026-11-08 ").unwrap(), t);
        assert_eq!(iso_date(t), "2026-11-08");
        // Leap day, valid and invalid
        assert!(parse_date_end_of_day("2028-02-29").is_ok());
        assert!(parse_date_end_of_day("2027-02-29").is_err());
        for bad in [
            "",
            "2026",
            "2026-13-01",
            "2026-00-10",
            "2026-11-31",
            "11-08-2026",
            "2026-11-08-1",
            "abcd-ef-gh",
            "1969-12-31",
        ] {
            assert!(parse_date_end_of_day(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn dates_round_trip_over_many_years() {
        for days in (-1000..40_000).step_by(37) {
            let (y, m, d) = civil_from_days(days);
            assert_eq!(days_from_civil(y, m, d), days);
        }
    }

    #[test]
    fn expiry_levels() {
        let now = NOV_8_2026;
        assert_eq!(expiry(None, now), (String::new(), 0));
        assert_eq!(expiry(Some(now - 1), now), ("expired".into(), 2));
        assert_eq!(expiry(Some(now + 3600), now), ("today".into(), 1));
        assert_eq!(expiry(Some(now + DAY + 5), now), ("1 day".into(), 1));
        assert_eq!(expiry(Some(now + 12 * DAY + 5), now), ("12 days".into(), 1));
        assert_eq!(expiry(Some(now + 90 * DAY), now).1, 0);
    }

    #[test]
    fn ago_text() {
        let now = 10_000_000;
        assert_eq!(ago(now, now), "just now");
        assert_eq!(ago(now - 60, now), "1 minute ago");
        assert_eq!(ago(now - 7200, now), "2 hours ago");
        assert_eq!(ago(now - 3 * DAY, now), "3 days ago");
        assert_eq!(ago(now - 5 * 7 * DAY, now), "5 weeks ago");
        assert_eq!(ago(now + 100, now), "just now");
    }
}
