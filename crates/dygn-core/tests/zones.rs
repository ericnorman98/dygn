//! Buildings divided into zones: the air that zones share, and the rules for parts of a building.

#![allow(
    clippy::unwrap_used,
    reason = "a failing helper points at the test that called it"
)]

use dygn_core::climate::{Climate, Weather};
use dygn_core::compliance::{Compliance, ComplianceError, Level, check, with_typical_use};
use dygn_core::library::example_house;
use dygn_core::model::{
    Category, CoolingSource, EnergyCarrier, Exposure, HeatSource, OperatingCase, Project,
};
use dygn_core::results::{Results, calculate};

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
    });
    climate
}

fn rules(project: &Project, level: Level) -> Compliance {
    check(project, &climate(), level).unwrap()
}

const NEW: Level = Level::NewNearlyZeroEnergy;

/// The example house as two zones of the same size, side by side.
fn halves() -> Project {
    let mut project = example_house();
    let zone = &mut project.zones[0];
    zone.floor_area_m2 /= 2.0;
    zone.air_volume_m3 /= 2.0;
    zone.supply_air_l_s /= 2.0;
    zone.exhaust_air_l_s /= 2.0;
    for part in &mut zone.parts {
        part.area_m2 /= 2.0;
        if let Exposure::Ground { perimeter_m } = &mut part.exposure {
            *perimeter_m /= 2.0;
        }
    }
    for window in &mut zone.windows {
        window.area_m2 /= 2.0;
    }
    for bridge in &mut zone.thermal_bridges {
        bridge.length_m /= 2.0;
    }
    let mut other = zone.clone();
    other.id = 2;
    project.zones.push(other);
    project
}

fn heating_kwh(results: &Results) -> f64 {
    results.year.space_heating
}

#[test]
fn a_house_divided_into_zones_needs_the_same_heat() {
    let whole = heating_kwh(&calculate(&example_house(), &climate()).unwrap());
    let divided = heating_kwh(&calculate(&halves(), &climate()).unwrap());
    assert!((divided / whole - 1.0).abs() < 1e-3, "{divided} {whole}");
}

#[test]
fn supply_in_one_zone_and_extraction_in_another_share_the_heat_recovery() {
    let whole = heating_kwh(&calculate(&example_house(), &climate()).unwrap());
    let mut project = halves();
    let house = example_house();
    project.zones[0].supply_air_l_s = house.zones[0].supply_air_l_s;
    project.zones[0].exhaust_air_l_s = 0.0;
    project.zones[1].supply_air_l_s = 0.0;
    project.zones[1].exhaust_air_l_s = house.zones[0].exhaust_air_l_s;
    let results = calculate(&project, &climate()).unwrap();
    // The supplied zone is cooler and the other warmer, so the need is close but not the same.
    let divided = heating_kwh(&results);
    assert!((divided / whole - 1.0).abs() < 0.05, "{divided} {whole}");
    // The extraction draws its air from the other zone, not from outdoors.
    let mean = |zone: usize| {
        let hours = &results.simulation.zones[zone];
        hours.iter().map(|h| h.infiltration_l_s).sum::<f64>() / hours.len() as f64
    };
    assert!(mean(1) < 5.0, "{}", mean(1));
}

#[test]
fn any_mix_of_supply_and_extraction_keeps_the_balance() {
    for (supply_l_s, exhaust_l_s) in [(0.0, 0.0), (54.0, 0.0), (0.0, 56.0), (80.0, 20.0)] {
        for airtight in [false, true] {
            let mut project = halves();
            project.zones[0].supply_air_l_s = supply_l_s;
            project.zones[0].exhaust_air_l_s = 0.0;
            project.zones[1].supply_air_l_s = 0.0;
            project.zones[1].exhaust_air_l_s = exhaust_l_s;
            if airtight {
                for construction in &mut project.constructions {
                    construction.leakage_50pa_l_sm2 = 0.0;
                }
                for window in &mut project.window_types {
                    window.leakage_50pa_l_sm2 = 0.0;
                }
            }
            let year = calculate(&project, &climate()).unwrap().year;
            let case = format!("{supply_l_s} {exhaust_l_s} {airtight}");
            let difference = year.supplied() - year.emitted();
            assert!(difference.abs() < 1e-3 * year.emitted(), "{case}: {year:?}");
        }
    }
}

