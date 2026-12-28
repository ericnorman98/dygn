//! Numbers as they are written in Swedish: a decimal comma, and a space between thousands.

use dygn_core::compliance::Requirement;
use dygn_core::results::MONTH_DAYS;

const THOUSANDS_SPACE: char = '\u{a0}';
const MINUS: char = '\u{2212}';

pub fn number(value: f64, decimals: usize) -> String {
    let text = format!("{:.decimals$}", value.abs());
    let (whole, fraction) = text.split_once('.').unwrap_or((&text, ""));
    let mut result = String::new();
    // Rounding to zero must not leave a minus sign behind.
    if value < 0.0 && text.contains(|c: char| ('1'..='9').contains(&c)) {
        result.push(MINUS);
    }
    for (i, digit) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            result.push(THOUSANDS_SPACE);
        }
        result.push(digit);
    }
    if !fraction.is_empty() {
        result.push(',');
        result.push_str(fraction);
    }
    result
}

/// Avoid displaying a failed comparison as two equal numbers. Preserve the verdict
/// from the original values and flag differences smaller than the available precision.
pub fn comparison(r: &Requirement, decimals: usize) -> (String, String) {
    for digits in decimals..=decimals + 2 {
        let value = number(r.value, digits);
        let limit = number(r.limit, digits);
        if r.is_met() || value != limit {
            return (value, limit);
        }
    }
    (
        format!("≈{}", number(r.value, decimals + 2)),
        format!("≈{}", number(r.limit, decimals + 2)),
    )
}

/// For an input field: no more decimals than the value has, and no spaces.
pub fn editable(value: f64) -> String {
    let rounded = format!("{value:.6}");
    let trimmed = rounded.trim_end_matches('0').trim_end_matches('.');
    if trimmed == "-0" {
        "0".to_owned()
    } else {
        trimmed.replace('.', ",")
    }
}

/// Reads what a person types: comma or point, with or without spaces.
pub fn parse(text: &str) -> Option<f64> {
    let plain: String = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            ',' => '.',
            MINUS => '-',
            other => other,
        })
        .collect();
    // "inf" and "nan" are numbers to Rust, but not to an engineer.
    plain.parse().ok().filter(|value: &f64| value.is_finite())
}

/// A day of the year from 1 to 365 as day/month.
pub fn day(day_of_year: u16) -> String {
    let mut left = usize::from(day_of_year);
    for (month, days) in MONTH_DAYS.iter().enumerate() {
        if left <= *days {
            return format!("{left}/{}", month + 1);
        }
        left -= days;
    }
    day_of_year.to_string()
}

pub fn parse_day(text: &str) -> Option<u16> {
    let (day, month) = text.trim().split_once('/')?;
    let (day, month): (usize, usize) = (day.trim().parse().ok()?, month.trim().parse().ok()?);
    let days = *MONTH_DAYS.get(month.checked_sub(1)?)?;
    let before: usize = MONTH_DAYS[..month - 1].iter().sum();
    (1..=days).contains(&day).then(|| (before + day) as u16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_day_of_the_year_survives_being_written() {
        for number in 1..=365 {
            assert_eq!(parse_day(&day(number)), Some(number));
        }
        assert_eq!(day(121), "1/5");
        for bad in ["", "5", "0/1", "31/4", "1/13", "1/0", "a/b"] {
            assert_eq!(parse_day(bad), None, "{bad}");
        }
    }

    #[test]
    fn writes_swedish_numbers() {
        assert_eq!(number(1_234_567.891, 1), "1\u{a0}234\u{a0}567,9");
        assert_eq!(number(-12.5, 1), "\u{2212}12,5");
        assert_eq!(number(-0.01, 1), "0,0");
        assert_eq!(number(999.0, 0), "999");
    }

    #[test]
    fn an_edited_value_survives_being_shown() {
        for value in [0.0, 0.036, -5.25, 1200.0, 2.0 / 3.0] {
            assert!((parse(&editable(value)).unwrap() - value).abs() < 1e-6);
        }
        assert_eq!(editable(0.10), "0,1");
        assert_eq!(editable(-0.0), "0");
    }

    #[test]
    fn reads_comma_point_and_spaces_but_not_words() {
        assert_eq!(parse(" 1\u{a0}200,5 "), Some(1200.5));
        assert_eq!(parse("0.18"), Some(0.18));
        assert_eq!(parse("\u{2212}3"), Some(-3.0));
        for bad in ["", "inf", "nan", "1,2,3", "tolv"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }
}
