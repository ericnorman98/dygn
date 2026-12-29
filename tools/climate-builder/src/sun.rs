//! Corrects the radiation of SMHI's model STRÅNG with what SMHI's sun stations measured.
//!
//! Over a year the model has given up to a fifth too little or too much, and differently in
//! different years, so the most typical month can't be found before that is put right. The model
//! is close in clear weather and wrong about how cloudy it is. Therefore the clearness of every
//! hour is changed, until the month holds as much sun as the stations around tell.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;
use std::thread;

use anyhow::{Context, Result, anyhow};
use dygn_core::{HOURS_PER_YEAR, MONTH_DAYS};
use dygn_smhi::series::hours_of_month;
use dygn_smhi::{Client, Observation, Position, Radiation, Series, Station};

/// The sun stations with measurements from most of the years. Those in the mountains and farthest
/// out at sea are left out, as they have other clouds than any of the places.
const STATIONS: [u32; 14] = [
    53445, 64565, 68545, 71415, 78645, 81525, 86655, 93235, 98735, 105_285, 134_615, 140_615,
    162_015, 180_025,
];
const STATIONS_AT_A_TIME: usize = 4;
/// A month with fewer of its hours measured isn't compared.
const LEAST_MEASURED: f64 = 0.9;
/// In midwinter in the north a few watts more or less make a large share.
const SHARES: RangeInclusive<f64> = 0.5..=2.0;
/// Days before and after with nearly the same height of the sun.
const DAYS_AROUND: usize = 5;

/// The sun of a month on level ground, over the hours that both know.
#[derive(Clone, Copy)]
struct Sums {
    measured: f64,
    modelled: f64,
}

struct SunStation {
    name: String,
    position: Position,
    months: BTreeMap<(i32, u32), Sums>,
}

pub struct SunStations(Vec<SunStation>);

/// How far the model lands from what a station measured over a year, in percent (root mean square),
/// as it is and when it is corrected with the other stations.
pub struct Miss {
    pub station: String,
    pub model: f64,
    pub corrected: f64,
}

/// The mean of what the stations tell, where near ones count for more.
fn share_at<'a>(
    stations: impl Iterator<Item = &'a SunStation>,
    place: Position,
    month: (i32, u32),
) -> Option<f64> {
    let (mut weights, mut sum) = (0.0, 0.0);
    for station in stations {
        let Some(sums) = station.months.get(&month) else {
            continue;
        };
        let weight = station.position.distance_km(&place).max(1.0).powi(-2);
        weights += weight;
        sum += weight * (sums.measured / sums.modelled).clamp(*SHARES.start(), *SHARES.end());
    }
    (weights > 0.0).then_some(sum / weights)
}

fn compared(measured: &Series, modelled: &Series, (year, month): (i32, u32)) -> Option<Sums> {
    let hours: Vec<_> = hours_of_month(year, month)?.collect();
    let both = hours
        .iter()
        .filter_map(|hour| Some((measured.get(hour)?.max(0.0), *modelled.get(hour)?)));
    let (mut count, mut sums) = (
        0,
        Sums {
            measured: 0.0,
            modelled: 0.0,
        },
    );
    for (measured, modelled) in both {
        count += 1;
        sums.measured += measured;
        sums.modelled += modelled;
    }
    let is_whole = f64::from(count) >= LEAST_MEASURED * hours.len() as f64;
    (is_whole && sums.modelled > 0.0).then_some(sums)
}

fn fetch_station(
    client: &Client,
    station: &Station,
    years: RangeInclusive<i32>,
) -> Result<SunStation> {
    let measured = client.observations(station.number, Observation::GlobalRadiation)?;
    let mut modelled = Series::new();
    // The first hour of a Swedish year belongs to the year before in UTC.
    for year in years.start() - 1..=*years.end() {
        modelled.extend(client.radiation(
            station.position,
            Radiation::GlobalHorizontal,
            year,
            0,
        )?);
    }
    let months = years
        .flat_map(|year| (1..=12).map(move |month| (year, month)))
        .filter_map(|month| Some((month, compared(&measured, &modelled, month)?)));
    Ok(SunStation {
        name: station.name.clone(),
        position: station.position,
        months: months.collect(),
    })
}

