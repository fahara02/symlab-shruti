//! A `Retry-After` header as seconds to wait: a number of seconds, or an HTTP date
//! (`Sun, 06 Nov 1994 08:49:37 GMT`) read against the wall clock. Anything else is no answer.

use std::time::{SystemTime, UNIX_EPOCH};

/// The longest wait taken from a provider: a day. A larger one is cut to it.
const WAIT_MAX_S: u64 = 86_400;

/// Seconds a `Retry-After` value asks to wait, from now.
#[must_use]
pub(crate) fn seconds(value: &str) -> Option<u32> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    seconds_at(value, now)
}

/// Seconds a `Retry-After` value asks to wait, at `now` (seconds since 1970).
fn seconds_at(value: &str, now: u64) -> Option<u32> {
    let value = value.trim();
    let wait = if !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()) {
        value.parse::<u64>().unwrap_or(WAIT_MAX_S)
    } else {
        http_date(value)?.saturating_sub(now)
    };
    u32::try_from(wait.min(WAIT_MAX_S)).ok()
}

/// The months as an HTTP date names them.
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Seconds since 1970 of an IMF-fixdate (`Sun, 06 Nov 1994 08:49:37 GMT`).
fn http_date(value: &str) -> Option<u64> {
    let (_weekday, rest) = value.split_once(", ")?;
    let parts: Vec<&str> = rest.split(' ').collect();
    let [day, month, year, clock, "GMT"] = parts.as_slice() else {
        return None;
    };
    let days = date_days(day, month, year)?;
    let seconds = clock_seconds(clock)?;
    Some(days.saturating_mul(86_400).saturating_add(seconds))
}

/// Days since 1970 of a day, a month's name and a year.
fn date_days(day: &str, month: &str, year: &str) -> Option<u64> {
    let day = day
        .parse::<u64>()
        .ok()
        .filter(|day| (1..=31).contains(day))?;
    let month = MONTHS.iter().position(|name| *name == month)?;
    let month = u64::try_from(month).ok()?.saturating_add(1);
    days_since_1970(year.parse().ok()?, month, day)
}

/// Seconds since midnight of `hh:mm:ss`.
fn clock_seconds(clock: &str) -> Option<u64> {
    let parts = clock
        .split(':')
        .map(|part| part.parse::<u64>().ok())
        .collect::<Option<Vec<u64>>>()?;
    match parts.as_slice() {
        [hour, minute, second] if *hour <= 23 && *minute <= 59 && *second <= 60 => Some(
            hour.saturating_mul(3_600)
                .saturating_add(minute.saturating_mul(60))
                .saturating_add(*second),
        ),
        _ => None,
    }
}

/// Days from 1970-01-01 to a date of the Gregorian calendar (month and day from 1); `None`
/// before 1970.
fn days_since_1970(year: u64, month: u64, day: u64) -> Option<u64> {
    // Counting from March, so the leap day is the last of the year.
    let (year, month) = if month <= 2 {
        (year.saturating_sub(1), month.saturating_add(9))
    } else {
        (year, month.saturating_sub(3))
    };
    let era = year.checked_div(400).unwrap_or(0);
    let of_era = year.checked_rem(400).unwrap_or(0);
    let of_year = month
        .saturating_mul(153)
        .saturating_add(2)
        .checked_div(5)
        .unwrap_or(0)
        .saturating_add(day)
        .saturating_sub(1);
    let of_era_days = of_era
        .saturating_mul(365)
        .saturating_add(of_era.checked_div(4).unwrap_or(0))
        .saturating_sub(of_era.checked_div(100).unwrap_or(0))
        .saturating_add(of_year);
    era.saturating_mul(146_097)
        .saturating_add(of_era_days)
        .checked_sub(719_468)
}

#[cfg(test)]
mod tests {
    use super::*;

    // covers: REQ-FAIL-002
    #[test]
    #[allow(clippy::cognitive_complexity, clippy::too_many_lines)]
    fn retry_after_is_read_as_seconds_or_as_a_date() {
        assert_eq!(seconds_at("30", 0), Some(30));
        assert_eq!(seconds_at(" 5 ", 0), Some(5));
        assert_eq!(seconds_at("99999999999", 0), Some(86_400));
        // 1994-11-06 08:49:37 is 784111777 seconds after 1970.
        assert_eq!(
            http_date("Sun, 06 Nov 1994 08:49:37 GMT"),
            Some(784_111_777)
        );
        assert_eq!(
            seconds_at("Sun, 06 Nov 1994 08:49:37 GMT", 784_111_700),
            Some(77)
        );
        assert_eq!(
            seconds_at("Sun, 06 Nov 1994 08:49:37 GMT", 784_111_800),
            Some(0)
        );
        assert_eq!(seconds_at("soon", 0), None);
        assert_eq!(seconds_at("", 0), None);
        assert_eq!(seconds_at("-3", 0), None);
        assert_eq!(days_since_1970(1970, 1, 1), Some(0));
        assert_eq!(days_since_1970(2000, 3, 1), Some(11_017));
        assert_eq!(days_since_1970(1969, 12, 31), None);
        assert_eq!(http_date("Sun, 06 Nov 1994 25:49:37 GMT"), None);
    }
}
