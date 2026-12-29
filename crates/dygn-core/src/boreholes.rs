//! How the ground around boreholes answers to the heat that is taken from it and led back.
//!
//! Every borehole is a line of finite length that gives off heat evenly, with the surface of the
//! ground kept at its temperature (finite line source: Claesson and Javed, "An analytical method
//! to calculate borehole fluid temperatures for time-scales from minutes to decades", 2011).
//! Boreholes near each other and loads after each other are added up.

use std::f64::consts::PI;

use crate::model::Boreholes;
use crate::{HOURS_PER_YEAR, SECONDS_PER_HOUR};

/// The usual borehole in Swedish rock is drilled with 115 mm.
const RADIUS_M: f64 = 0.0575;
/// Rock and soil differ little in this.
const HEAT_CAPACITY_J_M3K: f64 = 2.2e6;
const HOURS_IN_A_DAY: usize = 24;
/// Points of the integral for each doubling of the inverse length.
const POINTS_PER_DOUBLING: f64 = 40.0;

/// The integral of the error function from 0.
fn integrated_erf(x: f64) -> f64 {
    x * libm::erf(x) - (1.0 - (-x * x).exp()) / PI.sqrt()
}

/// The distances from a borehole to every borehole in the field, itself included, as the mean over
/// all of them. Each comes with how many boreholes are that far away.
fn distances(rows: u16, per_row: u16, spacing_m: f64) -> Vec<(f64, f64)> {
    let count = f64::from(rows) * f64::from(per_row);
    let mut distances = Vec::new();
    for across in 0..rows {
        for along in 0..per_row {
            let pairs = f64::from(rows - across) * f64::from(per_row - along);
            // The same distance to both sides.
            let sides = |steps: u16| if steps == 0 { 1.0 } else { 2.0 };
            let apart_m = spacing_m * f64::from(across).hypot(f64::from(along));
            distances.push((
                apart_m.max(RADIUS_M),
                pairs * sides(across) * sides(along) / count,
            ));
        }
    }
    distances
}

/// The temperature change of the borehole wall some time after a steady load began, as a curve of
/// points: the logarithm of the time in seconds, and the change times 2π times the conductivity
/// for each watt per metre.
struct StepAnswer {
    points: Vec<(f64, f64)>,
}

impl StepAnswer {
    fn new(boreholes: &Boreholes, longest_s: f64) -> Self {
        let diffusivity = boreholes.conductivity_w_mk / HEAT_CAPACITY_J_M3K;
        let depth_m = boreholes.depth_m;
        let distances = distances(boreholes.rows, boreholes.per_row, boreholes.spacing_m);
        // The integral runs over the inverse length s, from 1/√(4at) up to where nothing is left.
        // Its logarithm makes even steps, and every lower limit belongs to a time.
        let integrand = |s: f64| {
            let line = 4.0 * integrated_erf(depth_m * s) - integrated_erf(2.0 * depth_m * s);
            let near: f64 = distances
                .iter()
                .map(|(apart_m, count)| count * (-(apart_m * s).powi(2)).exp())
                .sum();
            0.5 * near * line / (depth_m * s)
        };
        let step = -(std::f64::consts::LN_2 / POINTS_PER_DOUBLING);
        let mut log_s = (6.0 / RADIUS_M).ln();
        let last = (1.0 / (4.0 * diffusivity * longest_s).sqrt()).ln();
        let mut points = Vec::new();
        let (mut sum, mut before) = (0.0, integrand(log_s.exp()));
        while log_s > last {
            log_s += step;
            let here = integrand(log_s.exp());
            sum += f64::midpoint(before, here) * -step;
            before = here;
            let time_s = 1.0 / (4.0 * diffusivity * (2.0 * log_s).exp());
            points.push((time_s.ln(), sum));
        }
        Self { points }
    }

    fn at(&self, time_s: f64) -> f64 {
        let log_time = time_s.ln();
        let after = self.points.partition_point(|(time, _)| *time < log_time);
        let (Some((t0, v0)), Some((t1, v1))) = (
            after.checked_sub(1).and_then(|i| self.points.get(i)),
            self.points.get(after),
        ) else {
            // Outside the curve: before anything has happened, or after its end.
            return if after == 0 {
                0.0
            } else {
                self.points.last().map_or(0.0, |(_, value)| *value)
            };
        };
        v0 + (v1 - v0) * (log_time - t0) / (t1 - t0)
    }
}

