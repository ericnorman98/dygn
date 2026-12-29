//! The weather of a single year, to compare a calculation with what a building used that year.

use std::collections::BTreeSet;

use dygn_core::climate::{Climate, Weather};

use crate::client::{Client, Observation, Position, Radiation, SmhiError};
use crate::humidity::{Vapour, relative_humidity};
use crate::series::{Hour, Series, hours_of_month, interpolated, latest};
use crate::stations::{Measured, Month};

/// From here on STRÅNG gives within about a tenth of what SMHI's own sun stations measured over the
/// year. In earlier years it is up to a fifth too low (2010) or too high (2017-2019).
pub const FIRST_YEAR: i32 = 2020;
/// The sun of a day farther away than this says little.
const MOST_DAYS_AWAY: i64 = 3;

struct Hours {
    temperature_c: Vec<f64>,
    wind_speed_m_s: Vec<f64>,
    wind_direction_deg: Vec<f64>,
    vapour_pa: Vec<f64>,
    global_w_m2: Vec<f64>,
    direct_w_m2: Vec<f64>,
}

impl Hours {
    fn weather(self) -> impl Iterator<Item = Weather> {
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

/// Values for every hour, and the hours that had to borrow from the days around them. STRÅNG lacks
/// a few whole days in some years. An hour gets the mean of the same hour on the nearest days that
/// are known. `None` when they are too far away. The hours beside it are of no use, as the sun
/// moves too far.
fn without_gaps(
    series: &Series,
    hours: impl Iterator<Item = Hour>,
) -> Option<(Vec<f64>, BTreeSet<Hour>)> {
    let mut filled = BTreeSet::new();
    let known = |hour: Hour, step: Hour| {
        (1..=MOST_DAYS_AWAY).find_map(|days| series.get(&(hour + step * days * 24)).copied())
    };
    let values: Option<Vec<f64>> = hours
        .map(|hour| {
            if let Some(value) = series.get(&hour) {
                return Some(*value);
            }
            filled.insert(hour);
            Some(f64::midpoint(known(hour, -1)?, known(hour, 1)?))
        })
        .collect();
    Some((values?, filled))
}

/// Tells what has been filled in the source of the climate, which the report shows.
fn filled_text(radiation_h: usize, stations_h: usize) -> String {
    let hours = |count: usize| match count {
        1 => "1 timme".to_owned(),
        _ => format!("{count} timmar"),
    };
    let mut text = String::new();
    if radiation_h > 0 {
        text += &format!(
            ". Solstrålningen saknas under {}, som har fått medelvärdet av samma tid dygnen intill",
            hours(radiation_h)
        );
    }
    if stations_h > 0 {
        text += &format!(
            ". Stationerna saknar något värde under {}, som har fyllts med timmarna intill",
            hours(stations_h)
        );
    }
    text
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
    // Gaps beside New Year are filled from the days on both sides of it.
    let radiation =
        |kind: Radiation| client.radiation(place, kind, year, MOST_DAYS_AWAY.unsigned_abs() + 1);
    let global = radiation(Radiation::GlobalHorizontal)?;
    let direct = radiation(Radiation::DirectNormal)?;

    let mut stations = BTreeSet::new();
    let mut filled_radiation = BTreeSet::new();
    let mut filled_stations = BTreeSet::new();
    let mut hours = Vec::new();
    for month in 1..=12 {
        let mut told = |found: Month| {
            stations.insert(found.station);
            filled_stations.extend(found.filled);
            found.values
        };
        let mut measured = |measured: &Measured, value: fn(&Series, Hour) -> Option<f64>| {
            measured.month(place, year, month, value).map(&mut told)
        };
        let mut radiation = |series: &Series| -> Result<Vec<f64>, SmhiError> {
            let hours = hours_of_month(year, month).into_iter().flatten();
            let (values, filled) =
                without_gaps(series, hours).ok_or(SmhiError::NoRadiation(year))?;
            filled_radiation.extend(filled);
            Ok(values)
        };
        let month = Hours {
            temperature_c: measured(&temperature, interpolated)?,
            wind_speed_m_s: measured(&wind_speed, interpolated)?,
            wind_direction_deg: measured(&wind_direction, latest)?,
            global_w_m2: radiation(&global)?,
            direct_w_m2: radiation(&direct)?,
            vapour_pa: told(vapour.month_pa(place, year, month)?),
        };
        hours.extend(month.weather());
    }
    let stations: Vec<String> = stations.iter().map(u32::to_string).collect();
    Ok(Climate {
        name: format!("{name} {year}"),
        source: format!(
            "Verkligt väder {year} från SMHI:s stationer {} och STRÅNG{}",
            stations.join(", "),
            filled_text(filled_radiation.len(), filled_stations.len())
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
        assert_eq!(filled, (3 * 24..5 * 24).collect());
        assert_eq!(values.len(), 240);
        // Both lie between day 2 and day 5.
        assert_eq!((values[3 * 24 + 12], values[4 * 24 + 12]), (3.5, 3.5));
        assert_eq!(values[3 * 24 + 5], 0.0);

        // Noon alone is missing. It isn't dark because the hours beside it are.
        series.remove(&(7 * 24 + 12));
        let (values, filled) = without_gaps(&series, 0..240).unwrap();
        assert_eq!(values[7 * 24 + 12], 7.0);
        assert!(filled.contains(&(7 * 24 + 12)));

        series.retain(|hour, _| !(3 * 24..7 * 24).contains(hour));
        assert!(without_gaps(&series, 0..240).is_none());
    }

    #[test]
    fn the_source_tells_how_much_was_filled() {
        assert_eq!(filled_text(0, 0), "");
        assert!(filled_text(1, 0).contains("Solstrålningen saknas under 1 timme,"));
        let both = filled_text(48, 3);
        assert!(both.contains("48 timmar") && both.contains("under 3 timmar"));
        assert!(!filled_text(0, 3).contains("Solstrålningen"));
    }
}
