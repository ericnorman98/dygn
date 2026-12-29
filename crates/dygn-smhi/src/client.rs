//! Reads hourly series and the lists of stations.

use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Days, NaiveDate, NaiveDateTime, Utc};
use serde::Deserialize;
use thiserror::Error;
use ureq::tls::{RootCerts, TlsConfig};

use crate::series::Series;

const STATIONS_URL: &str = "https://opendata-download-metobs.smhi.se/api/version/1.0/parameter";
const RADIATION_URL: &str =
    "https://opendata-download-metanalys.smhi.se/api/category/strang1g/version/1/geotype/point";
const KM_PER_DEGREE: f64 = 111.2;

#[derive(Debug, Error)]
pub enum SmhiError {
    #[error("GET {url}")]
    Request {
        url: String,
        #[source]
        source: Box<ureq::Error>,
    },
    #[error("{url}: {problem}")]
    Unreadable { url: String, problem: String },
    /// No station near the place has measured this during the whole period.
    #[error("no station within reach has measured {0:?}")]
    NotMeasured(Observation),
    #[error("the radiation model lacks hours of {0}")]
    NoRadiation(i32),
}

/// The number is SMHI's own for the quantity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Observation {
    Temperature = 1,
    WindDirection = 3,
    WindSpeed = 4,
    GlobalRadiation = 11,
    DewPoint = 39,
}

#[derive(Clone, Copy, Debug)]
pub enum Radiation {
    GlobalHorizontal = 117,
    DirectNormal = 118,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Position {
    pub latitude_deg: f64,
    pub longitude_deg: f64,
}

impl Position {
    /// Good enough for the distances between a place and its nearest stations.
    pub fn distance_km(&self, other: &Self) -> f64 {
        let middle = f64::midpoint(self.latitude_deg, other.latitude_deg).to_radians();
        let north = self.latitude_deg - other.latitude_deg;
        let east = (self.longitude_deg - other.longitude_deg) * middle.cos();
        north.hypot(east) * KM_PER_DEGREE
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Station {
    pub number: u32,
    pub name: String,
    pub position: Position,
    pub from: DateTime<Utc>,
    pub to: DateTime<Utc>,
}

#[derive(Deserialize)]
struct StationList {
    station: Vec<StationRow>,
}

#[derive(Deserialize)]
struct StationRow {
    id: u32,
    name: String,
    latitude: f64,
    longitude: f64,
    /// Milliseconds since 1970.
    from: i64,
    to: i64,
}

#[derive(Deserialize)]
struct RadiationValue {
    date_time: DateTime<Utc>,
    value: f64,
}

pub struct Client {
    agent: ureq::Agent,
}

impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}

impl Client {
    pub fn new() -> Self {
        let tls = TlsConfig::builder()
            .root_certs(RootCerts::PlatformVerifier)
            .unversioned_rustls_crypto_provider(Arc::new(
                rustls::crypto::aws_lc_rs::default_provider(),
            ))
            .build();
        let config = ureq::Agent::config_builder()
            .tls_config(tls)
            .timeout_global(Some(Duration::from_secs(120)))
            .build();
        Self {
            agent: config.into(),
        }
    }

    pub fn get(&self, url: &str) -> Result<String, SmhiError> {
        let read = || -> Result<String, ureq::Error> {
            self.agent
                .get(url)
                .call()?
                .body_mut()
                .with_config()
                .limit(100 * 1024 * 1024)
                .read_to_string()
        };
        read().map_err(|source| SmhiError::Request {
            url: url.to_owned(),
            source: Box::new(source),
        })
    }

    /// Every station that has ever measured the quantity.
    pub fn stations(&self, kind: Observation) -> Result<Vec<Station>, SmhiError> {
        let url = format!("{STATIONS_URL}/{}.json", kind as u32);
        parse_stations(&self.get(&url)?).map_err(unreadable(&url))
    }

    /// The checked values of a station. They end about three months ago.
    pub fn observations(&self, station: u32, kind: Observation) -> Result<Series, SmhiError> {
        let url = format!(
            "{STATIONS_URL}/{}/station/{station}/period/corrected-archive/data.csv",
            kind as u32
        );
        parse_observations(&self.get(&url)?).map_err(unreadable(&url))
    }

