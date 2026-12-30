//! How people experience the indoor climate: the share that can be expected to find it too warm or
//! too cold (SS-EN ISO 7730), and the heat of the sun in a room.

use crate::climate::Climate;
use crate::model::{Activity, Project, WindowType, Zone};
use crate::moist_air::saturation_pa;
use crate::simulate::ZoneHour;

/// Heat given off by a person who sits still.
const MET_W_M2: f64 = 58.15;
const CLO_M2K_W: f64 = 0.155;
const KELVIN: f64 = 273.0;

/// What surrounds a person.
#[derive(Clone, Copy, Debug)]
struct Surroundings {
    air_c: f64,
    radiant_c: f64,
    vapour_pa: f64,
    air_speed_m_s: f64,
}

/// How much larger the surface of the clothing is than that of the body.
fn clothing_area(clothing_m2k_w: f64) -> f64 {
    if clothing_m2k_w <= 0.078 {
        1.0 + 1.29 * clothing_m2k_w
    } else {
        1.05 + 0.645 * clothing_m2k_w
    }
}

impl Surroundings {
    /// Heat that clothing at this temperature gives off to the walls and the air.
    fn given_off_w_m2(&self, clothing_c: f64, area: f64) -> f64 {
        let fourth = |temperature_c: f64| (temperature_c + KELVIN).powi(4);
        let radiation = 3.96e-8 * area * (fourth(clothing_c) - fourth(self.radiant_c));
        let warmer_k = clothing_c - self.air_c;
        let still_air = 2.38 * warmer_k.abs().powf(0.25);
        let moving_air = 12.1 * self.air_speed_m_s.sqrt();
        radiation + area * still_air.max(moving_air) * warmer_k
    }

    /// How a large group votes on average, from cold at -3 to hot at 3. No work is done outwards.
    fn mean_vote(&self, activity_met: f64, clothing_clo: f64) -> f64 {
        let activity = activity_met * MET_W_M2;
        let clothing_m2k_w = clothing_clo * CLO_M2K_W;
        let area = clothing_area(clothing_m2k_w);
        let skin_c = 35.7 - 0.028 * activity;
        // The warmer the clothing is, the more it gives off and the less gets through to it.
        let (mut low_c, mut high_c) = (-100.0, 100.0);
        for _ in 0..40 {
            let middle_c = f64::midpoint(low_c, high_c);
            let supplied_c = skin_c - clothing_m2k_w * self.given_off_w_m2(middle_c, area);
            if supplied_c > middle_c {
                low_c = middle_c;
            } else {
                high_c = middle_c;
            }
        }
        let through_skin = 3.05e-3 * (5733.0 - 6.99 * activity - self.vapour_pa);
        let sweat = 0.42 * (activity - MET_W_M2).max(0.0);
        let breath_vapour = 1.7e-5 * activity * (5867.0 - self.vapour_pa);
        let breath_heat = 0.0014 * activity * (34.0 - self.air_c);
        let left = activity
            - through_skin
            - sweat
            - breath_vapour
            - breath_heat
            - self.given_off_w_m2(low_c, area);
        (0.303 * (-0.036 * activity).exp() + 0.028) * left
    }

    /// People dress as well as they can within the clothing that is usual there.
    fn dissatisfied(&self, activity: &Activity) -> f64 {
        let vote = |clothing_clo| self.mean_vote(activity.activity_met, clothing_clo);
        let (lightest, warmest) = (vote(activity.lightest_clo), vote(activity.warmest_clo));
        // Warmer clothing always gives a higher vote.
        if lightest > 0.0 {
            dissatisfied_share(lightest)
        } else if warmest < 0.0 {
            dissatisfied_share(warmest)
        } else {
            dissatisfied_share(0.0)
        }
    }
}

/// Even in the best climate one in twenty is dissatisfied.
fn dissatisfied_share(mean_vote: f64) -> f64 {
    1.0 - 0.95 * (-0.03353 * mean_vote.powi(4) - 0.2179 * mean_vote.powi(2)).exp()
}

