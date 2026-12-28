//! Builds the weather in `crates/dygn-core/data`:
//!
//! - `cargo run --release -p climate-builder` writes every place, and with names only those:
//!   `... -- vasteras koping`
//! - `... -- design` writes the design winter temperatures
//! - `... -- check` hides one station at a time and shows how close the others come

mod design;
mod places;
mod smhi;
mod temperature;
mod typical_year;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::thread;

use anyhow::{Context, Result, anyhow, ensure};

use places::{PLACES, Place, Position, STATIONS, Station, Temperature};
use smhi::{Client, Observation, Radiation, Series};
use temperature::{Region, hourly_neighbours};
use typical_year::{Record, build};

const FIRST_YEAR: i32 = 2006;
/// The stations around Västmanland have all measured every hour since the autumn of 2009.
const FIRST_YEAR_AROUND: i32 = 2010;
const LAST_YEAR: i32 = 2025;
/// SMHI's servers are shared, so only a few places are fetched at a time.
const PLACES_AT_A_TIME: usize = 4;

/// The temperature of a place, and words on where it comes from.
fn temperature(
    client: &Client,
    region: Option<&Region>,
    place: &Place,
) -> Result<(Series, String)> {
    let numbers = |stations: Vec<&Station>| {
        let mut numbers: Vec<String> = stations.iter().map(|s| s.number.to_string()).collect();
        let last = numbers.pop().unwrap_or_default();
        format!("{} och {last}", numbers.join(", "))
    };
    let region = || region.context("the stations around Västmanland weren't fetched");
    match place.temperature {
        Temperature::Measured => Ok((
            client.observations(place.station, Observation::Temperature)?,
            format!("SMHI station {}", place.station),
        )),
        Temperature::MorningAndEvening(number) => {
            let station = STATIONS
                .iter()
                .find(|station| station.number == number)
                .with_context(|| format!("no station {number}"))?;
            let series = region()?.at_station(number).context("no temperature")?;
            Ok((
                series.clone(),
                format!(
                    "SMHI station {number} morgon och kväll, däremellan stationerna {}. Vind från station {}",
                    numbers(hourly_neighbours(station)),
                    place.station
                ),
            ))
        }
        Temperature::Around { height_m } => {
            let (series, stations) = region()?.around(&Position {
                latitude_deg: place.latitude_deg,
                longitude_deg: place.longitude_deg,
                height_m,
            });
            Ok((
                series,
                format!(
                    "Temperatur beräknad från SMHI:s stationer {} för {height_m:.0} m ö.h. Vind från station {}",
                    numbers(stations),
                    place.station
                ),
            ))
        }
    }
}

fn first_year(place: &Place) -> i32 {
    match place.temperature {
        Temperature::Measured => FIRST_YEAR,
        Temperature::MorningAndEvening(_) | Temperature::Around { .. } => FIRST_YEAR_AROUND,
    }
}

fn fetch(client: &Client, place: &Place, temperature: Series) -> Result<Record> {
    let radiation = |kind: Radiation| -> Result<Series> {
        let mut all = Series::new();
        for year in first_year(place) - 1..=LAST_YEAR {
            all.extend(client.radiation(place, kind, year)?);
        }
        Ok(all)
    };
    Ok(Record {
        temperature,
        wind_speed: client.observations(place.station, Observation::WindSpeed)?,
        wind_direction: client.observations(place.station, Observation::WindDirection)?,
        global_horizontal: radiation(Radiation::GlobalHorizontal)?,
        direct_normal: radiation(Radiation::DirectNormal)?,
    })
}

