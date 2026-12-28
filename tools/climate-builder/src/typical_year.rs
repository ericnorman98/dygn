//! Puts a typical year together from many real years, month by month, after SS-EN ISO 15927-4:
//! the month whose daily means are distributed most like the long-term record is chosen, first on
//! temperature and radiation, then on wind among the three best. The standard also ranks humidity,
//! which is left out: the calculation doesn't use it, and most stations have measured it hourly for
//! only a few years.

use anyhow::{Context, Result, bail};
use chrono::NaiveDate;

use crate::smhi::{Hour, Series};

/// Swedish standard time is UTC+1. The files never use summer time.
const STANDARD_TIME_OFFSET_H: i64 = 1;
/// Longer gaps than this are not interpolated: the month is left out instead.
const LONGEST_FILLED_GAP_H: i64 = 6;
/// Hours on each side of a month change that are blended, so that no step appears.
const BLEND_H: usize = 8;
/// SS-EN ISO 15927-4 asks for at least ten years to choose from.
const FEWEST_YEARS: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weather {
    pub temperature_c: f64,
    pub wind_speed_m_s: f64,
    pub wind_direction_deg: f64,
    pub global_horizontal_w_m2: f64,
    pub direct_normal_w_m2: f64,
}

pub struct Record {
    pub temperature: Series,
    pub wind_speed: Series,
    pub wind_direction: Series,
    pub global_horizontal: Series,
    pub direct_normal: Series,
}

struct Month {
    year: i32,
    hours: Vec<Weather>,
}

pub struct TypicalYear {
    pub hours: Vec<Weather>,
    pub chosen_years: [i32; 12],
}

impl Record {
    fn at(&self, hour: Hour) -> Option<Weather> {
        Some(Weather {
            temperature_c: interpolated(&self.temperature, hour)?,
            wind_speed_m_s: interpolated(&self.wind_speed, hour)?,
            // A direction can't be interpolated across north, so the last known one is kept.
            wind_direction_deg: latest(&self.wind_direction, hour)?,
            global_horizontal_w_m2: interpolated(&self.global_horizontal, hour)?,
            direct_normal_w_m2: interpolated(&self.direct_normal, hour)?,
        })
    }

    fn month(&self, year: i32, month: u32) -> Option<Month> {
        let start = first_hour(year, month)?;
        let hours = (0..days_in_month(month) * 24)
            .map(|h| self.at(start + h))
            .collect::<Option<Vec<_>>>()?;
        Some(Month { year, hours })
    }
}

fn first_hour(year: i32, month: u32) -> Option<Hour> {
    let midnight = NaiveDate::from_ymd_opt(year, month, 1)?.and_hms_opt(0, 0, 0)?;
    Some(midnight.and_utc().timestamp().div_euclid(3600) - STANDARD_TIME_OFFSET_H)
}

