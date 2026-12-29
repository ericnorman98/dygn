//! Puts a typical year together from many real years, month by month, after SS-EN ISO 15927-4:
//! the month whose daily means are distributed most like the long-term record is chosen, first on
//! temperature and radiation, then on wind among the three best. The standard also ranks humidity,
//! which is left out: most stations have measured it hourly for only a few years. The chosen months
//! get their humidity afterwards, from the nearest station that measured it.

use anyhow::{Context, Result, bail, ensure};
use dygn_core::MONTH_DAYS;
use dygn_core::climate::Weather;
use dygn_smhi::humidity::relative_humidity;
use dygn_smhi::series::{hours_of_month, interpolated, latest};
use dygn_smhi::{Hour, Series};

/// Hours on each side of a month change that are blended, so that no step appears.
const BLEND_H: usize = 8;
/// SS-EN ISO 15927-4 asks for at least ten years to choose from.
const FEWEST_YEARS: usize = 10;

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
    /// The first year with a whole month to choose. Some stations opened later than others.
    pub first_year: i32,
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
            relative_humidity: None,
        })
    }

    fn month(&self, year: i32, month: u32) -> Option<Month> {
        let hours = hours_of_month(year, month)?
            .map(|hour| self.at(hour))
            .collect::<Option<Vec<_>>>()?;
        Some(Month { year, hours })
    }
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
    let mut first_year = *years.end();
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
        first_year = months.iter().map(|m| m.year).fold(first_year, i32::min);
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
        first_year,
    })
}

/// Gives every hour the humidity of the chosen months. `vapour_pa` returns the vapour pressure in
/// every hour of a month.
pub fn add_humidity(
    hours: &mut [Weather],
    chosen_years: [i32; 12],
    mut vapour_pa: impl FnMut(i32, u32) -> Result<Vec<f64>>,
) -> Result<()> {
    let mut pressures = Vec::with_capacity(hours.len());
    let mut seams = Vec::new();
    for (month, year) in (1..).zip(chosen_years) {
        let month_pa = vapour_pa(year, month)?;
        let days = MONTH_DAYS[month as usize - 1];
        ensure!(month_pa.len() == days * 24, "{year}-{month} is incomplete");
        seams.push(pressures.len());
        pressures.extend(month_pa);
    }
    // The temperature is blended over the same hours, see `blend`.
    for seam in seams.into_iter().skip(1) {
        let (from, to) = (pressures[seam - BLEND_H], pressures[seam + BLEND_H - 1]);
        let steps = 2 * BLEND_H - 1;
        for step in 1..steps {
            let share = step as f64 / steps as f64;
            pressures[seam - BLEND_H + step] = from + (to - from) * share;
        }
    }
    ensure!(pressures.len() == hours.len(), "the year isn't whole");
    for (hour, pressure_pa) in hours.iter_mut().zip(pressures) {
        hour.relative_humidity = Some(relative_humidity(pressure_pa, hour.temperature_c));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
                    relative_humidity: None,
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

    #[test]
    fn humidity_follows_the_blended_months_and_never_passes_saturation() {
        let hour = Weather {
            temperature_c: 10.0,
            wind_speed_m_s: 0.0,
            wind_direction_deg: 0.0,
            global_horizontal_w_m2: 0.0,
            direct_normal_w_m2: 0.0,
            relative_humidity: None,
        };
        let mut hours = vec![hour; 8760];
        let years = [2011; 12];
        // January holds half of what air at 10 °C can, February more than all of it.
        let pressure = |_, month: u32| {
            let pressure_pa = if month == 1 { 614.0 } else { 3000.0 };
            Ok(vec![pressure_pa; MONTH_DAYS[month as usize - 1] * 24])
        };
        add_humidity(&mut hours, years, pressure).unwrap();
        let share = |hour: usize| hours[hour].relative_humidity.unwrap();
        assert!((share(0) - 0.5).abs() < 0.001);
        let seam = MONTH_DAYS[0] * 24;
        assert!((0.51..1.0).contains(&share(seam - BLEND_H + 1)));
        assert_eq!(share(seam + BLEND_H), 1.0);
        assert!(add_humidity(&mut hours, years, |_, _| Ok(vec![0.0; 3])).is_err());
    }
}