#[test]
fn typical_air_is_not_halved_when_it_passes_through_two_zones() {
    let mut project = halves();
    project.zones[0].exhaust_air_l_s = 0.0;
    project.zones[1].supply_air_l_s = 0.0;
    let typical = with_typical_use(&project);
    let supplied: f64 = typical.zones.iter().map(|z| z.supply_air_l_s).sum();
    assert!((supplied - 0.35 * 160.0).abs() < 1e-9, "{supplied}");
    let whole = rules(&example_house(), NEW).electric_power.value;
    let divided = rules(&project, NEW).electric_power.value;
    assert!((divided / whole - 1.0).abs() < 0.05, "{divided} {whole}");
}

#[test]
fn a_zone_with_a_single_facade_leaks_with_the_rest_of_the_building() {
    let mut project = example_house();
    let mut north = project.zones[0].clone();
    north.id = 2;
    let faces_north = |azimuth_deg: f64| azimuth_deg == 0.0;
    let is_wall = |exposure: Exposure| match exposure {
        Exposure::Outdoor(o) if o.tilt_deg == 90.0 => Some(faces_north(o.azimuth_deg)),
        _ => None,
    };
    let south = &mut project.zones[0];
    south.parts.retain(|p| is_wall(p.exposure) != Some(true));
    south
        .windows
        .retain(|w| !faces_north(w.orientation.azimuth_deg));
    north.parts.retain(|p| is_wall(p.exposure) == Some(true));
    north
        .windows
        .retain(|w| faces_north(w.orientation.azimuth_deg));
    north.thermal_bridges.clear();
    project.zones.push(north);
    let results = calculate(&project, &climate()).unwrap();
    let leaking: f64 = results.simulation.zones[1]
        .iter()
        .map(|h| h.infiltration_l_s)
        .sum::<f64>()
        / 8760.0;
    assert!(leaking > 0.5, "{leaking}");
}

#[test]
fn a_cooling_coil_alone_does_not_cool_what_the_recovery_has_heated() {
    let mut project = example_house();
    let unit = &mut project.air_handling_units[0];
    unit.heat_supply_to_c = None;
    unit.cool_supply_to_c = Some(17.0);
    project.plant.cooling = Some(CoolingSource::Chiller { cop: 3.0 });
    let winter = calculate(&project, &steady(0.0)).unwrap();
    assert_eq!(winter.year.cooling, 0.0);
    assert!(winter.year.recovered > 0.0);
}

#[test]
fn open_windows_help_on_a_day_warmer_than_the_airing_limit() {
    let mut project = example_house();
    project.operating_cases[0].activity_electricity_w_m2 = 30.0;
    let indoors = |outdoor_c: f64| {
        let results = calculate(&project, &steady(outdoor_c)).unwrap();
        results.simulation.zones[0].last().unwrap().indoor_c
    };
    let (just_below, just_above) = (indoors(23.9), indoors(24.1));
    assert!(just_above > 24.1);
    assert!(
        (just_above - just_below).abs() < 0.5,
        "{just_below} {just_above}"
    );
}

#[test]
fn a_cooler_works_before_the_windows_open_to_warmer_air() {
    let mut project = example_house();
    project.operating_cases[0].cool_to_c = Some(24.0);
    project.plant.cooling = Some(CoolingSource::Chiller { cop: 3.0 });
    let hot = calculate(&project, &steady(28.0)).unwrap();
    assert_eq!(hot.year.airing, 0.0);
    assert!((hot.simulation.zones[0][5000].indoor_c - 24.0).abs() < 1e-6);
}

#[test]
fn fans_move_the_same_heat_per_litre_in_all_weather() {
    let mut project = example_house();
    project.air_handling_units[0].heat_recovery = None;
    let results = calculate(&project, &steady(-20.0)).unwrap();
    let hour = &results.simulation.zones[0][100];
    let per_litre = hour.ventilation_w / (54.0 * (hour.indoor_c + 20.0));
    // 0.335 Wh/m³K, the usual figure for air at 20 °C.
    assert!((per_litre - 0.335 * 3.6).abs() < 0.01, "{per_litre}");
}

#[test]
fn an_exhaust_air_pump_reaches_its_rated_cop_at_the_rating_point() {
    let mut pump = example_house().plant.heat_pump.unwrap();
    pump.source = HeatSource::ExhaustAir { coldest_c: -5.0 };
    pump.rated_source_c = 20.0;
    pump.rated_supply_c = 35.0;
    pump.rated_cop = 3.4;
    // Air that goes in at 20 °C and leaves at -5 °C.
    assert!((pump.cop(7.5, 35.0) - 3.4).abs() < 1e-9);
    assert!((pump.capacity_w(7.5) - pump.rated_heat_w).abs() < 1e-9);
}

/// The example house and a workshop of the same size.
fn with_workshop(category: Category) -> Project {
    let mut project = halves();
    project.zones[1].category = category;
    project
}