fn write_place(
    client: &Client,
    region: Option<&Region>,
    place: &Place,
    directory: &Path,
) -> Result<String> {
    let (temperature, origin) = temperature(client, region, place)?;
    let record = fetch(client, place, temperature)?;
    let first_year = first_year(place);
    let year = build(&record, first_year..=LAST_YEAR)?;

    let join = |values: &mut dyn Iterator<Item = String>| values.collect::<Vec<_>>().join(";");
    let mut csv = String::new();
    writeln!(csv, "name;{}", place.name)?;
    writeln!(csv, "latitude_deg;{}", place.latitude_deg)?;
    writeln!(csv, "longitude_deg;{}", place.longitude_deg)?;
    writeln!(
        csv,
        "source;{origin} och STRÅNG {first_year}–{LAST_YEAR}, bearbetat till ett typår"
    )?;
    writeln!(
        csv,
        "chosen_years;{}",
        join(&mut year.chosen_years.iter().map(i32::to_string))
    )?;
    writeln!(
        csv,
        "temperature_c;wind_speed_m_s;wind_direction_deg;global_horizontal_w_m2;direct_normal_w_m2"
    )?;
    for hour in &year.hours {
        writeln!(
            csv,
            "{:.1};{:.1};{:.0};{:.0};{:.0}",
            hour.temperature_c,
            hour.wind_speed_m_s,
            hour.wind_direction_deg,
            hour.global_horizontal_w_m2,
            hour.direct_normal_w_m2
        )?;
    }
    let path = directory.join(format!("{}.csv", place.id));
    std::fs::write(&path, csv).with_context(|| format!("write {}", path.display()))?;

    let count = year.hours.len() as f64;
    let mean = year.hours.iter().map(|h| h.temperature_c).sum::<f64>() / count;
    let global = year
        .hours
        .iter()
        .map(|h| h.global_horizontal_w_m2)
        .sum::<f64>()
        / 1000.0;
    Ok(format!(
        "{:<15} mean {mean:5.1} C  global {global:5.0} kWh/m2  years {:?}",
        place.name, year.chosen_years
    ))
}

#[expect(clippy::print_stdout, reason = "a command-line tool reports on stdout")]
fn write_places(client: &Client, places: &[&Place], directory: &Path) -> Result<()> {
    let is_measured = |place: &&Place| place.temperature == Temperature::Measured;
    let region = if places.iter().all(is_measured) {
        None
    } else {
        Some(Region::fetch(client)?)
    };
    let mut failures = 0;
    for group in places.chunks(PLACES_AT_A_TIME) {
        let results: Vec<_> = thread::scope(|scope| {
            let running: Vec<_> = group
                .iter()
                .map(|place| scope.spawn(|| write_place(client, region.as_ref(), place, directory)))
                .collect();
            running
                .into_iter()
                .map(|t| {
                    t.join()
                        .unwrap_or_else(|_| Err(anyhow!("the thread panicked")))
                })
                .collect()
        });
        for (place, result) in group.iter().zip(results) {
            match result {
                Ok(summary) => println!("{summary}"),
                Err(error) => {
                    failures += 1;
                    println!("{:<15} FAILED: {error:#}", place.name);
                }
            }
        }
    }
    ensure!(failures == 0, "{failures} places failed");
    Ok(())
}

#[expect(clippy::print_stdout, reason = "a command-line tool reports on stdout")]
fn check(client: &Client) -> Result<()> {
    let region = Region::fetch(client)?;
    for miss in temperature::check(&region) {
        println!(
            "{:<13} mean {:+.2} K  heating degree hours {:+.1} %",
            miss.station, miss.mean_k, miss.degree_hours_percent
        );
    }
    Ok(())
}

fn main() -> Result<()> {
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../crates/dygn-core/data");
    let client = Client::new();
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["check"] => check(&client),
        ["design"] => {
            let municipalities = std::fs::read_to_string(data.join("municipalities.csv"))?;
            std::fs::write(
                data.join("dvut.csv"),
                design::table(&client, &municipalities)?,
            )?;
            Ok(())
        }
        ref ids => {
            let places: Vec<&Place> = PLACES
                .iter()
                .filter(|place| ids.is_empty() || ids.contains(&place.id))
                .collect();
            ensure!(ids.len() <= places.len(), "no such place among {ids:?}");
            write_places(&client, &places, &data.join("climate"))
        }
    }
}
