//! Buildings divided into zones: the air that zones share, and the rules for parts of a building.

#![allow(
    clippy::unwrap_used,
    reason = "a failing helper points at the test that called it"
)]

use dygn_core::climate::{Climate, Weather};
use dygn_core::compliance::{Compliance, ComplianceError, Level, check, with_typical_use};
use dygn_core::conduction::u_value;
use dygn_core::doubts::{Doubt, doubts};
use dygn_core::library::example_house;
use dygn_core::model::{
    AirFrom, Category, CoolingSource, EnergyCarrier, Exposure, HeatSource, OperatingCase, Part,
    Project,
};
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
    project.plant.cooling = Some(CoolingSource::Chiller {
        cop: 3.0,
        rated: None,
    });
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
    project.plant.cooling = Some(CoolingSource::Chiller {
        cop: 3.0,
        rated: None,
    });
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
    let mut pump = example_house().plant.heat_pumps.remove(0);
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

/// The two halves with a wall between them, one of them heated to `cool_c`.
fn with_partition(cool_c: f64) -> Project {
    let mut project = halves();
    project.operating_cases.push(OperatingCase {
        id: 9,
        heat_to_c: cool_c,
        ..project.operating_cases[0].clone()
    });
    project.zones[1].operating_case = 9;
    project.zones[0].parts.push(Part {
        name: "Lägenhetsskiljande vägg".to_owned(),
        construction: 1,
        area_m2: 40.0,
        exposure: Exposure::Zone { id: 2 },
        height_m: 1.5,
    });
    project
}

fn assert_balanced(results: &Results, case: &str) {
    let year = &results.year;
    let difference = year.supplied() - year.emitted();
    assert!(difference.abs() < 1e-3 * year.emitted(), "{case}: {year:?}");
}

#[test]
fn heat_through_a_partition_follows_its_u_value() {
    let project = with_partition(16.0);
    let results = calculate(&project, &steady(-10.0)).unwrap();
    let [warm, cool] = [0, 1].map(|zone: usize| results.simulation.zones[zone][8000]);
    // Both sides hold their temperature, and the wall answers to a mix of the air and the surfaces.
    let felt_c = |hour: &ZoneHour| {
        let radiant_c = 2.0 * hour.operative_c - hour.indoor_c;
        hour.indoor_c / 3.0 + radiant_c * 2.0 / 3.0
    };
    let construction = project.construction(1).unwrap();
    let u = u_value(&construction.slabs(), 0.13, 0.13) + construction.extra_u_w_m2k;
    let expected = u * 40.0 * (felt_c(&warm) - felt_c(&cool));
    assert!(expected > 10.0, "{expected}");
    assert!((warm.to_zones_w / expected - 1.0).abs() < 0.01, "{warm:?}");
}

#[test]
fn what_one_zone_loses_through_a_partition_the_other_gets() {
    let results = calculate(&with_partition(16.0), &climate()).unwrap();
    let zones = &results.simulation.zones;
    let mut given_wh = 0.0;
    for (warm, cool) in zones[0].iter().zip(&zones[1]) {
        assert!((warm.to_zones_w + cool.to_zones_w).abs() < 1e-9);
        given_wh += warm.to_zones_w;
    }
    assert!(given_wh > 0.0);
    assert_balanced(&results, "partition");
}

#[test]
fn a_partition_gives_the_same_result_entered_in_either_zone() {
    let project = with_partition(16.0);
    let mut turned = project.clone();
    let mut part = turned.zones[0].parts.pop().unwrap();
    let mut construction = turned.construction(part.construction).unwrap().clone();
    construction.id = 99;
    construction.layers.reverse();
    turned.constructions.push(construction);
    part.construction = 99;
    part.exposure = Exposure::Zone { id: 1 };
    turned.zones[1].parts.push(part);
    let [one, other] = [project, turned].map(|p| heating_kwh(&calculate(&p, &climate()).unwrap()));
    assert!((one - other).abs() < 1e-3, "{one} {other}");
}

#[test]
fn a_zone_can_border_on_nothing_but_other_zones() {
    let mut project = with_partition(16.0);
    let inner = &mut project.zones[1];
    inner.parts.clear();
    inner.windows.clear();
    inner.thermal_bridges.clear();
    inner.supply_air_l_s = 0.0;
    inner.exhaust_air_l_s = 0.0;
    project.operating_cases[0].heat_to_c = 22.0;
    let results = calculate(&project, &steady(0.0)).unwrap();
    // Without losses of its own, it gets as warm as its neighbour or warmer.
    let inner = results.simulation.zones[1][8000];
    assert!(inner.indoor_c > 21.5, "{inner:?}");
    assert_eq!(inner.heating_w, 0.0);
    assert_balanced(&results, "inner zone");
}

