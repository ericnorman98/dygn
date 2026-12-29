//! Hourly values that can have gaps.

use std::collections::HashMap;

use chrono::NaiveDate;

/// Hours since 1970-01-01 00:00 UTC.
pub type Hour = i64;
pub type Series = HashMap<Hour, f64>;

/// Swedish standard time is UTC+1. The climate files never use summer time.
const STANDARD_TIME_OFFSET_H: i64 = 1;
/// Longer gaps than this are not filled.
const LONGEST_FILLED_GAP_H: i64 = 6;

/// The first hour of a month in Swedish standard time.
pub fn first_hour(year: i32, month: u32) -> Option<Hour> {
    let midnight = NaiveDate::from_ymd_opt(year, month, 1)?.and_hms_opt(0, 0, 0)?;
    Some(midnight.and_utc().timestamp().div_euclid(3600) - STANDARD_TIME_OFFSET_H)
}

/// The hours of a month. 29 February is left out, so that every year has 8760 hours.
pub fn hours_of_month(year: i32, month: u32) -> Option<impl Iterator<Item = Hour>> {
    let days = match month {
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    let start = first_hour(year, month)?;
    Some(start..start + days * 24)
}

/// The value of an hour, between the values around it when it is missing.
pub fn interpolated(series: &Series, hour: Hour) -> Option<f64> {
    if let Some(value) = series.get(&hour) {
        return Some(*value);
    }
    let before = (1..=LONGEST_FILLED_GAP_H).find_map(|d| Some((d, *series.get(&(hour - d))?)))?;
    let after = (1..=LONGEST_FILLED_GAP_H).find_map(|d| Some((d, *series.get(&(hour + d))?)))?;
    if before.0 + after.0 - 1 > LONGEST_FILLED_GAP_H {
        return None;
    }
    let share = before.0 as f64 / (before.0 + after.0) as f64;
    Some(before.1 + (after.1 - before.1) * share)
}

/// The last known value. For directions, which can't be interpolated across north.
pub fn latest(series: &Series, hour: Hour) -> Option<f64> {
    (0..=LONGEST_FILLED_GAP_H).find_map(|d| series.get(&(hour - d)).copied())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test may stop where it fails")]
mod tests {
    use super::*;

    #[test]
    fn fills_a_short_gap_and_refuses_a_long_one() {
        let series = Series::from([(0, 0.0), (4, 8.0), (20, 1.0)]);
        assert_eq!(interpolated(&series, 1), Some(2.0));
        assert_eq!(interpolated(&series, 10), None);
        // Six hours are missing at most, however near the middle the hour is.
        let seven = Series::from([(0, 0.0), (8, 8.0)]);
        assert_eq!(interpolated(&seven, 4), None);
        assert_eq!(
            interpolated(&Series::from([(0, 0.0), (7, 7.0)]), 4),
            Some(4.0)
        );
        assert_eq!(latest(&series, 6), Some(8.0));
        assert_eq!(latest(&series, 11), None);
    }

    #[test]
    fn a_year_has_8760_hours_and_starts_at_midnight_in_sweden() {
        let hours = |year| -> usize {
            (1..=12)
                .map(|month| hours_of_month(year, month).unwrap().count())
                .sum()
        };
        assert_eq!((hours(2023), hours(2024)), (8760, 8760));
        // 1970 began at 23:00 UTC on the day before.
        assert_eq!(first_hour(1970, 1), Some(-1));
        assert!(hours_of_month(2024, 13).is_none());
    }
}
