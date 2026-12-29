//! Air flows that follow the temperature, and air that is sent back to the rooms.

#![allow(
    clippy::unwrap_used,
    reason = "a failing helper points at the test that called it"
)]

use dygn_core::climate::{Climate, Weather};
use dygn_core::compliance::{Level, check, with_typical_use};
use dygn_core::library::example_house;
use dygn_core::model::{Boost, Category, CoolingSource, Project, Zone};
use dygn_core::results::{Results, calculate};
use dygn_core::simulate::ZoneHour;
use dygn_core::validate::{Place, Problem, validate};

fn climate() -> Climate {
    Climate::from_library("goteborg").unwrap()
}

/// Weather that stays the same all year, without wind and sun.
fn steady(temperature_c: f64) -> Climate {
    let mut climate = climate();
    climate.hours.fill(Weather {
        temperature_c,
        wind_speed_m_s: 0.0,
        wind_direction_deg: 0.0,
        global_horizontal_w_m2: 0.0,
        direct_normal_w_m2: 0.0,
        relative_humidity: None,
    });
    climate
}

fn assert_balanced(results: &Results) {
    let year = &results.year;
    let difference = year.supplied() - year.emitted();
    assert!(difference.abs() < 1e-3 * year.emitted(), "{year:?}");
}

/// A house that gets warm: nobody opens the windows, and the air is only supplied and extracted.
fn warm_house() -> Project {
    let mut project = example_house();
    let case = &mut project.operating_cases[0];
    case.air_out_above_c = None;
    case.activity_electricity_w_m2 = 10.0;
    let unit = &mut project.air_handling_units[0];
    unit.heat_recovery = None;
    unit.heat_supply_to_c = None;
    project.zones[0].exhaust_air_l_s = project.zones[0].supply_air_l_s;
    project
}

const BOOST: Boost = Boost {
    largest_share: 3.0,
    from_c: 23.0,
    to_c: 25.0,
};

fn warmest_c(results: &Results) -> f64 {
    let hours = results.simulation.zones[0].iter();
    hours.map(|h| h.indoor_c).fold(f64::NEG_INFINITY, f64::max)
}

#[test]
fn fans_speed_up_with_the_temperature_and_keep_the_balance() {
    let mut project = warm_house();
    let without = calculate(&project, &climate()).unwrap();
    project.zones[0].boost = Some(BOOST);
    let with = calculate(&project, &climate()).unwrap();
    assert!(warmest_c(&with) < warmest_c(&without) - 1.0);
    assert_balanced(&with);
    let full_l_s = project.zones[0].exhaust_air_l_s;
    let (mut normal, mut between, mut largest) = (0, 0, 0);
    for (hour, weather) in with.simulation.zones[0].iter().zip(&climate().hours) {
        let share = hour.exhaust_air_l_s / full_l_s;
        if weather.temperature_c > hour.indoor_c - 2.0 {
            continue;
        }
        // One step of 2 K from the normal flow to three times as much.
        let wanted = 1.0 + 2.0 * ((hour.indoor_c - 23.0) / 2.0).clamp(0.0, 1.0);
        assert!((share - wanted).abs() < 0.03, "{share} {wanted} {hour:?}");
        match share {
            s if s <= 1.0 => normal += 1,
            s if s >= 3.0 => largest += 1,
            _ => between += 1,
        }
    }
    assert!(
        normal > 100 && between > 100 && largest > 10,
        "{normal} {between} {largest}"
    );
}

fn last_hour(project: &Project, outdoor_c: f64) -> ZoneHour {
    let results = calculate(project, &steady(outdoor_c)).unwrap();
    results.simulation.zones[0][8759]
}

#[test]
fn fans_do_not_speed_up_for_air_that_is_warmer_than_the_room() {
    let mut project = warm_house();
    project.zones[0].boost = Some(BOOST);
    project.operating_cases[0].cool_to_c = Some(26.0);
    project.plant.cooling = Some(CoolingSource::Chiller {
        cop: 3.0,
        rated: None,
    });
    let full_l_s = project.zones[0].exhaust_air_l_s;
    assert_eq!(last_hour(&project, 32.0).exhaust_air_l_s, full_l_s);
    assert_eq!(last_hour(&project, 20.0).exhaust_air_l_s, 3.0 * full_l_s);
}