fn led(from: u32, flow_l_s: f64) -> Vec<AirFrom> {
    vec![AirFrom {
        zone: from,
        flow_l_s,
    }]
}

#[test]
fn zones_that_mix_their_air_approach_each_other_and_keep_the_balance() {
    let difference_k = |flow_l_s: f64| {
        let mut project = with_partition(16.0);
        project.zones[1].max_heating_w = Some(0.0);
        project.zones[0].air_from = led(2, flow_l_s);
        project.zones[1].air_from = led(1, flow_l_s);
        let results = calculate(&project, &climate()).unwrap();
        assert_balanced(&results, &format!("{flow_l_s} l/s"));
        let zones = &results.simulation.zones;
        zones[0][100].indoor_c - zones[1][100].indoor_c
    };
    let [none, door, hall] = [0.0, 50.0, 100_000.0].map(difference_k);
    assert!(none > 2.0, "{none}");
    assert!((0.2..none - 0.5).contains(&door), "{door} {none}");
    assert!(hall.abs() < 0.01, "{hall}");
}

#[test]
fn air_can_be_led_from_the_bedrooms_through_the_hall_to_the_bathroom() {
    let mut project = halves();
    let mut hall = project.zones[0].clone();
    hall.id = 3;
    project.zones.push(hall);
    let flows = [
        (54.0, 0.0, vec![]),
        (0.0, 54.0, led(3, 54.0)),
        (0.0, 0.0, led(1, 54.0)),
    ];
    for (zone, (supply_l_s, exhaust_l_s, air_from)) in project.zones.iter_mut().zip(flows) {
        zone.supply_air_l_s = supply_l_s;
        zone.exhaust_air_l_s = exhaust_l_s;
        zone.air_from = air_from;
    }
    // Without leaks and wind, the hall gets nothing but the air from the bedrooms.
    for construction in &mut project.constructions {
        construction.leakage_50pa_l_sm2 = 0.0;
    }
    for window in &mut project.window_types {
        window.leakage_50pa_l_sm2 = 0.0;
    }
    project.operating_cases.push(OperatingCase {
        id: 9,
        heat_to_c: 24.0,
        ..project.operating_cases[0].clone()
    });
    project.zones[2].operating_case = 9;
    let results = calculate(&project, &steady(-10.0)).unwrap();
    let [bedrooms, bathroom, hall] = [0, 1, 2].map(|z: usize| results.simulation.zones[z][8000]);
    let w_k = hall.ventilation_w / (hall.indoor_c - bedrooms.indoor_c);
    assert!((w_k / (54.0 * 0.335 * 3.6) - 1.0).abs() < 0.01, "{w_k}");
    // The bathroom is heated by the warmer air of the hall.
    assert!(bathroom.ventilation_w < 0.0, "{bathroom:?}");
    assert_balanced(&results, "led air");
}

#[test]
fn a_cold_neighbour_that_is_not_counted_still_costs_heat() {
    let figures = |cool_c: f64| {
        let mut project = with_partition(cool_c);
        project.zones[1].category = Category::NotCounted;
        let result = rules(&project, NEW);
        let energy = result.energy_performance.unwrap().value;
        (energy, result.electric_power.value, result.mean_u.value)
    };
    let (warm, cold) = (figures(21.0), figures(12.0));
    // About 5 W/K through the wall, 9 K for most of the year, from a heat pump.
    assert!(cold.0 > warm.0 + 0.5, "{cold:?} {warm:?}");
    assert!(cold.1 > warm.1, "{cold:?} {warm:?}");
    // A wall inside the building isn't part of its envelope.
    assert_eq!(cold.2, rules(&halves(), NEW).mean_u.value);
}

#[test]
fn design_power_counts_the_air_that_is_led_to_a_zone_only_once() {
    let mut project = halves();
    project.zones[0].exhaust_air_l_s = 0.0;
    project.zones[1].supply_air_l_s = 0.0;
    let shared = rules(&project, NEW).electric_power.value;
    // Naming the way the air takes doesn't change where it comes from.
    project.zones[1].air_from = led(1, 56.0 / 2.0);
    let named = rules(&project, NEW).electric_power.value;
    assert!((named - shared).abs() < 1e-9, "{named} {shared}");
}

