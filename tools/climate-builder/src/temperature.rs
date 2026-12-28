//! Hourly temperature for places where nobody measures it every hour.
//!
//! Temperature varies smoothly over a few tens of kilometres, so a place follows the stations
//! around it: their mean weighted by the inverse square of the distance, moved to the height of the
//! place. Some stations are read only morning and evening, and all have outages. Readings are kept as
//! they are, and the stations around fill in the hours between. `climate-builder check` measures the
//! error.

use std::collections::HashMap;

use anyhow::{Context, Result};

use crate::places::{Position, Reading, STATIONS, Station};
use crate::smhi::{Client, Hour, Observation, Series};

/// The standard atmosphere cools this much per metre.
const COOLING_K_M: f64 = 0.0065;
const HOURLY_AROUND_A_STATION: usize = 3;
const STATIONS_AROUND_A_PLACE: usize = 4;
/// The stations around know the weather, so an outage only leaves the small difference to them open.
const LONGEST_BETWEEN_READINGS_H: i64 = 7 * 24;

type Temperatures = HashMap<u32, Series>;

/// Hourly temperature at every station in `STATIONS`.
pub struct Region {
    read: Temperatures,
    hourly: Temperatures,
}

impl Region {
    pub fn fetch(client: &Client) -> Result<Self> {
        let read = STATIONS
            .iter()
            .map(|station| {
                let series = client
                    .observations(station.number, Observation::Temperature)
                    .with_context(|| format!("station {}", station.name))?;
                Ok((station.number, series))
            })
            .collect::<Result<_>>()?;
        Ok(Self::new(read))
    }

    fn new(read: Temperatures) -> Self {
        let filled = |reading: Reading, from: &Temperatures| -> Temperatures {
            STATIONS
                .iter()
                .filter(|station| station.reading == reading)
                .filter_map(|station| {
                    let own = read.get(&station.number)?;
                    Some((station.number, filled(station, own, from)))
                })
                .collect()
        };
        // Stations read twice a day need whole days from the others, so those are filled first.
        let mut hourly = filled(Reading::Hourly, &read);
        hourly.extend(filled(Reading::MorningAndEvening, &hourly));
        Self { read, hourly }
    }

    pub fn at_station(&self, number: u32) -> Option<&Series> {
        self.hourly.get(&number)
    }

    /// The temperature at a place without a station, and the stations it comes from.
    pub fn around(&self, position: &Position) -> (Series, Vec<&'static Station>) {
        around(
            position,
            STATIONS.iter(),
            STATIONS_AROUND_A_PLACE,
            &self.hourly,
        )
    }
}

/// The stations that fill in the hours at a station that is read twice a day.
pub fn hourly_neighbours(station: &Station) -> Vec<&'static Station> {
    nearest(
        &station.position,
        hourly_stations(),
        HOURLY_AROUND_A_STATION,
    )
}

fn hourly_stations() -> impl Iterator<Item = &'static Station> {
    STATIONS.iter().filter(|s| s.reading == Reading::Hourly)
}

fn nearest(
    position: &Position,
    stations: impl Iterator<Item = &'static Station>,
    count: usize,
) -> Vec<&'static Station> {
    let mut stations: Vec<_> = stations
        .filter(|station| station.position != *position)
        .collect();
    stations.sort_by(|a, b| {
        position
            .distance_km(&a.position)
            .total_cmp(&position.distance_km(&b.position))
    });
    stations.truncate(count);
    stations
}

/// Hours that one of the stations lacks are left out, so that the mix never changes on the way.
fn around(
    position: &Position,
    stations: impl Iterator<Item = &'static Station>,
    count: usize,
    temperatures: &Temperatures,
) -> (Series, Vec<&'static Station>) {
    let known = stations.filter(|station| temperatures.contains_key(&station.number));
    let used = nearest(position, known, count);
    let sources: Vec<(&Series, f64, f64)> = used
        .iter()
        .filter_map(|station| {
            let weight = position.distance_km(&station.position).powi(-2);
            let warmer_k = COOLING_K_M * (station.position.height_m - position.height_m);
            Some((temperatures.get(&station.number)?, weight, warmer_k))
        })
        .collect();
    let total: f64 = sources.iter().map(|(_, weight, _)| weight).sum();
    let mean = |hour: Hour| {
        let mut sum = 0.0;
        for (series, weight, warmer_k) in &sources {
            sum += weight * (series.get(&hour)? + warmer_k);
        }
        Some(sum / total)
    };
    let series = sources
        .first()
        .map(|(series, ..)| {
            series
                .keys()
                .filter_map(|hour| Some((*hour, mean(*hour)?)))
                .collect()
        })
        .unwrap_or_default();
    (series, used)
}

