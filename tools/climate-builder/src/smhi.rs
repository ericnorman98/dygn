//! Reads hourly series from SMHI's open data: station observations and the STRÅNG radiation model.

use std::collections::HashMap;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use chrono::{DateTime, NaiveDateTime, Utc};
use serde::Deserialize;

use crate::places::Place;

/// Hours since 1970-01-01 00:00 UTC.
pub type Hour = i64;
pub type Series = HashMap<Hour, f64>;

#[derive(Clone, Copy)]
pub enum Observation {
    Temperature = 1,
    WindDirection = 3,
    WindSpeed = 4,
}

#[derive(Clone, Copy)]
pub enum Radiation {
    GlobalHorizontal = 117,
    DirectNormal = 118,
}

pub struct Client {
    agent: ureq::Agent,
}

#[derive(Deserialize)]
struct RadiationValue {
    date_time: DateTime<Utc>,
    value: f64,
}

impl Client {
    pub fn new() -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(120)))
            .build();
        Self {
            agent: config.into(),
        }
    }

    fn get(&self, url: &str) -> Result<String> {
        self.agent
            .get(url)
            .call()
            .with_context(|| format!("GET {url}"))?
            .body_mut()
            .with_config()
            .limit(100 * 1024 * 1024)
            .read_to_string()
            .with_context(|| format!("read {url}"))
    }

    pub fn observations(&self, place: &Place, kind: Observation) -> Result<Series> {
        let url = format!(
            "https://opendata-download-metobs.smhi.se/api/version/1.0/parameter/{}/station/{}/period/corrected-archive/data.csv",
            kind as u32, place.station
        );
        parse_observations(&self.get(&url)?).with_context(|| format!("parse {url}"))
    }

    pub fn radiation(&self, place: &Place, kind: Radiation, year: i32) -> Result<Series> {
        // The end date only includes its first hour, so the year ends with the next New Year.
        let url = format!(
            "https://opendata-download-metanalys.smhi.se/api/category/strang1g/version/1/geotype/point/lon/{}/lat/{}/parameter/{}/data.json?from={year}-01-01&to={}-01-01&interval=hourly",
            place.longitude_deg,
            place.latitude_deg,
            kind as u32,
            year + 1
        );
        let values: Vec<RadiationValue> =
            serde_json::from_str(&self.get(&url)?).with_context(|| format!("parse {url}"))?;
        // STRÅNG marks a missing hour with a negative value.
        Ok(values
            .into_iter()
            .filter(|v| v.value >= 0.0)
            .map(|v| (v.date_time.timestamp().div_euclid(3600), v.value))
            .collect())
    }
}

fn parse_observations(csv: &str) -> Result<Series> {
    let mut rows = csv
        .lines()
        .skip_while(|line| !line.starts_with("Datum;Tid (UTC)"));
    if rows.next().is_none() {
        bail!("the file has no table of hourly values");
    }
    let mut series = Series::new();
    for row in rows.filter(|row| !row.trim().is_empty()) {
        let mut cells = row.split(';');
        let (Some(date), Some(time), Some(value)) = (cells.next(), cells.next(), cells.next())
        else {
            bail!("unexpected row: {row}");
        };
        let instant = NaiveDateTime::parse_from_str(&format!("{date} {time}"), "%Y-%m-%d %H:%M:%S")
            .with_context(|| format!("unexpected time in row: {row}"))?;
        let value: f64 = value
            .parse()
            .with_context(|| format!("unexpected value in row: {row}"))?;
        series.insert(instant.and_utc().timestamp().div_euclid(3600), value);
    }
    Ok(series)
}

#[cfg(test)]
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
    }
}