#[test]
fn a_zone_cannot_border_on_itself_or_on_one_that_is_gone() {
    let problems = |id: u32| {
        let mut project = with_partition(16.0);
        project.zones[0].parts.last_mut().unwrap().exposure = Exposure::Zone { id };
        let of_wall = validate(&project);
        let mut project = halves();
        project.zones[0].air_from = led(id, 10.0);
        [of_wall, validate(&project)].map(|found| {
            let problems = found.into_iter().map(|f| (f.place, f.problem));
            problems.collect::<Vec<_>>()
        })
    };
    let here = Place::Zone(1);
    assert_eq!(
        problems(1),
        [
            vec![(here, Problem::ToItself)],
            vec![(here, Problem::ToItself)]
        ]
    );
    let gone = vec![(here, Problem::Missing("zone"))];
    assert_eq!(problems(7), [gone.clone(), gone]);
    assert_eq!(problems(2), [vec![], vec![]]);
}

#[test]
fn a_wall_entered_from_both_sides_is_pointed_out() {
    let mut project = with_partition(16.0);
    let twice = |project: &Project| {
        let results = calculate(project, &climate()).unwrap();
        doubts(project, &results).contains(&Doubt::PartitionTwice { zone: 1, other: 2 })
    };
    assert!(!twice(&project));
    let mut part = project.zones[0].parts.last().unwrap().clone();
    part.exposure = Exposure::Zone { id: 1 };
    project.zones[1].parts.push(part.clone());
    assert!(twice(&project));
    project.zones[1].parts.last_mut().unwrap().area_m2 = 12.0;
    assert!(!twice(&project));
}

#[test]
fn air_that_only_moves_between_zones_does_not_air_the_building() {
    let is_unaired = |project: &Project| match check(project, &climate(), NEW) {
        Err(ComplianceError::NoAirFlow(name)) => name == project.zones[0].name,
        Err(other) => panic!("{other}"),
        Ok(_) => false,
    };
    let mut project = halves();
    for zone in &mut project.zones {
        zone.supply_air_l_s = 0.0;
        zone.exhaust_air_l_s = 0.0;
    }
    project.zones[0].air_from = led(2, 30.0);
    project.zones[1].air_from = led(1, 30.0);
    assert!(is_unaired(&project));
    // The fans of a workshop don't air the flats next to it.
    project.zones[1].supply_air_l_s = 30.0;
    assert!(!is_unaired(&project));
    project.zones[1].category = Category::NotCounted;
    assert!(is_unaired(&project));
}

#[test]
fn fans_that_stand_still_in_a_zone_left_out_cost_no_power() {
    let power = |project: &Project| rules(project, NEW).electric_power.value;
    let mut project = with_partition(12.0);
    project.zones[1].category = Category::NotCounted;
    let running = power(&project);
    project
        .operating_cases
        .last_mut()
        .unwrap()
        .ventilation_share = 0.0;
    let stopped = power(&project);
    project
        .operating_cases
        .last_mut()
        .unwrap()
        .ventilation_share = 1.0;
    project.zones[1].supply_air_l_s = 0.0;
    project.zones[1].exhaust_air_l_s = 0.0;
    let without = power(&project);
    assert!((stopped - without).abs() < 1e-9, "{stopped} {without}");
    assert!((stopped - running).abs() > 1e-3, "{stopped} {running}");
}

#[test]
fn windows_still_open_in_time_when_zones_share_a_lot_of_air() {
    let mut project = halves();
    for (zone, share) in project.zones.iter_mut().zip([2.0, 0.2]) {
        for window in &mut zone.windows {
            window.area_m2 *= share;
        }
    }
    project.zones[0].air_from = led(2, 10_000.0);
    project.zones[1].air_from = led(1, 10_000.0);
    let climate = climate();
    let results = calculate(&project, &climate).unwrap();
    assert_balanced(&results, "much air");
    let limit_c = project.operating_cases[0].air_out_above_c.unwrap();
    for hours in &results.simulation.zones {
        for (hour, weather) in hours.iter().zip(&climate.hours) {
            let is_cooler_outside = weather.temperature_c < limit_c - 1.0;
            let is_shut = hour.airing_w < 1.0;
            assert!(
                !(is_cooler_outside && is_shut && hour.indoor_c > limit_c + 0.1),
                "{hour:?}"
            );
            assert!(
                hour.airing_w < 1.0 || hour.indoor_c > limit_c - 0.1,
                "{hour:?}"
            );
        }
    }
}