/// A field of boreholes during the year that is calculated. Every year before it was the same.
pub(crate) struct Field {
    metres: f64,
    undisturbed_c: f64,
    resistance_mk_w: f64,
    conductivity_w_mk: f64,
    /// The answer to a load that began this many hours ago.
    after_hours: Vec<f64>,
    after_all_years: f64,
    /// Taken from the ground in every hour, W/m. Hours that this turn hasn't reached yet hold what
    /// they had in the turn before, which also stands for last year.
    loads_w_m: Vec<f64>,
    daily_w_m: Vec<f64>,
    mean_w_m: f64,
}

impl Field {
    pub(crate) fn new(boreholes: &Boreholes) -> Self {
        let years = f64::from(boreholes.years_in_use);
        let longest_s = years * HOURS_PER_YEAR as f64 * SECONDS_PER_HOUR;
        let answer = StepAnswer::new(boreholes, longest_s * 1.1);
        let hours = 0..=HOURS_PER_YEAR + HOURS_IN_A_DAY;
        Self {
            metres: f64::from(boreholes.rows) * f64::from(boreholes.per_row) * boreholes.depth_m,
            undisturbed_c: boreholes.undisturbed_c,
            resistance_mk_w: boreholes.resistance_mk_w,
            conductivity_w_mk: boreholes.conductivity_w_mk,
            after_hours: hours
                .map(|hour| match hour {
                    0 => 0.0,
                    hour => answer.at(hour as f64 * SECONDS_PER_HOUR),
                })
                .collect(),
            after_all_years: answer.at(longest_s),
            loads_w_m: vec![0.0; HOURS_PER_YEAR],
            daily_w_m: vec![0.0; HOURS_PER_YEAR / HOURS_IN_A_DAY],
            mean_w_m: 0.0,
        }
    }

    /// The mean temperature of the fluid at the end of an hour when nothing is taken during it.
    pub(crate) fn unloaded_c(&self, hour: usize) -> f64 {
        let (day, hour_of_day) = (hour / HOURS_IN_A_DAY, hour % HOURS_IN_A_DAY);
        let days = self.daily_w_m.len();
        // A load that lasted from one time to another is one that began minus one that began later.
        let lasted = |from_h: usize, to_h: usize| self.after_hours[from_h] - self.after_hours[to_h];
        // This day and the one before by the hour, and the days before them by the day.
        let recent = hour_of_day + HOURS_IN_A_DAY;
        let mut cooled: f64 = (1..=recent)
            .map(|ago| {
                let at = (hour + HOURS_PER_YEAR - ago) % HOURS_PER_YEAR;
                self.loads_w_m[at] * lasted(ago + 1, ago)
            })
            .sum();
        for days_ago in 2..days {
            let ends_h = hour_of_day + 1 + (days_ago - 1) * HOURS_IN_A_DAY;
            let load_w_m = self.daily_w_m[(day + days - days_ago) % days];
            cooled += load_w_m * lasted(ends_h + HOURS_IN_A_DAY, ends_h);
        }
        let year_ago_h = hour_of_day + 1 + (days - 1) * HOURS_IN_A_DAY;
        let earlier = (self.after_all_years - self.after_hours[year_ago_h]).max(0.0);
        cooled += self.mean_w_m * earlier;
        self.undisturbed_c - cooled / (2.0 * PI * self.conductivity_w_mk)
    }

    /// How much colder the fluid gets during an hour for each watt taken in it.
    pub(crate) fn cooling_k_w(&self) -> f64 {
        let wall = self.after_hours[1] / (2.0 * PI * self.conductivity_w_mk);
        (wall + self.resistance_mk_w) / self.metres
    }