/// The share that is dissatisfied for each hour of the year, from 0 to 1. `None` for an hour with
/// nobody there, or whose operating case doesn't tell what people do.
pub fn dissatisfied(
    project: &Project,
    climate: &Climate,
    zone: &Zone,
    hours: &[ZoneHour],
) -> Vec<Option<f64>> {
    let shares = hours.iter().enumerate().map(|(index, hour)| {
        let case = zone.case_on(climate.weekday(index / 24), index);
        let activity = project.operating_case(case)?.activity?;
        let relative_humidity = hour.relative_humidity?;
        let surroundings = Surroundings {
            air_c: hour.indoor_c,
            radiant_c: 2.0 * hour.operative_c - hour.indoor_c,
            vapour_pa: relative_humidity * saturation_pa(hour.indoor_c),
            air_speed_m_s: activity.air_speed_m_s,
        };
        (hour.people_w > 0.0).then(|| surroundings.dissatisfied(&activity))
    });
    shares.collect()
}

/// The strongest sun on a vertical window in Sweden between the equinoxes, and what is left on
/// each when windows on two sides are lit at once (Miljöbyggnad 4.0, indicator 2).
const STRONGEST_SUN_W_M2: f64 = 800.0;
const SUN_FROM_TWO_SIDES_W_M2: f64 = 560.0;
const EAST_DEG: f64 = 90.0;
const WEST_DEG: f64 = 270.0;
/// Windows within this angle are on the same side of the building, and within the wider one on two
/// sides that meet. The sun never reaches east and west at the same time.
const ONE_SIDE_DEG: f64 = 45.0;
const TWO_SIDES_DEG: f64 = 135.0;
/// The equinoxes, as days of the year from 0.
const LIGHT_HALF: std::ops::Range<usize> = 79 * 24..266 * 24;

/// The heat of the sun in a zone, for each square metre of its floor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SolarLoad {
    /// By the simple method for vertical windows, with the shading in use. `None` when a window
    /// leans, as the method doesn't tell what to do then.
    pub simple_w_m2: Option<f64>,
    /// The highest between the equinoxes in the calculated year, as an average over an hour.
    pub calculated_w_m2: f64,
}

/// Share of the sun on a whole window that ends up as heat indoors, with the blinds down. The simple
/// method has the sun shine on all of it, whatever stands in front.
fn shaded_share(kind: &WindowType) -> f64 {
    let shading = kind.shading.map_or(1.0, |s| s.transmitted_share);
    kind.solar_factor * kind.glazed_share * shading
}

fn simple_solar_load_w_m2(project: &Project, zone: &Zone) -> Option<f64> {
    let mut lit: Vec<(f64, f64)> = Vec::new();
    for window in &zone.windows {
        let direction = window.orientation;
        // A door without glass can stand any way it likes.
        let lets_in_m2 = shaded_share(project.window_type(window.window_type)?) * window.area_m2;
        if lets_in_m2 == 0.0 {
            continue;
        }
        if (direction.tilt_deg - 90.0).abs() > 1.0 {
            return None;
        }
        if (EAST_DEG..=WEST_DEG).contains(&direction.azimuth_deg) {
            lit.push((direction.azimuth_deg, lets_in_m2));
        }
    }
    let most_within_m2 = |width_deg: f64| {
        let starts = lit.iter().map(|(azimuth_deg, _)| *azimuth_deg);
        let sums = starts.map(|start_deg| -> f64 {
            let sides = start_deg..start_deg + width_deg;
            let near = lit.iter().filter(|(azimuth, _)| sides.contains(azimuth));
            near.map(|(_, lets_in_m2)| lets_in_m2).sum()
        });
        sums.fold(0.0, f64::max)
    };
    let one_side_w = STRONGEST_SUN_W_M2 * most_within_m2(ONE_SIDE_DEG);
    let two_sides_w = SUN_FROM_TWO_SIDES_W_M2 * most_within_m2(TWO_SIDES_DEG);
    Some(one_side_w.max(two_sides_w) / zone.floor_area_m2)
}