#[test]
fn a_workshop_counts_in_the_envelope_but_not_in_the_energy() {
    let house = rules(&halves(), NEW);
    let mixed = rules(&with_workshop(Category::NotCounted), NEW);
    assert_eq!(mixed.typical.floor_area_m2, 80.0);
    assert_eq!(mixed.mean_u.value, house.mean_u.value);
    // 0.40 for the house and 0.50 for the workshop.
    assert!((mixed.mean_u.limit.unwrap() - 0.45).abs() < 1e-12);
    // 20 + 80 x 0.9 for the 80 m² that are left.
    assert!((mixed.energy_performance.unwrap().limit.unwrap() - 92.0).abs() < 1e-9);
}

#[test]
fn a_building_without_anything_to_count_gets_no_verdict() {
    let mut project = example_house();
    project.zones[0].category = Category::NotCounted;
    assert!(matches!(
        check(&project, &climate(), NEW),
        Err(ComplianceError::NothingCounted)
    ));
}

#[test]
fn a_store_kept_free_from_frost_cannot_dilute_the_energy_figure() {
    let mut project = halves();
    project.operating_cases.push(OperatingCase {
        id: 9,
        heat_to_c: 5.0,
        ..project.operating_cases[0].clone()
    });
    project.zones[1].operating_case = 9;
    assert!(matches!(
        check(&project, &climate(), NEW),
        Err(ComplianceError::TooColdToCount(_))
    ));
}

#[test]
fn an_existing_building_is_only_judged_on_its_energy() {
    let mut project = example_house();
    project.plant.boiler.carrier = EnergyCarrier::FossilFuel;
    let existing = rules(&project, Level::Existing);
    assert!(existing.energy_performance.unwrap().is_met().is_some());
    assert_eq!(existing.mean_u.is_met(), None);
    assert_eq!(existing.electric_power.is_met(), None);
    let new = rules(&project, NEW);
    assert_eq!(existing.mean_u.value, new.mean_u.value);
    assert!(new.mean_u.is_met().is_some());
}

#[test]
fn a_new_building_that_burns_oil_fails_whatever_its_figures() {
    let mut project = example_house();
    assert_eq!(rules(&project, NEW).is_fossil_rule_met(), Some(true));
    project.plant.boiler.carrier = EnergyCarrier::FossilFuel;
    assert_eq!(rules(&project, NEW).is_fossil_rule_met(), Some(false));
    let zero = rules(&project, Level::NewZeroEmission);
    assert_eq!(zero.is_fossil_rule_met(), Some(false));
    // Whether an old boiler may stay depends on the alteration.
    let existing = rules(&project, Level::Existing);
    assert_eq!(existing.is_fossil_rule_met(), None);
}

#[test]
fn the_storeys_of_the_building_set_the_limit_for_all_its_zones() {
    let mut project = halves();
    project.zones[1].storeys = 1;
    assert_eq!(rules(&project, NEW).mean_u.limit, Some(0.40));
}

#[test]
fn the_users_own_airing_limit_does_not_change_the_energy_figure() {
    let value = |limit_c| {
        let mut project = example_house();
        project.operating_cases[0].air_out_above_c = Some(limit_c);
        rules(&project, NEW).energy_performance.unwrap().value
    };
    assert_eq!(value(22.0), value(27.0));
}

#[test]
fn deductions_for_efficient_installations_lower_typical_use() {
    let mut project = example_house();
    let before = rules(&project, NEW).energy_performance.unwrap().value;
    project.deductions.outdoor_air_share = 0.1;
    project.deductions.hot_water_share = 0.2;
    let typical = with_typical_use(&project);
    let zone = &typical.zones[0];
    let flow = zone.supply_air_l_s.max(zone.exhaust_air_l_s);
    assert!((flow - 0.9 * 0.35 * 160.0).abs() < 1e-9);
    let water = typical.operating_cases[0].hot_water_w_m2 * 8.76;
    assert!((water - 16.0).abs() < 1e-9);
    let after = rules(&project, NEW).energy_performance.unwrap().value;
    assert!(after < before, "{after} {before}");
}

#[test]
fn areas_that_add_up_to_a_limit_reach_it() {
    let mut project = halves();
    let mut third = project.zones[0].clone();
    third.id = 3;
    project.zones.push(third);
    for (zone, area_m2) in project.zones.iter_mut().zip([10.2, 21.9, 17.9]) {
        zone.floor_area_m2 = area_m2;
    }
    assert_eq!(project.floor_area_m2(), 50.0);
    assert!(check(&project, &climate(), NEW).is_ok());
}