    /// Notes what was taken during an hour, negative when heat was led into the ground.
    pub(crate) fn take(&mut self, hour: usize, power_w: f64) {
        self.loads_w_m[hour] = power_w / self.metres;
        if (hour + 1).is_multiple_of(HOURS_IN_A_DAY) {
            let day = hour / HOURS_IN_A_DAY;
            let hours = &self.loads_w_m[day * HOURS_IN_A_DAY..=hour];
            self.daily_w_m[day] = hours.iter().sum::<f64>() / HOURS_IN_A_DAY as f64;
        }
        if hour + 1 == HOURS_PER_YEAR {
            self.mean_w_m = self.loads_w_m.iter().sum::<f64>() / HOURS_PER_YEAR as f64;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: Boreholes = Boreholes {
        rows: 1,
        per_row: 1,
        spacing_m: 20.0,
        depth_m: 150.0,
        undisturbed_c: 8.0,
        conductivity_w_mk: 3.5,
        resistance_mk_w: 0.1,
        years_in_use: 10,
    };

    fn years(count: f64) -> f64 {
        count * HOURS_PER_YEAR as f64 * SECONDS_PER_HOUR
    }

    #[test]
    fn a_short_time_answers_like_an_infinite_line() {
        // ΔT · 2πk / q = E1(r² / 4at) / 2, with E1(0.01) = 4.0379 from tables.
        let diffusivity = ONE.conductivity_w_mk / HEAT_CAPACITY_J_M3K;
        let time_s = RADIUS_M.powi(2) / (4.0 * diffusivity * 0.01);
        let answer = StepAnswer::new(&ONE, years(1.0)).at(time_s);
        assert!((answer - 4.0379 / 2.0).abs() < 0.01, "{answer}");
    }

    #[test]
    fn a_long_time_ends_at_the_steady_borehole() {
        // The potential of a line and its mirror image above the ground, as a mean over the line:
        // ln(H / r) - 1, when it is much longer than thick.
        let answer = StepAnswer::new(&ONE, years(1e4)).at(years(1e4));
        let steady = (ONE.depth_m / RADIUS_M).ln() - 1.0;
        assert!((answer - steady).abs() < 2e-3, "{answer} {steady}");
    }

    #[test]
    fn a_field_counts_every_pair_of_boreholes() {
        let sum: f64 = distances(3, 4, 6.0).iter().map(|(_, count)| count).sum();
        assert!((sum - 12.0).abs() < 1e-9);
        // Two boreholes: each has itself and the other.
        assert_eq!(distances(1, 2, 6.0), [(RADIUS_M, 1.0), (6.0, 1.0)]);
    }

    #[test]
    fn close_boreholes_cool_each_other_and_far_ones_do_not() {
        let answer = |spacing_m| {
            let pair = Boreholes {
                per_row: 2,
                spacing_m,
                ..ONE
            };
            StepAnswer::new(&pair, years(20.0)).at(years(20.0))
        };
        let alone = StepAnswer::new(&ONE, years(20.0)).at(years(20.0));
        assert!((answer(5000.0) - alone).abs() < 1e-6);
        assert!(answer(10.0) > alone + 1.0);
    }

    /// Runs turns until the year repeats itself.
    fn settled(boreholes: &Boreholes, load_w: impl Fn(usize) -> f64) -> Field {
        let mut field = Field::new(boreholes);
        for _ in 0..3 {
            for hour in 0..HOURS_PER_YEAR {
                field.take(hour, load_w(hour));
            }
        }
        field
    }

    #[test]
    fn a_steady_load_cools_the_fluid_as_much_as_the_step_answer_says() {
        let field = settled(&ONE, |_| 30.0 * 150.0);
        let answer = StepAnswer::new(&ONE, years(10.0)).at(years(10.0));
        let expected_c = 8.0 - 30.0 * (answer / (2.0 * PI * 3.5) + 0.1);
        for hour in [0, 13, 5000, HOURS_PER_YEAR - 1] {
            let fluid_c = field.unloaded_c(hour) - field.cooling_k_w() * 30.0 * 150.0;
            assert!(
                (fluid_c - expected_c).abs() < 1e-6,
                "{fluid_c} {expected_c}"
            );
        }
    }

    #[test]
    fn heat_led_back_in_summer_warms_the_winter() {
        let is_winter = |hour: usize| !(2500..6500).contains(&hour);
        let taken = |hour| if is_winter(hour) { 4500.0 } else { 0.0 };
        let returned = |hour| if is_winter(hour) { 4500.0 } else { -3000.0 };
        let coldest = |field: &Field| field.unloaded_c(2499);
        let (without, with) = (settled(&ONE, taken), settled(&ONE, returned));
        assert!(coldest(&with) > coldest(&without) + 0.5);
        // The ground is coldest at the end of the winter, not in the middle of the summer.
        assert!(without.unloaded_c(2499) < without.unloaded_c(6000));
    }

    #[test]
    fn the_ground_gets_colder_with_the_years() {
        let after = |years_in_use| {
            let boreholes = Boreholes {
                years_in_use,
                rows: 4,
                per_row: 5,
                spacing_m: 6.0,
                ..ONE
            };
            settled(&boreholes, |_| 20.0 * 150.0 * 20.0).unloaded_c(0)
        };
        assert!(after(2) > after(10) + 1.0);
        assert!(after(10) > after(30) + 0.5);
    }
}
