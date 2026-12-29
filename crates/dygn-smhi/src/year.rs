//! The weather of a single year, to compare a calculation with what a building used that year.

use std::collections::BTreeSet;

use dygn_core::climate::{Climate, Weather};

use crate::client::{Client, Observation, Position, Radiation, SmhiError};
use crate::humidity::{Vapour, relative_humidity};
use crate::series::{Hour, Series, hours_of_month, interpolated, latest};
use crate::stations::Measured;

/// From here on STRÅNG gives within about a tenth of what SMHI's own sun stations measured over the
/// year. In earlier years it is up to a fifth too low (2010) or too high (2017-2019).
pub const FIRST_YEAR: i32 = 2020;
/// The sun of a day farther away than this says little.
const MOST_DAYS_AWAY: i64 = 3;

struct Month {
    temperature_c: Vec<f64>,
    wind_speed_m_s: Vec<f64>,
    wind_direction_deg: Vec<f64>,
    vapour_pa: Vec<f64>,
    global_w_m2: Vec<f64>,
    direct_w_m2: Vec<f64>,
}

impl Month {
    fn hours(self) -> impl Iterator<Item = Weather> {
        (0..self.temperature_c.len()).map(move |hour| Weather {
            temperature_c: self.temperature_c[hour],
            wind_speed_m_s: self.wind_speed_m_s[hour],
            wind_direction_deg: self.wind_direction_deg[hour],
            global_horizontal_w_m2: self.global_w_m2[hour],
            direct_normal_w_m2: self.direct_w_m2[hour],
            relative_humidity: Some(relative_humidity(
                self.vapour_pa[hour],
                self.temperature_c[hour],
            )),
        })
    }
}

/// Values for every hour, and the days that had to borrow from the days around them. STRÅNG lacks
/// a few whole days in some years. A day gets the mean of the same hour on the nearest days that
/// are known. `None` when they are too far away.
fn without_gaps(
    series: &Series,
    hours: impl Iterator<Item = Hour>,
) -> Option<(Vec<f64>, BTreeSet<i64>)> {
    let mut filled_days = BTreeSet::new();
    let known = |hour: Hour, step: Hour| {
        (1..=MOST_DAYS_AWAY).find_map(|days| series.get(&(hour + step * days * 24)).copied())
    };
    let values: Option<Vec<f64>> = hours
        .map(|hour| {
            if let Some(value) = interpolated(series, hour) {
                return Some(value);
            }
            filled_days.insert(hour.div_euclid(24));
            Some(f64::midpoint(known(hour, -1)?, known(hour, 1)?))
        })
        .collect();
    Some((values?, filled_days))
}

/// Tells about the borrowed days in the source of the climate, which the report shows.
fn filled_text(days: usize) -> String {
    match days {
        0 => String::new(),
        1 => ". Solstrålningen saknas för 1 dygn, som har fått medelvärdet av dygnen intill"
            .to_owned(),
        _ => format!(
            ". Solstrålningen saknas för {days} dygn, som har fått medelvärdet av dygnen intill"
        ),
    }
}

/// Fetches a year for a place. Every month comes from the nearest stations that measured all of it.
pub fn actual_year(
    client: &Client,
    name: &str,
    place: Position,
    year: i32,
) -> Result<Climate, SmhiError> {
    let temperature = Measured::new(client, Observation::Temperature)?;
    let wind_speed = Measured::new(client, Observation::WindSpeed)?;
    let wind_direction = Measured::new(client, Observation::WindDirection)?;
    let vapour = Vapour::new(client)?;
    // The first hour in Sweden belongs to the year before in UTC.
    let radiation = |kind: Radiation| -> Result<Series, SmhiError> {
        let mut series = client.radiation(place, kind, year - 1)?;
        series.extend(client.radiation(place, kind, year)?);
        Ok(series)
    };
    let global = radiation(Radiation::GlobalHorizontal)?;
    let direct = radiation(Radiation::DirectNormal)?;

    let mut stations = BTreeSet::new();
    let mut filled_days = BTreeSet::new();
    let mut hours = Vec::new();
    for month in 1..=12 {
        let mut measured = |measured: &Measured, value: fn(&Series, Hour) -> Option<f64>| {
            let (values, station) = measured.month(place, year, month, value)?;
            stations.insert(station);
            Ok::<_, SmhiError>(values)
        };
        let mut radiation = |series: &Series| -> Result<Vec<f64>, SmhiError> {
            let hours = hours_of_month(year, month).into_iter().flatten();
            let (values, filled) =
                without_gaps(series, hours).ok_or(SmhiError::NoRadiation(year))?;
            filled_days.extend(filled);
            Ok(values)
        };
        let month = Month {
            temperature_c: measured(&temperature, interpolated)?,
            wind_speed_m_s: measured(&wind_speed, interpolated)?,
            wind_direction_deg: measured(&wind_direction, latest)?,
            global_w_m2: radiation(&global)?,
            direct_w_m2: radiation(&direct)?,
            vapour_pa: {
                let (values, station) = vapour.month_pa(place, year, month)?;
                stations.insert(station);
                values
            },
        };
        hours.extend(month.hours());
    }
    let stations: Vec<String> = stations.iter().map(u32::to_string).collect();
    Ok(Climate {
        name: format!("{name} {year}"),
        source: format!(
            "Verkligt väder {year} från SMHI:s stationer {} och STRÅNG{}",
            stations.join(", "),
            filled_text(filled_days.len())
        ),
        latitude_deg: place.latitude_deg,
        longitude_deg: place.longitude_deg,
        utc_offset_h: 1.0,
        actual_year: Some(year),
        hours,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test may stop where it fails")]
mod tests {
    use super::*;

    #[test]
    fn a_missing_day_gets_the_mean_of_the_days_around_it() {
        // Every day has its number at noon, and nothing in the other hours.
        let mut series: Series = (0..10 * 24)
            .map(|hour| {
                (
                    hour,
                    if hour % 24 == 12 {
                        (hour / 24) as f64
                    } else {
                        0.0
                    },
                )
            })
            .collect();
        let whole = without_gaps(&series, 0..240).unwrap();
        assert!(whole.1.is_empty());

        series.retain(|hour, _| !(3 * 24..5 * 24).contains(hour));
        let (values, filled) = without_gaps(&series, 0..240).unwrap();
        assert_eq!(filled, BTreeSet::from([3, 4]));
        assert_eq!(values.len(), 240);
        // Both lie between day 2 and day 5.
        assert_eq!((values[3 * 24 + 12], values[4 * 24 + 12]), (3.5, 3.5));
        assert_eq!(values[3 * 24 + 5], 0.0);

        series.retain(|hour, _| !(3 * 24..7 * 24).contains(hour));
        assert!(without_gaps(&series, 0..240).is_none());
    }

    #[test]
    fn the_source_tells_how_much_was_filled() {
        assert_eq!(filled_text(0), "");
        assert!(filled_text(1).contains("1 dygn"));
        assert!(filled_text(4).contains("4 dygn"));
    }
}