    /// The modelled radiation of a year and some days on both sides of it, as far as it has come.
    pub fn radiation(
        &self,
        place: Position,
        kind: Radiation,
        year: i32,
        days_around: u64,
    ) -> Result<Series, SmhiError> {
        // The end date only includes its first hour, so the year ends with the next New Year.
        let new_year = |year| NaiveDate::from_ymd_opt(year, 1, 1);
        let from = new_year(year).and_then(|day| day.checked_sub_days(Days::new(days_around)));
        let to = new_year(year + 1).and_then(|day| day.checked_add_days(Days::new(days_around)));
        let (Some(from), Some(to)) = (from, to) else {
            return Err(SmhiError::NoRadiation(year));
        };
        let url = format!(
            "{RADIATION_URL}/lon/{}/lat/{}/parameter/{}/data.json?from={from}&to={to}&interval=hourly",
            place.longitude_deg, place.latitude_deg, kind as u32,
        );
        let values: Vec<RadiationValue> = serde_json::from_str(&self.get(&url)?)
            .map_err(|error| unreadable(&url)(error.to_string()))?;
        // STRÅNG marks a missing hour with a negative value.
        Ok(values
            .into_iter()
            .filter(|v| v.value >= 0.0)
            .map(|v| (v.date_time.timestamp().div_euclid(3600), v.value))
            .collect())
    }
}

fn unreadable(url: &str) -> impl Fn(String) -> SmhiError {
    let url = url.to_owned();
    move |problem| SmhiError::Unreadable {
        url: url.clone(),
        problem,
    }
}

fn parse_stations(json: &str) -> Result<Vec<Station>, String> {
    let list: StationList = serde_json::from_str(json).map_err(|error| error.to_string())?;
    let stations = list.station.into_iter().map(|row| {
        let time = |milliseconds: i64| {
            DateTime::from_timestamp_millis(milliseconds)
                .ok_or_else(|| format!("station {} has an impossible time", row.id))
        };
        Ok(Station {
            number: row.id,
            from: time(row.from)?,
            to: time(row.to)?,
            name: row.name,
            position: Position {
                latitude_deg: row.latitude,
                longitude_deg: row.longitude,
            },
        })
    });
    stations.collect()
}

fn parse_observations(csv: &str) -> Result<Series, String> {
    let mut rows = csv
        .lines()
        .skip_while(|line| !line.starts_with("Datum;Tid (UTC)"));
    if rows.next().is_none() {
        return Err("the file has no table of hourly values".to_owned());
    }
    let mut series = Series::new();
    for row in rows.filter(|row| !row.trim().is_empty()) {
        let mut cells = row.split(';');
        let (Some(date), Some(time), Some(value)) = (cells.next(), cells.next(), cells.next())
        else {
            return Err(format!("unexpected row: {row}"));
        };
        let instant = NaiveDateTime::parse_from_str(&format!("{date} {time}"), "%Y-%m-%d %H:%M:%S")
            .map_err(|_| format!("unexpected time in row: {row}"))?;
        let value: f64 = value
            .parse()
            .map_err(|_| format!("unexpected value in row: {row}"))?;
        series.insert(instant.and_utc().timestamp().div_euclid(3600), value);
    }
    Ok(series)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test may stop where it fails")]
mod tests {
    use super::*;

    #[test]
    fn reads_hourly_values_after_the_station_header() {
        let csv = "Stationsnamn;Stationsnummer\nX;1\n\nDatum;Tid (UTC);Lufttemperatur;Kvalitet;;Tidsutsnitt:\n1970-01-01;01:00:00;-3.5;G;;note\n1970-01-02;00:00:00;2.0;Y\n";
        let series = parse_observations(csv).unwrap();
        assert_eq!(series, Series::from([(1, -3.5), (24, 2.0)]));
    }

    #[test]
    fn rejects_a_file_without_the_table() {
        assert!(parse_observations("Stationsnamn\nX\n").is_err());
        assert!(parse_observations("Datum;Tid (UTC);T\n1970-01-01;01:00:00;x\n").is_err());
        assert!(parse_observations("Datum;Tid (UTC);T\nigår;01:00:00;1\n").is_err());
    }

    #[test]
    fn reads_where_the_stations_are_and_when_they_measured() {
        let json = r#"{"station": [{"id": 1, "name": "A", "latitude": 59.0, "longitude": 15.0,
            "height": 3.0, "from": 0, "to": 86400000, "active": true}]}"#;
        let stations = parse_stations(json).unwrap();
        assert_eq!(stations[0].name, "A");
        assert_eq!((stations[0].to - stations[0].from).num_hours(), 24);
        assert!(parse_stations("{}").is_err());
    }

    #[test]
    fn a_degree_of_longitude_is_half_as_long_at_60_degrees() {
        let at = |latitude_deg, longitude_deg| Position {
            latitude_deg,
            longitude_deg,
        };
        let north = at(60.0, 15.0).distance_km(&at(61.0, 15.0));
        let east = at(60.0, 15.0).distance_km(&at(60.0, 16.0));
        assert!((north - 111.2).abs() < 1e-9 && (east - 55.6).abs() < 1e-9);
    }
}