#[test]
fn fans_that_the_operating_case_has_stopped_stay_still() {
    let mut project = warm_house();
    project.zones[0].boost = Some(BOOST);
    project.operating_cases[0].ventilation_share = 0.0;
    let hour = last_hour(&project, 15.0);
    assert!(hour.indoor_c > 25.0, "{hour:?}");
    assert_eq!(hour.exhaust_air_l_s, 0.0);
}

#[test]
fn half_the_air_sent_back_halves_what_ventilation_costs() {
    let mut project = warm_house();
    project.operating_cases[0].activity_electricity_w_m2 = 0.0;
    project.air_handling_units[0].supply_fan_kw_per_m3_s = 0.0;
    let all_outdoor = last_hour(&project, -5.0);
    project.air_handling_units[0].recirculated_share = 0.5;
    let half = last_hour(&project, -5.0);
    assert!((half.indoor_c - 21.0).abs() < 1e-6);
    assert!((half.ventilation_w / all_outdoor.ventilation_w - 0.5).abs() < 1e-3);
    assert!((half.exhaust_air_l_s / all_outdoor.exhaust_air_l_s - 0.5).abs() < 1e-9);
    assert_balanced(&calculate(&project, &climate()).unwrap());
}

#[test]
fn recirculation_and_heat_recovery_together_keep_the_balance() {
    let mut project = example_house();
    project.air_handling_units[0].recirculated_share = 0.4;
    let results = calculate(&project, &climate()).unwrap();
    assert!(results.year.recovered > 0.0);
    assert_balanced(&results);
}

#[test]
fn no_more_air_is_sent_back_than_is_extracted() {
    let mut project = warm_house();
    project.air_handling_units[0].recirculated_share = 0.9;
    project.zones[0].exhaust_air_l_s = 0.2 * project.zones[0].supply_air_l_s;
    let hour = last_hour(&project, -5.0);
    assert!(hour.exhaust_air_l_s.abs() < 1e-9, "{hour:?}");
    assert_balanced(&calculate(&project, &climate()).unwrap());
}

#[test]
fn cool_outdoor_air_replaces_the_returned_air_before_the_cooler_starts() {
    let mut project = warm_house();
    project.plant.cooling = Some(CoolingSource::Chiller {
        cop: 3.0,
        rated: None,
    });
    let unit = &mut project.air_handling_units[0];
    unit.recirculated_share = 0.8;
    unit.cool_supply_to_c = Some(16.0);
    unit.supply_fan_kw_per_m3_s = 0.0;
    // At 10 °C outdoors a mixture reaches 16 °C by itself. At 20 °C only a cooler can.
    assert_eq!(last_hour(&project, 10.0).coil_cooling_w, 0.0);
    let warm = last_hour(&project, 20.0);
    let w_k = 0.335 * 3.6 * project.zones[0].supply_air_l_s;
    assert!(
        (warm.coil_cooling_w / (w_k * 4.0) - 1.0).abs() < 0.02,
        "{warm:?}"
    );
    // On a hot day the returned air is the cooler of the two.
    project.operating_cases[0].cool_to_c = Some(24.0);
    let hot = last_hour(&project, 34.0);
    let mixed_c = 0.2 * 34.0 + 0.8 * 24.0;
    assert!(
        (hot.coil_cooling_w / (w_k * (mixed_c - 16.0)) - 1.0).abs() < 0.02,
        "{hot:?}"
    );
}