/// The readings themselves, and between them the stations around, shifted to meet the readings.
fn filled(station: &Station, own: &Series, others: &Temperatures) -> Series {
    let (pattern, _) = around(
        &station.position,
        hourly_stations(),
        HOURLY_AROUND_A_STATION,
        others,
    );
    let mut offsets: Vec<(Hour, f64)> = own
        .iter()
        .filter_map(|(hour, value)| Some((*hour, value - pattern.get(hour)?)))
        .collect();
    offsets.sort_by_key(|(hour, _)| *hour);
    let mut series = own.clone();
    for pair in offsets.windows(2) {
        let [(start, first), (end, last)] = pair else {
            continue;
        };
        if end - start > LONGEST_BETWEEN_READINGS_H {
            continue;
        }
        for hour in start + 1..*end {
            if let Some(value) = pattern.get(&hour) {
                let share = (hour - start) as f64 / (end - start) as f64;
                series
                    .entry(hour)
                    .or_insert(value + first + (last - first) * share);
            }
        }
    }
    series
}

/// How far the method lands from what a station measured, when it can't see that station.
pub struct Miss {
    pub station: &'static str,
    pub mean_k: f64,
    pub degree_hours_percent: f64,
}

/// Hides one station at a time and works out its temperature from the others.
pub fn check(region: &Region) -> Vec<Miss> {
    const HEATING_LIMIT_C: f64 = 17.0;
    STATIONS
        .iter()
        .filter(|station| station.near_the_county)
        .filter_map(|station| {
            let mut others = region.read.clone();
            let measured = others.remove(&station.number)?;
            let (worked_out, _) = Region::new(others).around(&station.position);
            let pairs: Vec<(f64, f64)> = worked_out
                .iter()
                .filter_map(|(hour, value)| Some((*value, *measured.get(hour)?)))
                .collect();
            let cold = |t: f64| (HEATING_LIMIT_C - t).max(0.0);
            let worked_out: f64 = pairs.iter().map(|(value, _)| cold(*value)).sum();
            let measured: f64 = pairs.iter().map(|(_, value)| cold(*value)).sum();
            Some(Miss {
                station: station.name,
                mean_k: pairs.iter().map(|(a, b)| a - b).sum::<f64>() / pairs.len() as f64,
                degree_hours_percent: 100.0 * (worked_out / measured - 1.0),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn constant(value: f64, hours: std::ops::Range<Hour>) -> Series {
        hours.map(|hour| (hour, value)).collect()
    }

    fn measured(value: impl Fn(&Station) -> f64) -> Temperatures {
        STATIONS
            .iter()
            .map(|s| (s.number, constant(value(s), 0..48)))
            .collect()
    }

    #[test]
    fn a_place_follows_the_height_of_its_stations() {
        // Air that only cools with height must give exactly the temperature of the place's height.
        let region = Region::new(measured(|s| 10.0 - COOLING_K_M * s.position.height_m));
        let place = Position {
            latitude_deg: 59.5,
            longitude_deg: 16.0,
            height_m: 100.0,
        };
        let (series, stations) = region.around(&place);
        assert_eq!(stations.len(), STATIONS_AROUND_A_PLACE);
        assert_eq!(series.len(), 48);
        assert!(series.values().all(|t| (t - 9.35).abs() < 1e-9));
    }

    #[test]
    fn readings_morning_and_evening_are_kept() {
        let station = STATIONS
            .iter()
            .find(|s| s.reading == Reading::MorningAndEvening)
            .unwrap();
        let mut read = measured(|s| -COOLING_K_M * s.position.height_m);
        read.insert(station.number, Series::from([(6, 2.0), (18, 5.0)]));
        let region = Region::new(read);
        let series = region.at_station(station.number).unwrap();
        let at = |hour: Hour| series.get(&hour).copied();
        assert_eq!(series.len(), 13);
        assert!((at(6).unwrap() - 2.0).abs() < 1e-9);
        assert!((at(12).unwrap() - 3.5).abs() < 1e-9);
        assert!((at(18).unwrap() - 5.0).abs() < 1e-9);
        assert_eq!(at(19), None);
    }

    #[test]
    fn an_outage_is_filled_from_the_stations_around() {
        let mut read = measured(|_| 5.0);
        let station = &STATIONS[0];
        read.insert(station.number, constant(3.0, 0..48));
        read.get_mut(&station.number).unwrap().remove(&10);
        let region = Region::new(read);
        let series = region.at_station(station.number).unwrap();
        assert!((series[&10] - 3.0).abs() < 1e-9);
    }

    #[test]
    fn an_hour_that_every_station_lacks_is_left_out() {
        let mut read = measured(|_| 5.0);
        for series in read.values_mut() {
            series.remove(&10);
        }
        let place = Position {
            latitude_deg: 59.5,
            longitude_deg: 16.0,
            height_m: 0.0,
        };
        assert!(!Region::new(read).around(&place).0.contains_key(&10));
    }
}