pub fn solar_load(project: &Project, zone: &Zone, hours: &[ZoneHour]) -> SolarLoad {
    let highest_w = hours[LIGHT_HALF]
        .iter()
        .map(|hour| hour.solar_w)
        .fold(0.0, f64::max);
    SolarLoad {
        simple_w_m2: simple_solar_load_w_m2(project, zone),
        calculated_w_m2: highest_w / zone.floor_area_m2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::example_house;
    use crate::model::Shading;
    use crate::resolve::resolved;
    use crate::results::calculate;
    use crate::simulate::SimulationError;

    /// The cases that ISO 7730 is given with, as published for checking programs.
    #[test]
    fn votes_and_shares_match_the_published_cases() {
        for ([air_c, radiant_c, speed, humidity, met, clo], vote, percent) in [
            ([22.0, 22.0, 0.1, 60.0, 1.2, 0.5], -0.8, 16.9),
            ([27.0, 27.0, 0.1, 60.0, 1.2, 0.5], 0.8, 17.3),
            ([27.0, 27.0, 0.3, 60.0, 1.2, 0.5], 0.4, 8.9),
            ([23.5, 25.5, 0.1, 60.0, 1.2, 0.5], 0.0, 5.0),
            ([23.5, 25.5, 0.3, 60.0, 1.2, 0.5], -0.6, 11.4),
            ([19.0, 19.0, 0.1, 40.0, 1.2, 1.0], -0.6, 12.5),
            ([23.5, 23.5, 0.3, 40.0, 1.2, 1.0], 0.1, 5.3),
            ([23.0, 21.0, 0.1, 40.0, 1.2, 1.0], 0.1, 5.1),
            ([23.0, 21.0, 0.3, 40.0, 1.2, 1.0], -0.2, 5.6),
            ([22.0, 22.0, 0.1, 60.0, 1.6, 0.5], 0.1, 5.0),
            ([27.0, 27.0, 0.1, 60.0, 1.6, 0.5], 1.2, 33.9),
            ([27.0, 27.0, 0.3, 60.0, 1.6, 0.5], 0.9, 24.1),
        ] {
            let surroundings = Surroundings {
                air_c,
                radiant_c,
                vapour_pa: humidity / 100.0 * saturation_pa(air_c),
                air_speed_m_s: speed,
            };
            let found = surroundings.mean_vote(met, clo);
            assert!((found - vote).abs() < 0.06, "{found} {vote}");
            let share = dissatisfied_share(found) * 100.0;
            assert!((share - percent).abs() < 0.3, "{share} {percent}");
        }
    }

    const AT_HOME: Activity = Activity {
        activity_met: 1.2,
        lightest_clo: 0.5,
        warmest_clo: 1.0,
        air_speed_m_s: 0.1,
    };

    #[test]
    fn people_dress_for_the_temperature() {
        let share = |air_c: f64| {
            let surroundings = Surroundings {
                air_c,
                radiant_c: air_c,
                vapour_pa: 1200.0,
                air_speed_m_s: 0.1,
            };
            surroundings.dissatisfied(&AT_HOME)
        };
        // Between what suits the warmest and the lightest clothing, everybody finds something.
        assert_eq!(share(22.5), share(24.0));
        assert!((share(23.0) - 0.05).abs() < 1e-12);
        assert!(share(18.0) > share(20.0) && share(20.0) > 0.05);
        assert!(share(30.0) > share(27.0) && share(27.0) > 0.05);
    }

    #[test]
    fn only_hours_with_people_who_do_something_known_are_judged() {
        let climate = Climate::from_library("goteborg").unwrap();
        let mut project = example_house();
        let unknown = calculate(&project, &climate).unwrap();
        assert!(unknown.dissatisfied[0].iter().all(Option::is_none));
        project.operating_cases[0].activity = Some(AT_HOME);
        let known = calculate(&project, &climate).unwrap();
        assert!(known.dissatisfied[0].iter().all(Option::is_some));
        let judged = known.dissatisfied[0].iter().flatten();
        let many = judged.filter(|share| **share > 0.1).count();
        assert_eq!(known.hours_dissatisfied(0, 0.1), Some(many));
        assert_eq!(known.hours_dissatisfied(0, 1.0), Some(0));
        assert_eq!(unknown.hours_dissatisfied(0, 0.1), None);
        // It is only a judgement of the year, and changes nothing in it.
        assert_eq!(known.year, unknown.year);
        project.operating_cases[0].people_w_m2 = 0.0;
        let empty = calculate(&project, &climate).unwrap();
        assert!(empty.dissatisfied[0].iter().all(Option::is_none));
        let mut dry = climate;
        for hour in &mut dry.hours {
            hour.relative_humidity = None;
        }
        assert!(matches!(
            calculate(&project, &dry),
            Err(SimulationError::UnknownHumidity)
        ));
    }

    #[test]
    fn the_solar_load_counts_the_windows_that_are_lit_at_once() {
        let mut project = resolved(&example_house()).unwrap();
        project.window_types[0].solar_factor = 0.5;
        project.window_types[0].glazed_share = 0.8;
        project.window_types[0].shading = None;
        let id = project.window_types[0].id;
        let zone = &mut project.zones[0];
        zone.floor_area_m2 = 100.0;
        zone.windows.truncate(1);
        zone.windows[0].window_type = id;
        let mut face = |sides: &[(f64, f64)]| {
            let window = zone.windows[0].clone();
            let sides = sides.iter().map(|(azimuth_deg, area_m2)| {
                let mut window = window.clone();
                window.orientation.azimuth_deg = *azimuth_deg;
                window.area_m2 = *area_m2;
                window
            });
            zone.windows = sides.collect();
            zone.clone()
        };
        let near = |found: Option<f64>, expected: f64| {
            assert!((found.unwrap() - expected).abs() < 1e-9, "{found:?}");
        };
        let south = face(&[(180.0, 10.0)]);
        let corner = face(&[(190.0, 10.0), (95.0, 10.0)]);
        let small = face(&[(180.0, 10.0), (90.0, 1.0)]);
        let through = face(&[(90.0, 10.0), (270.0, 10.0)]);
        let north = face(&[(0.0, 10.0), (300.0, 10.0)]);
        // Two windows that face nearly the same way, whichever way that is.
        let bent = [100.0, 133.0, 134.0, 180.0, 224.0]
            .map(|azimuth_deg| face(&[(azimuth_deg, 10.0), (azimuth_deg + 2.0, 10.0)]));
        for bent in bent {
            near(simple_solar_load_w_m2(&project, &bent), 800.0 * 8.0 / 100.0);
        }
        near(
            simple_solar_load_w_m2(&project, &south),
            800.0 * 4.0 / 100.0,
        );
        near(
            simple_solar_load_w_m2(&project, &corner),
            560.0 * 8.0 / 100.0,
        );
        near(
            simple_solar_load_w_m2(&project, &small),
            800.0 * 4.0 / 100.0,
        );
        near(
            simple_solar_load_w_m2(&project, &through),
            800.0 * 4.0 / 100.0,
        );
        near(simple_solar_load_w_m2(&project, &north), 0.0);
        project.window_types[0].shading = Some(Shading {
            transmitted_share: 0.25,
            above_irradiance_w_m2: 200.0,
            above_indoor_c: 22.0,
        });
        near(simple_solar_load_w_m2(&project, &south), 8.0);
        let mut roof = south;
        roof.windows[0].orientation.tilt_deg = 30.0;
        assert_eq!(simple_solar_load_w_m2(&project, &roof), None);
    }

    #[test]
    fn the_calculated_solar_load_is_the_highest_of_the_light_half() {
        let project = example_house();
        let mut hours = vec![ZoneHour::default(); crate::HOURS_PER_YEAR];
        // The days beside the equinoxes, and late June.
        hours[78 * 24 + 12].solar_w = 9000.0;
        hours[266 * 24 + 12].solar_w = 9000.0;
        hours[172 * 24 + 12].solar_w = 4000.0;
        let load = solar_load(&project, &project.zones[0], &hours);
        assert_eq!(
            load.calculated_w_m2,
            4000.0 / project.zones[0].floor_area_m2
        );
    }
}