/// 29 February is left out, so that every year has 8760 hours.
fn days_in_month(month: u32) -> i64 {
    match month {
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn interpolated(series: &Series, hour: Hour) -> Option<f64> {
    if let Some(value) = series.get(&hour) {
        return Some(*value);
    }
    let before = (1..=LONGEST_FILLED_GAP_H).find_map(|d| Some((d, *series.get(&(hour - d))?)))?;
    let after = (1..=LONGEST_FILLED_GAP_H).find_map(|d| Some((d, *series.get(&(hour + d))?)))?;
    if before.0 + after.0 - 1 > LONGEST_FILLED_GAP_H {
        return None;
    }
    let share = before.0 as f64 / (before.0 + after.0) as f64;
    Some(before.1 + (after.1 - before.1) * share)
}

fn latest(series: &Series, hour: Hour) -> Option<f64> {
    (0..=LONGEST_FILLED_GAP_H).find_map(|d| series.get(&(hour - d)).copied())
}

fn daily_means(month: &Month, value: fn(&Weather) -> f64) -> Vec<f64> {
    month
        .hours
        .chunks(24)
        .map(|day| day.iter().map(value).sum::<f64>() / day.len() as f64)
        .collect()
}

/// Finkelstein-Schafer statistic: how far a month's distribution lies from the long-term one.
fn distance(month: &[f64], all_sorted: &[f64]) -> f64 {
    let mut sorted = month.to_vec();
    sorted.sort_by(f64::total_cmp);
    let share_below =
        |v: f64| all_sorted.partition_point(|x| *x <= v) as f64 / (all_sorted.len() + 1) as f64;
    let steps = (sorted.len() + 1) as f64;
    sorted
        .iter()
        .enumerate()
        .map(|(i, v)| ((i + 1) as f64 / steps - share_below(*v)).abs())
        .sum()
}

/// Rank of every value, 0 for the smallest.
fn ranks(values: &[f64]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..values.len()).collect();
    order.sort_by(|a, b| values[*a].total_cmp(&values[*b]));
    let mut ranks = vec![0; values.len()];
    for (rank, index) in order.into_iter().enumerate() {
        ranks[index] = rank;
    }
    ranks
}

fn choose(months: Vec<Month>) -> Result<Month> {
    let primary: [fn(&Weather) -> f64; 2] = [|w| w.temperature_c, |w| w.global_horizontal_w_m2];
    let mut total_rank = vec![0; months.len()];
    for value in primary {
        let per_month: Vec<Vec<f64>> = months.iter().map(|m| daily_means(m, value)).collect();
        let mut all: Vec<f64> = per_month.iter().flatten().copied().collect();
        all.sort_by(f64::total_cmp);
        let distances: Vec<f64> = per_month.iter().map(|m| distance(m, &all)).collect();
        for (total, rank) in total_rank.iter_mut().zip(ranks(&distances)) {
            *total += rank;
        }
    }
    let mean_wind =
        |m: &Month| m.hours.iter().map(|w| w.wind_speed_m_s).sum::<f64>() / m.hours.len() as f64;
    let long_term_wind = months.iter().map(mean_wind).sum::<f64>() / months.len() as f64;

    let mut candidates: Vec<(usize, Month)> = total_rank.into_iter().zip(months).collect();
    candidates.sort_by_key(|(rank, month)| (*rank, month.year));
    candidates
        .into_iter()
        .take(3)
        .map(|(_, month)| month)
        .min_by(|a, b| {
            (mean_wind(a) - long_term_wind)
                .abs()
                .total_cmp(&(mean_wind(b) - long_term_wind).abs())
        })
        .context("no complete month to choose from")
}

fn blend(hours: &mut [Weather], seam: usize) {
    let (from, to) = (hours[seam - BLEND_H], hours[seam + BLEND_H - 1]);
    let steps = 2 * BLEND_H - 1;
    for step in 1..steps {
        let share = step as f64 / steps as f64;
        let mix = |a: f64, b: f64| a + (b - a) * share;
        let hour = &mut hours[seam - BLEND_H + step];
        // Radiation follows the sun and is zero at midnight, so only the air is blended.
        hour.temperature_c = mix(from.temperature_c, to.temperature_c);
        hour.wind_speed_m_s = mix(from.wind_speed_m_s, to.wind_speed_m_s);
    }
}

pub fn build(record: &Record, years: std::ops::RangeInclusive<i32>) -> Result<TypicalYear> {
    let mut hours = Vec::with_capacity(8760);
    let mut chosen_years = [0; 12];
    let mut seams = Vec::new();
    for (chosen, month) in chosen_years.iter_mut().zip(1..=12) {
        let months: Vec<Month> = years
            .clone()
            .filter_map(|y| record.month(y, month))
            .collect();
        if months.len() < FEWEST_YEARS {
            bail!(
                "only {} complete years for month {month}, at least {FEWEST_YEARS} are needed",
                months.len()
            );
        }
        let best = choose(months)?;
        *chosen = best.year;
        seams.push(hours.len());
        hours.extend(best.hours);
    }
    for seam in seams.into_iter().skip(1) {
        blend(&mut hours, seam);
    }
    Ok(TypicalYear {
        hours,
        chosen_years,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_a_short_gap_and_refuses_a_long_one() {
        let series = Series::from([(0, 0.0), (4, 8.0), (20, 1.0)]);
        assert_eq!(interpolated(&series, 1), Some(2.0));
        assert_eq!(interpolated(&series, 10), None);
    }

    #[test]
    fn picks_the_month_that_looks_like_the_long_term_record() {
        let month = |year: i32, offset: f64| Month {
            year,
            hours: (0..240)
                .map(|h| Weather {
                    temperature_c: f64::from(h / 24) + offset,
                    wind_speed_m_s: 3.0 + offset,
                    wind_direction_deg: 180.0,
                    global_horizontal_w_m2: 100.0 + f64::from(h / 24) + offset,
                    direct_normal_w_m2: 0.0,
                })
                .collect(),
        };
        let months = vec![
            month(2001, -6.0),
            month(2002, -3.0),
            month(2003, 0.0),
            month(2004, 3.0),
            month(2005, 6.0),
        ];
        assert_eq!(choose(months).unwrap().year, 2003);
    }
}