impl SunStations {
    pub fn fetch(client: &Client, years: &RangeInclusive<i32>) -> Result<Self> {
        let known = client.stations(Observation::GlobalRadiation)?;
        let find = |number| {
            let station = known.iter().find(|station| station.number == number);
            station.with_context(|| format!("no sun station {number}"))
        };
        let wanted = STATIONS.map(find).into_iter().collect::<Result<Vec<_>>>()?;
        let mut stations = Vec::new();
        for group in wanted.chunks(STATIONS_AT_A_TIME) {
            let fetched: Result<Vec<_>> = thread::scope(|scope| {
                let running: Vec<_> = group
                    .iter()
                    .map(|station| scope.spawn(|| fetch_station(client, station, years.clone())))
                    .collect();
                running
                    .into_iter()
                    .map(|t| {
                        t.join()
                            .unwrap_or_else(|_| Err(anyhow!("the thread panicked")))
                    })
                    .collect()
            });
            stations.extend(fetched?);
        }
        Ok(Self(stations))
    }

    /// The sun of a month at a place, as a share of what the model gives.
    pub fn share(&self, place: Position, month: (i32, u32)) -> Option<f64> {
        share_at(self.0.iter(), place, month)
    }

    /// Hides one station at a time and corrects the model there with the others.
    pub fn check(&self) -> Vec<Miss> {
        let miss = |hidden: &SunStation| {
            let (mut model, mut corrected, mut years) = (0.0, 0.0, 0);
            let known: BTreeSet<i32> = hidden.months.keys().map(|(year, _)| *year).collect();
            for year in known {
                let months: Option<Vec<_>> = (1..=12)
                    .map(|month| {
                        let sums = hidden.months.get(&(year, month))?;
                        let others = self.0.iter().filter(|s| s.name != hidden.name);
                        let share = share_at(others, hidden.position, (year, month))?;
                        Some((sums.measured, sums.modelled, sums.modelled * share))
                    })
                    .collect();
                let Some(months) = months else { continue };
                let measured: f64 = months.iter().map(|m| m.0).sum();
                let off = |sum: f64| (100.0 * (sum / measured - 1.0)).powi(2);
                model += off(months.iter().map(|m| m.1).sum());
                corrected += off(months.iter().map(|m| m.2).sum());
                years += 1;
            }
            let mean = |sum: f64| (sum / f64::from(years)).sqrt();
            Miss {
                station: hidden.name.clone(),
                model: mean(model),
                corrected: mean(corrected),
            }
        };
        self.0.iter().map(miss).collect()
    }
}

/// The most that the model has given in each hour of the year, on any of the days around.
fn clearest(series: &Series, years: &RangeInclusive<i32>) -> Vec<f64> {
    let mut highest = vec![0.0_f64; HOURS_PER_YEAR];
    for year in years.clone() {
        let hours = (1..=12).filter_map(|month| hours_of_month(year, month));
        for (highest, hour) in highest.iter_mut().zip(hours.flatten()) {
            *highest = highest.max(series.get(&hour).copied().unwrap_or_default());
        }
    }
    let around = |hour: usize| {
        (0..=2 * DAYS_AROUND)
            .map(|day| (hour + HOURS_PER_YEAR + day * 24 - DAYS_AROUND * 24) % HOURS_PER_YEAR)
            .map(|hour| highest[hour])
            .fold(0.0, f64::max)
    };
    (0..HOURS_PER_YEAR).map(around).collect()
}

/// Dark hours stay dark and clear hours clear. With an exponent below 1 the others get clearer.
fn with_clearness(value: f64, clearest: f64, exponent: f64) -> f64 {
    if clearest > 0.0 {
        clearest * (value / clearest).powf(exponent)
    } else {
        0.0
    }
}

/// The exponent that gives a month this share of its sun.
fn exponent(values: &[(f64, f64)], share: f64) -> f64 {
    let sum = |exponent: f64| -> f64 {
        let hours = values.iter();
        hours
            .map(|(value, clearest)| with_clearness(*value, *clearest, exponent))
            .sum()
    };
    let wanted = share * sum(1.0);
    let (mut low, mut high) = (0.1_f64, 10.0_f64);
    for _ in 0..40 {
        let middle = (low * high).sqrt();
        if sum(middle) > wanted {
            low = middle;
        } else {
            high = middle;
        }
    }
    (low * high).sqrt()
}

