//! Builds `crates/dygn-core/data/climate/*.csv`: `cargo run --release -p climate-builder`.

mod places;
mod smhi;
mod typical_year;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::thread;

use anyhow::{Context, Result, anyhow};

use places::{PLACES, Place};
use smhi::{Client, Observation, Radiation, Series};
use typical_year::{Record, build, design_temperatures};

const FIRST_YEAR: i32 = 2006;
const LAST_YEAR: i32 = 2025;
/// SMHI's servers are shared, so only a few places are fetched at a time.
const PLACES_AT_A_TIME: usize = 4;

fn fetch(client: &Client, place: &Place) -> Result<Record> {
    let radiation = |kind: Radiation| -> Result<Series> {
        let mut all = Series::new();
        for year in FIRST_YEAR - 1..=LAST_YEAR {
            all.extend(client.radiation(place, kind, year)?);
        }
        Ok(all)
    };
    Ok(Record {
        temperature: client.observations(place, Observation::Temperature)?,
        wind_speed: client.observations(place, Observation::WindSpeed)?,
        wind_direction: client.observations(place, Observation::WindDirection)?,
        global_horizontal: radiation(Radiation::GlobalHorizontal)?,
        direct_normal: radiation(Radiation::DirectNormal)?,
    })
}

fn write_place(client: &Client, place: &Place, directory: &Path) -> Result<String> {
    let record = fetch(client, place)?;
    let year = build(&record, FIRST_YEAR..=LAST_YEAR)?;
    let design = design_temperatures(&record.winter_days(FIRST_YEAR + 1..=LAST_YEAR))?;

    let join = |values: &mut dyn Iterator<Item = String>| values.collect::<Vec<_>>().join(";");
    let mut csv = String::new();
    writeln!(csv, "name;{}", place.name)?;
    writeln!(csv, "latitude_deg;{}", place.latitude_deg)?;
    writeln!(csv, "longitude_deg;{}", place.longitude_deg)?;
    writeln!(
        csv,
        "source;SMHI station {} och STRÅNG {FIRST_YEAR}–{LAST_YEAR}, bearbetat till ett typår",
        place.station
    )?;
    writeln!(
        csv,
        "chosen_years;{}",
        join(&mut year.chosen_years.iter().map(i32::to_string))
    )?;
    writeln!(
        csv,
        "design_temperatures_c;{}",
        join(&mut design.iter().map(|t| format!("{t:.1}")))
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
        "{:<11} mean {mean:5.1} C  global {global:5.0} kWh/m2  design 1 day {:5.1} C  years {:?}",
        place.name, design[0], year.chosen_years
    ))
}

#[expect(clippy::print_stdout, reason = "a command-line tool reports on stdout")]
fn main() -> Result<()> {
    let directory =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../crates/dygn-core/data/climate");
    let client = Client::new();
    let mut failures = 0;
    for group in PLACES.chunks(PLACES_AT_A_TIME) {
        let results: Vec<_> = thread::scope(|scope| {
            let running: Vec<_> = group
                .iter()
                .map(|place| scope.spawn(|| write_place(&client, place, &directory)))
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
                    println!("{:<11} FAILED: {error:#}", place.name);
                }
            }
        }
    }
    if failures > 0 {
        return Err(anyhow!("{failures} places failed"));
    }
    Ok(())
}
