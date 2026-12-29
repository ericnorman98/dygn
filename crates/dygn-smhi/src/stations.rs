//! Finds the nearest station that has measured something during a certain month.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use crate::client::{Client, Observation, Position, SmhiError, Station};
use crate::series::{Hour, Series, hours_of_month};

/// Farther away the weather is another.
const REACH_KM: f64 = 120.0;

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

    /// The values that `value_at` finds for a whole month at the nearest station that has them all,
    /// and the number of that station.
    pub fn month(
        &self,
        place: Position,
        year: i32,
        month: u32,
        value_at: impl Fn(&Series, Hour) -> Option<f64>,
    ) -> Result<(Vec<f64>, u32), SmhiError> {
        let hours: Vec<Hour> = hours_of_month(year, month).into_iter().flatten().collect();
        for station in in_order(&self.stations, place, &hours) {
            let series = self.read(station.number)?;
            let values: Option<Vec<f64>> = hours.iter().map(|h| value_at(&series, *h)).collect();
            if let Some(values) = values {
                return Ok((values, station.number));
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