/// Corrects the radiation on level ground and straight from the sun. `share` tells how much of a
/// month's sun there should have been.
pub fn correct(
    global: &mut Series,
    direct: &mut Series,
    years: &RangeInclusive<i32>,
    share: impl Fn((i32, u32)) -> Option<f64>,
) -> Result<()> {
    let clearest = [&*global, &*direct].map(|series| clearest(series, years));
    for year in years.clone() {
        let mut first = 0;
        for (month, days) in (1..).zip(MONTH_DAYS) {
            let hours = hours_of_month(year, month).context("no such month")?;
            let hours: Vec<_> = hours.zip(first..).collect();
            first += days * 24;
            let share = share((year, month))
                .with_context(|| format!("no sun station measured {year}-{month}"))?;
            let level: Vec<(f64, f64)> = hours
                .iter()
                .filter_map(|(hour, of_year)| Some((*global.get(hour)?, clearest[0][*of_year])))
                .collect();
            let exponent = exponent(&level, share);
            for (series, clearest) in [&mut *global, &mut *direct].into_iter().zip(&clearest) {
                for (hour, of_year) in &hours {
                    if let Some(value) = series.get_mut(hour) {
                        *value = with_clearness(*value, clearest[*of_year], exponent);
                    }
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(latitude_deg: f64) -> Position {
        Position {
            latitude_deg,
            longitude_deg: 15.0,
        }
    }

    fn station(name: &str, latitude_deg: f64, share: f64) -> SunStation {
        let sums = Sums {
            measured: share * 100.0,
            modelled: 100.0,
        };
        SunStation {
            name: name.to_owned(),
            position: at(latitude_deg),
            months: (1..=12).map(|month| ((2020, month), sums)).collect(),
        }
    }

    #[test]
    fn the_nearest_station_counts_the_most() {
        let stations = SunStations(vec![station("A", 60.0, 1.2), station("B", 63.0, 0.9)]);
        let share = |latitude_deg| stations.share(at(latitude_deg), (2020, 6)).unwrap();
        assert!((share(60.0) - 1.2).abs() < 0.001);
        assert!((share(61.5) - 1.05).abs() < 1e-9);
        // Twice as far away counts for a quarter.
        assert!((share(61.0) - (4.0 * 1.2 + 0.9) / 5.0).abs() < 1e-9);
        assert_eq!(stations.share(at(60.0), (2021, 6)), None);
    }

    #[test]
    fn a_hidden_station_is_judged_by_the_others() {
        let stations = SunStations(vec![station("A", 60.0, 1.25), station("B", 63.0, 1.0)]);
        let misses = stations.check();
        assert!((misses[0].model - 20.0).abs() < 1e-9);
        assert!((misses[0].corrected - 20.0).abs() < 1e-9);
        assert!(misses[1].model.abs() < 1e-9);
        assert!((misses[1].corrected - 25.0).abs() < 1e-9);
    }

    /// Every other day is clear and the days between are cloudy, with 12 hours of sun.
    fn two_years() -> (Series, Series) {
        let (mut global, mut direct) = (Series::new(), Series::new());
        for year in 2020..=2021 {
            for month in 1..=12 {
                for (index, hour) in hours_of_month(year, month).unwrap().enumerate() {
                    let is_light = (6..18).contains(&(index % 24));
                    let is_clear = index / 24 % 2 == 0;
                    let (level, straight) = match (is_light, is_clear) {
                        (false, _) => (0.0, 0.0),
                        (true, true) => (500.0, 800.0),
                        (true, false) => (200.0, 100.0),
                    };
                    global.insert(hour, level);
                    direct.insert(hour, straight);
                }
            }
        }
        (global, direct)
    }

    #[test]
    fn a_corrected_month_has_the_sun_it_should_and_clear_hours_stay_clear() {
        let (before, _) = two_years();
        let (mut global, mut direct) = two_years();
        let wanted = |(year, month)| match (year, month) {
            (2020, 6) => Some(1.1),
            (2021, 6) => Some(0.9),
            _ => Some(1.0),
        };
        correct(&mut global, &mut direct, &(2020..=2021), wanted).unwrap();
        let sum = |series: &Series, year, month| -> f64 {
            let hours = hours_of_month(year, month).unwrap();
            hours.map(|hour| series[&hour]).sum()
        };
        for (month, share) in [((2020, 6), 1.1), ((2021, 6), 0.9), ((2021, 7), 1.0)] {
            let found = sum(&global, month.0, month.1) / sum(&before, month.0, month.1);
            assert!((found - share).abs() < 1e-6, "{month:?} {found}");
        }
        let june: Vec<_> = hours_of_month(2020, 6).unwrap().collect();
        let (night, clear, cloudy) = (june[0], june[12], june[36]);
        assert_eq!((global[&night], direct[&night]), (0.0, 0.0));
        assert!((global[&clear] - 500.0).abs() < 1e-9 && (direct[&clear] - 800.0).abs() < 1e-9);
        assert!(global[&cloudy] > 200.0 && direct[&cloudy] > 100.0);
        assert!(correct(&mut global, &mut direct, &(2020..=2021), |_| None).is_err());
    }

    #[test]
    fn a_month_with_long_gaps_is_not_compared() {
        let (modelled, _) = two_years();
        let mut measured = modelled.clone();
        assert!(compared(&measured, &modelled, (2020, 3)).is_some());
        for hour in hours_of_month(2020, 3).unwrap().take(100) {
            measured.remove(&hour);
        }
        assert!(compared(&measured, &modelled, (2020, 3)).is_none());
    }
}
