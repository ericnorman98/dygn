//! Finds the nearest station that has measured something during a certain month.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use crate::client::{Client, Observation, Position, SmhiError, Station};
use crate::series::{Hour, Series, hours_of_month};

/// Farther away the weather is another.
const REACH_KM: f64 = 120.0;

/// SMHI checks what the stations send for about three months before it is given out. When this many
/// stations near a place have nothing yet, those farther away don't either.
const ENOUGH_WITHOUT: usize = 3;

/// A quantity during a month, from one station.
pub struct Month {
    pub values: Vec<f64>,
    pub station: u32,
    /// The hours that the station lacks, and that have got their value from those around them.
    pub filled: Vec<Hour>,
}

/// One quantity at every station. A series is only fetched once.
pub struct Measured<'a> {
    client: &'a Client,
    kind: Observation,
    stations: Vec<Station>,
    read: Mutex<HashMap<u32, Arc<Series>>>,
}

impl<'a> Measured<'a> {
    pub fn new(client: &'a Client, kind: Observation) -> Result<Self, SmhiError> {
        Ok(Self {
            stations: client.stations(kind)?,
            client,
            kind,
            read: Mutex::default(),
        })
    }

    /// A station that never measured this has an empty series.
    fn read(&self, station: u32) -> Result<Arc<Series>, SmhiError> {
        let known = |series: &HashMap<u32, Arc<Series>>| series.get(&station).cloned();
        let locked = || self.read.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(series) = known(&locked()) {
            return Ok(series);
        }
        // Fetched without the lock, so that other places can go on meanwhile.
        let series = match self.client.observations(station, self.kind) {
            Err(SmhiError::Request { source, .. })
                if matches!(*source, ureq::Error::StatusCode(404)) =>
            {
                Series::new()
            }
            fetched => fetched?,
        };
        let series = Arc::new(series);
        locked().insert(station, Arc::clone(&series));
        Ok(series)
    }

    /// The values that `value_at` finds for a whole month, at the nearest station that has them all.
    pub fn month(
        &self,
        place: Position,
        year: i32,
        month: u32,
        value_at: impl Fn(&Series, Hour) -> Option<f64>,
    ) -> Result<Month, SmhiError> {
        let mut without = 0;
        let hours: Vec<Hour> = hours_of_month(year, month).into_iter().flatten().collect();
        for station in in_order(&self.stations, place, &hours) {
            let series = self.read(station.number)?;
            let values: Option<Vec<f64>> = hours.iter().map(|h| value_at(&series, *h)).collect();
            if let Some(values) = values {
                return Ok(Month {
                    values,
                    station: station.number,
                    filled: hours
                        .iter()
                        .copied()
                        .filter(|hour| !series.contains_key(hour))
                        .collect(),
                });
            }
            if series.keys().max() < hours.first() && !series.is_empty() {
                without += 1;
                if without == ENOUGH_WITHOUT {
                    break;
                }
            }
        }
        Err(SmhiError::NotMeasured(self.kind))
    }
}

/// The stations within reach that were open during the hours, nearest first.
fn in_order<'s>(stations: &'s [Station], place: Position, hours: &[Hour]) -> Vec<&'s Station> {
    let (Some(first), Some(last)) = (hours.first(), hours.last()) else {
        return Vec::new();
    };
    let distance_km = |station: &Station| place.distance_km(&station.position);
    let mut found: Vec<&Station> = stations
        .iter()
        .filter(|s| s.from.timestamp() <= first * 3600 && last * 3600 <= s.to.timestamp())
        .filter(|s| distance_km(s) <= REACH_KM)
        .collect();
    found.sort_by(|a, b| distance_km(a).total_cmp(&distance_km(b)));
    found
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test may stop where it fails")]
mod tests {
    use chrono::DateTime;

    use super::*;
    use crate::series::interpolated;

    /// Stations at growing distances, with what each of them has measured.
    fn measured(client: &Client, series: Vec<Series>) -> Measured<'_> {
        let stations = (0..series.len() as u32).map(|number| Station {
            number,
            name: String::new(),
            position: Position {
                latitude_deg: 59.0 + 0.1 * f64::from(number),
                longitude_deg: 15.0,
            },
            from: DateTime::UNIX_EPOCH,
            to: DateTime::from_timestamp(4_000_000_000, 0).unwrap(),
        });
        Measured {
            client,
            kind: Observation::Temperature,
            stations: stations.collect(),
            read: Mutex::new((0..).zip(series.into_iter().map(Arc::new)).collect()),
        }
    }

    const PLACE: Position = Position {
        latitude_deg: 59.0,
        longitude_deg: 15.0,
    };

    #[test]
    fn a_month_tells_where_it_comes_from_and_what_was_filled() {
        let client = Client::new();
        let hours: Vec<Hour> = hours_of_month(2024, 6).unwrap().collect();
        let whole: Series = hours.iter().map(|hour| (*hour, 5.0)).collect();
        let mut gap = whole.clone();
        gap.retain(|hour, _| *hour != hours[10] && *hour != hours[11]);
        let mut hole = whole.clone();
        hole.retain(|hour, _| !hours[10..20].contains(hour));
        let month = |series: Vec<Series>| {
            let measured = measured(&client, series);
            measured.month(PLACE, 2024, 6, interpolated).unwrap()
        };
        let found = month(vec![hole.clone(), gap, whole.clone()]);
        assert_eq!((found.station, found.values.len()), (1, 720));
        assert_eq!(found.filled, hours[10..12]);
        let found = month(vec![hole, whole]);
        assert!(found.station == 1 && found.filled.is_empty());
    }

    #[test]
    fn a_month_that_is_not_checked_yet_does_not_read_every_station() {
        let client = Client::new();
        let of = |month| -> Series {
            let hours = hours_of_month(2024, month).unwrap();
            hours.map(|hour| (hour, 5.0)).collect()
        };
        let find = |series: Vec<Series>| {
            let measured = measured(&client, series);
            let found = measured.month(PLACE, 2024, 6, interpolated);
            found.map(|month| month.station)
        };
        // Stations that never measured this say nothing about the others.
        assert_eq!(
            find(vec![of(5), Series::new(), Series::new(), of(5), of(6)]).unwrap(),
            4
        );
        assert!(matches!(
            find(vec![of(5), of(5), of(5), of(6)]),
            Err(SmhiError::NotMeasured(Observation::Temperature))
        ));
    }

    #[test]
    fn the_nearest_open_station_comes_first_and_distant_ones_never() {
        let station = |number, latitude_deg, to_h: i64| Station {
            number,
            name: String::new(),
            position: Position {
                latitude_deg,
                longitude_deg: 15.0,
            },
            from: DateTime::from_timestamp(0, 0).unwrap(),
            to: DateTime::from_timestamp(to_h * 3600, 0).unwrap(),
        };
        let stations = [
            station(1, 59.5, 100),
            station(2, 59.1, 100),
            station(3, 59.0, 50),
            station(4, 61.0, 100),
        ];
        let place = Position {
            latitude_deg: 59.0,
            longitude_deg: 15.0,
        };
        let numbers = |hours: &[Hour]| -> Vec<u32> {
            let found = in_order(&stations, place, hours);
            found.iter().map(|s| s.number).collect()
        };
        assert_eq!(numbers(&[10, 100]), [2, 1]);
        assert_eq!(numbers(&[10, 50]), [3, 2, 1]);
        assert_eq!(numbers(&[]), [0; 0]);
    }
}