#[test]
fn the_rules_count_outdoor_air_and_not_what_is_sent_back() {
    let mut project = warm_house();
    project.operating_cases[0].activity_electricity_w_m2 = 0.0;
    for unit in &mut project.air_handling_units {
        unit.supply_fan_kw_per_m3_s = 0.0;
        unit.exhaust_fan_kw_per_m3_s = 0.0;
    }
    project.zones[0].boost = Some(BOOST);
    let figures = |project: &Project| {
        let rules = check(project, &climate(), Level::NewNearlyZeroEnergy).unwrap();
        let energy = rules.energy_performance.unwrap().value;
        [energy, rules.electric_power.value]
    };
    let before = figures(&project);
    project.air_handling_units[0].recirculated_share = 0.5;
    let typical = with_typical_use(&project);
    let supplied = typical.zones[0].supply_air_l_s;
    // 0.35 l/s m² from outdoors, and as much again from the rooms.
    assert!((supplied - 2.0 * 0.35 * 160.0).abs() < 1e-9, "{supplied}");
    assert_eq!(typical.zones[0].boost, None);
    // Not even in mild weather is there more outdoor air than the rules say.
    for (after, before) in figures(&project).into_iter().zip(before) {
        // The air that is sent back is as warm as the rooms were when the hour began.
        assert!((after / before - 1.0).abs() < 1e-3, "{after} {before}");
    }
}

/// What the units take from outdoors and blow out, when they send back as much as they may.
fn outdoor_air_l_s(project: &Project) -> (f64, f64) {
    let [supply, exhaust] = [
        |zone: &Zone| zone.supply_air_l_s,
        |zone: &Zone| zone.exhaust_air_l_s,
    ]
    .map(|flow| project.zones.iter().map(flow).sum::<f64>());
    let returned = f64::min(
        project.air_handling_units[0].recirculated_share * supply,
        exhaust,
    );
    (supply - returned, exhaust - returned)
}

#[test]
fn the_rules_count_outdoor_air_when_other_rooms_are_extracted_from() {
    let mut project = example_house();
    project.air_handling_units[0].recirculated_share = 0.9;
    let zone = &mut project.zones[0];
    zone.floor_area_m2 /= 2.0;
    let mut other = zone.clone();
    other.id = 2;
    (zone.supply_air_l_s, zone.exhaust_air_l_s) = (100.0, 0.0);
    (other.supply_air_l_s, other.exhaust_air_l_s) = (0.0, 90.0);
    project.zones.push(other);
    let wanted_l_s = 0.35 * 160.0;
    let (taken_in, blown_out) = outdoor_air_l_s(&with_typical_use(&project));
    assert!((taken_in - wanted_l_s).abs() < 1e-6, "{taken_in}");
    assert!((blown_out - wanted_l_s).abs() < 1e-6, "{blown_out}");

    // A zone that keeps its own flow is on the same unit.
    let mut left_out = project.zones[1].clone();
    left_out.id = 3;
    left_out.category = Category::NotCounted;
    (left_out.supply_air_l_s, left_out.exhaust_air_l_s) = (40.0, 40.0);
    project.zones.push(left_out);
    let typical = with_typical_use(&project);
    assert_eq!(typical.zones[2].supply_air_l_s, 40.0);
    let unit_supply_l_s = typical.zones[0].supply_air_l_s + 40.0;
    let outdoor_share = outdoor_air_l_s(&typical).0 / unit_supply_l_s;
    let counted_l_s = typical.zones[0].supply_air_l_s * outdoor_share;
    assert!((counted_l_s - wanted_l_s).abs() < 1e-6, "{counted_l_s}");
}

#[test]
fn a_flow_that_falls_with_the_temperature_is_refused() {
    let problems = |boost: Boost| {
        let mut project = example_house();
        project.zones[0].boost = Some(boost);
        let found = validate(&project).into_iter();
        found.map(|f| (f.place, f.problem)).collect::<Vec<_>>()
    };
    assert_eq!(problems(BOOST), []);
    let level = Boost {
        to_c: 23.0,
        ..BOOST
    };
    assert_eq!(problems(level), [(Place::Zone(1), Problem::ReversedBoost)]);
    let smaller = Boost {
        largest_share: 0.5,
        ..BOOST
    };
    assert!(matches!(
        problems(smaller)[..],
        [(
            Place::Zone(1),
            Problem::OutOfRange {
                field: "boost_share",
                ..
            }
        )]
    ));
}
