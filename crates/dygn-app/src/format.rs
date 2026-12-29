//! Numbers as they are written in Swedish: a decimal comma, and a space between thousands.

use dygn_core::compliance::Requirement;
use dygn_core::results::MONTH_DAYS;

use crate::text::tr;

const THOUSANDS_SPACE: char = '\u{a0}';
const MINUS: char = '\u{2212}';

/// With a decimal point and no other signs. Rounding to zero leaves no minus sign behind.
pub fn rounded(value: f64, decimals: usize) -> String {
    let text = format!("{value:.decimals$}");
    if text.contains(|c: char| ('1'..='9').contains(&c)) {
        text
    } else {
        text.trim_start_matches('-').to_owned()
    }
}

pub fn number(value: f64, decimals: usize) -> String {
    let text = rounded(value, decimals);
    let digits = text.strip_prefix('-').unwrap_or(&text);
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let mut result = String::new();
    if digits.len() < text.len() {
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

/// The value and its limit, if there is one. Avoid displaying a failed comparison as two equal
/// numbers. Preserve the verdict from the original values and flag differences smaller than the
/// available precision.
pub fn comparison(r: &Requirement, decimals: usize) -> (String, Option<String>) {
    let Some(limit) = r.limit else {
        return (number(r.value, decimals), None);
    };
    for digits in decimals..=decimals + 2 {
        let (value, limit) = (number(r.value, digits), number(limit, digits));
        if r.is_met() == Some(true) || value != limit {
            return (value, Some(limit));
        }
    }
    (
        format!("≈{}", number(r.value, decimals + 2)),
        Some(format!("≈{}", number(limit, decimals + 2))),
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

/// For reading: all the decimals that the value was typed in with, and spaces between thousands.
pub fn exact(value: f64) -> String {
    let decimals = editable(value)
        .split_once(',')
        .map_or(0, |(_, fraction)| fraction.len());
    number(value, decimals)
}

/// Reads what a person types: comma or point, with or without spaces.
pub fn parse(text: &str) -> Option<f64> {
    let plain: String = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| if c == MINUS { '-' } else { c })
        .collect();
    let plain = match (plain.rfind(','), plain.rfind('.')) {
        (Some(comma), Some(point)) => without_thousands(&plain, comma.max(point))?,
        _ => plain.replace(',', "."),
    };
    // "inf" and "nan" are numbers to Rust, but not to an engineer.
    plain.parse().ok().filter(|value: &f64| value.is_finite())
}

/// 1.234.567,8 and 1,234,567.8 as 1234567.8. The last sign is the decimal one.
fn without_thousands(text: &str, decimal: usize) -> Option<String> {
    let (whole, fraction) = (&text[..decimal], &text[decimal + 1..]);
    let sign = if text[decimal..].starts_with(',') {
        '.'
    } else {
        ','
    };
    let mut groups = whole.split(sign);
    let first = groups.next()?.trim_start_matches('-');
    let is_grouped = (1..=3).contains(&first.len()) && groups.all(|group| group.len() == 3);
    is_grouped.then(|| format!("{}.{fraction}", whole.replace(sign, "")))
}

/// Reads a number that may be followed by the unit of its field, 120 mm or 0,18 W/m²K, or a sum of
/// products to work out: 18*3 - 2*1,2.
pub fn parse_with_unit(text: &str, unit: &str) -> Option<f64> {
    let plain = |text: &str| -> String {
        let text = text.replace('²', "2").replace('³', "3").to_lowercase();
        text.split_whitespace().collect()
    };
    let (text, unit) = (plain(text), plain(unit));
    let text = text.strip_suffix(unit.as_str()).unwrap_or(&text);
    parse(text).or_else(|| calculate(text))
}

/// Works out +, -, *, x, / and parentheses, in the usual order.
fn calculate(text: &str) -> Option<f64> {
    let text = text.replace(MINUS, "-").replace(['x', '×'], "*");
    let mut rest = text.as_str();
    let value = sum(&mut rest)?;
    (rest.is_empty() && value.is_finite()).then_some(value)
}

/// Takes one of the signs from the front of the text.
fn take_sign(rest: &mut &str, signs: [char; 2]) -> Option<char> {
    let sign = rest.chars().next().filter(|c| signs.contains(c))?;
    *rest = &rest[sign.len_utf8()..];
    Some(sign)
}

fn sum(rest: &mut &str) -> Option<f64> {
    let mut value = product(rest)?;
    while let Some(sign) = take_sign(rest, ['+', '-']) {
        let term = product(rest)?;
        value += if sign == '+' { term } else { -term };
    }
    Some(value)
}

fn product(rest: &mut &str) -> Option<f64> {
    let mut value = factor(rest)?;
    while let Some(sign) = take_sign(rest, ['*', '/']) {
        let next = factor(rest)?;
        value = if sign == '*' {
            value * next
        } else {
            value / next
        };
    }
    Some(value)
}

fn factor(rest: &mut &str) -> Option<f64> {
    if let Some(inner) = rest.strip_prefix('-') {
        *rest = inner;
        return factor(rest).map(|value| -value);
    }
    if let Some(inner) = rest.strip_prefix('(') {
        *rest = inner;
        let value = sum(rest)?;
        *rest = rest.strip_prefix(')')?;
        return Some(value);
    }
    let end = rest
        .find(|c: char| !c.is_ascii_digit() && !",.".contains(c))
        .unwrap_or(rest.len());
    let (number, after) = rest.split_at(end);
    *rest = after;
    parse(number)
}

/// The points of the compass, clockwise from the north, as keys of their names.
const COMPASS: [&str; 8] = ["n", "ne", "e", "se", "s", "sw", "w", "nw"];

/// The point nearest to a direction.
pub fn compass_point(azimuth_deg: f64) -> &'static str {
    let turned = (azimuth_deg / 45.0).round().rem_euclid(8.0);
    COMPASS[turned as usize % COMPASS.len()]
}

/// Reads a direction: 135, 135°, SO or sydost, and Ö for O.
pub fn parse_direction(text: &str) -> Option<f64> {
    let text = text.trim().to_lowercase();
    let point = COMPASS.iter().position(|point| {
        let is_called = |name: &str| tr(&format!("{name}.{point}")).to_lowercase() == text;
        is_called("compass") || is_called("compass_name")
    });
    let point = point.or_else(|| {
        let with_o = text.replace('ö', "o");
        let mut points = COMPASS.iter();
        points.position(|point| tr(&format!("compass.{point}")).to_lowercase() == with_o)
    });
    point
        .map(|point| point as f64 * 45.0)
        .or_else(|| parse_with_unit(&text, "°"))
}

/// A whole hour from 0 to 24: 7, 07, 7:00 or 07.00.
pub fn parse_hour(text: &str) -> Option<u8> {
    let text = text.trim();
    let (hour, minutes) = text.split_once([':', '.']).unwrap_or((text, "00"));
    let hour = hour.parse().ok().filter(|hour| *hour <= 24)?;
    (minutes == "00").then_some(hour)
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

/// Reads 15/5, 15 maj and 15 december.
pub fn parse_day(text: &str) -> Option<u16> {
    let text = text.trim().trim_end_matches('.').to_lowercase();
    let (day, month) = text.split_once('/').or_else(|| text.split_once(' '))?;
    let month = month.trim();
    let month = month.parse().ok().or_else(|| {
        let starts = |short: &str| month.len() >= 3 && month.starts_with(short);
        (1..=12).find(|number| starts(&tr(&format!("month.short_{number}"))))
    })?;
    let day: usize = day.trim().parse().ok()?;
    let days = *MONTH_DAYS.get(usize::checked_sub(month, 1)?)?;
    let before: usize = MONTH_DAYS[..month - 1].iter().sum();
    (1..=days).contains(&day).then(|| (before + day) as u16)
}

/// Energy in kWh, or in MWh when the largest figure would be hard to read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnergyUnit {
    pub name: &'static str,
    divisor: f64,
    decimals: usize,
}

impl EnergyUnit {
    pub fn for_largest(kwh: f64) -> Self {
        if kwh.abs() < 100_000.0 {
            Self {
                name: "kWh",
                divisor: 1.0,
                decimals: 0,
            }
        } else {
            Self {
                name: "MWh",
                divisor: 1000.0,
                decimals: 1,
            }
        }
    }

    pub fn show(self, kwh: f64) -> String {
        number(kwh / self.divisor, self.decimals)
    }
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
        for text in ["15/5", "15 maj", " 15  Maj ", "15 / 5"] {
            assert_eq!(parse_day(text), Some(135), "{text}");
        }
        assert_eq!(parse_day("1 december"), Some(335));
        for bad in ["", "5", "0/1", "31/4", "1/13", "1/0", "a/b", "1 m"] {
            assert_eq!(parse_day(bad), None, "{bad}");
        }
    }

    #[test]
    fn what_rounds_to_zero_has_no_minus_sign() {
        assert_eq!(rounded(-0.3, 0), "0");
        assert_eq!(rounded(-0.6, 0), "-1");
        assert_eq!(rounded(-1234.56, 1), "-1234.6");
        assert_eq!(number(-0.04, 1), "0,0");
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
    fn what_was_typed_is_read_with_all_its_decimals() {
        for (value, text) in [
            (12.5, "12,5"),
            (0.1 + 0.2, "0,3"),
            (0.985 * 100.0, "98,5"),
            (-0.085, "\u{2212}0,085"),
            (12000.0, "12\u{a0}000"),
            (0.0, "0"),
        ] {
            assert_eq!(exact(value), text);
        }
    }

    #[test]
    fn reads_comma_point_and_spaces_but_not_words() {
        assert_eq!(parse(" 1\u{a0}200,5 "), Some(1200.5));
        assert_eq!(parse("0.18"), Some(0.18));
        assert_eq!(parse("\u{2212}3"), Some(-3.0));
        for thousands in ["1.200,5", "1,200.5", "1 200,5"] {
            assert_eq!(parse(thousands), Some(1200.5), "{thousands}");
        }
        assert_eq!(parse("-1.234.567,8"), Some(-1_234_567.8));
        for bad in ["", "inf", "nan", "1,2,3", "1.20,5", "1.2.3,4", "tolv"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_number_may_carry_its_own_unit_but_no_other() {
        assert_eq!(parse_with_unit("120 mm", "mm"), Some(120.0));
        assert_eq!(parse_with_unit("0,18 W/m2K", "W/m²K"), Some(0.18));
        assert_eq!(parse_with_unit("35%", "%"), Some(35.0));
        assert_eq!(parse_with_unit("35", ""), Some(35.0));
        assert_eq!(parse_with_unit("12 cm", "mm"), None);
    }

    #[test]
    fn a_sum_of_measurements_is_worked_out() {
        for (text, value) in [
            ("18*3-2*1,2", 51.6),
            ("2 x 4,5 m", 9.0),
            ("(3 + 5) / 2", 4.0),
            ("10 - 2 - 3", 5.0),
            ("-2*-3", 6.0),
            ("1 200 + 1", 1201.0),
        ] {
            let read = parse_with_unit(text, "m").unwrap();
            assert!((read - value).abs() < 1e-9, "{text}: {read}");
        }
        for bad in ["18*", "*3", "(2+3", "2+3)", "1/0", "2**3", "4 5+a", "()"] {
            assert_eq!(parse_with_unit(bad, "m"), None, "{bad}");
        }
    }

    #[test]
    fn a_direction_can_be_a_point_of_the_compass() {
        for (text, azimuth_deg) in [
            ("N", 0.0),
            ("no", 45.0),
            ("Ö", 90.0),
            ("SO", 135.0),
            ("sydost", 135.0),
            ("sv", 225.0),
            ("NV", 315.0),
            ("200°", 200.0),
            ("12,5", 12.5),
        ] {
            assert_eq!(parse_direction(text), Some(azimuth_deg), "{text}");
        }
        assert_eq!(parse_direction("uppåt"), None);
        assert_eq!(parse_direction(""), None);
        let points = [0.0, 22.4, 22.6, 180.0, 337.6, 360.0].map(compass_point);
        assert_eq!(points, ["n", "n", "ne", "s", "n", "n"]);
    }

    #[test]
    fn hours_can_be_written_as_a_clock_shows_them() {
        for (text, hour) in [
            ("7", 7),
            ("07", 7),
            ("07:00", 7),
            ("7.00", 7),
            ("24:00", 24),
        ] {
            assert_eq!(parse_hour(text), Some(hour), "{text}");
        }
        for bad in ["", "7:30", "25", "sju", "-1"] {
            assert_eq!(parse_hour(bad), None, "{bad}");
        }
    }

    #[test]
    fn large_buildings_are_shown_in_megawatt_hours() {
        assert_eq!(EnergyUnit::for_largest(99_999.0).show(3272.4), "3\u{a0}272");
        let large = EnergyUnit::for_largest(-250_000.0);
        assert_eq!((large.name, large.show(1234.0)), ("MWh", "1,2".to_owned()));
    }
}
