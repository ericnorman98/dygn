//! Water vapour in the air, and the heat it takes and gives.

#![allow(
    clippy::unwrap_used,
    reason = "a failing helper points at the test that called it"
)]

use dygn_core::climate::{Climate, Weather};
use dygn_core::compliance::{Level, check};
use dygn_core::library::example_house;
use dygn_core::model::{
    AirFrom, Boiler, CoolingSource, EnergyCarrier, HeatSource, Humidifier, HumidifierHeat, Project,
};
use dygn_core::moist_air::{
    EVAPORATION_J_KG, at_relative_humidity_kg_kg, relative_humidity, saturated_kg_kg,
};
use dygn_core::results::{Results, calculate};
use dygn_core::simulate::{SimulationError, ZoneHour};
use dygn_core::validate::{Place, Problem, validate};

/// Air of 20 °C, which fan flows are stated for.
const AIR_KG_M3: f64 = 1.204;

fn climate() -> Climate {
    Climate::from_library("goteborg").unwrap()
}

/// Weather that stays the same all year, without wind and sun.
fn steady(temperature_c: f64, relative_humidity: Option<f64>) -> Climate {
    let mut climate = climate();
    climate.hours.fill(Weather {
        temperature_c,
        wind_speed_m_s: 0.0,
        wind_direction_deg: 0.0,
        global_horizontal_w_m2: 0.0,
        direct_normal_w_m2: 0.0,
        relative_humidity,
    });
    climate
}

fn last_hour(project: &Project, climate: &Climate) -> ZoneHour {
    let results = calculate(project, climate).unwrap();
    results.simulation.zones[0][8759]
}

fn assert_balanced(results: &Results) {
    let year = &results.year;
    let difference = year.supplied() - year.emitted();
    assert!(difference.abs() < 1e-3 * year.emitted(), "{year:?}");
}

/// The house without leaks, so that all its air passes the fans.
fn tight_house() -> Project {
    let mut project = example_house();
    for construction in &mut project.constructions {
        construction.leakage_50pa_l_sm2 = 0.0;
    }
    for window in &mut project.window_types {
        window.leakage_50pa_l_sm2 = 0.0;
    }
    project.operating_cases[0].air_out_above_c = None;
    project.zones[0].exhaust_air_l_s = project.zones[0].supply_air_l_s;
    project
}

fn supplied_kg_s(project: &Project) -> f64 {
    project.zones[0].supply_air_l_s / 1000.0 * AIR_KG_M3
}

/// Cooled all year in a heat wave of 30 °C, over surfaces of 10 °C.
fn cooled_house() -> Project {
    let mut project = tight_house();
    project.operating_cases[0].cool_to_c = Some(25.0);
    project.plant.cooling = Some(CoolingSource::Chiller {
        cop: 3.0,
        rated: None,
    });
    project.zones[0].cooler_surface_c = Some(10.0);
    project
}

fn humidified_house(heat: HumidifierHeat) -> Project {
    let mut project = tight_house();
    project.zones[0].humidifier = Some(Humidifier {
        lowest_relative_humidity: 0.4,
        heat,
    });
    project
}

#[test]
fn indoor_air_holds_the_outdoor_vapour_and_what_people_give_off() {
    let mut project = tight_house();
    let weather = steady(-5.0, Some(0.9));
    let outdoor = at_relative_humidity_kg_kg(-5.0, 0.9);
    let empty = last_hour(&project, &weather);
    let expected = relative_humidity(empty.indoor_c, outdoor);
    assert!((empty.relative_humidity.unwrap() - expected).abs() < 1e-6);

    project.operating_cases[0].moisture_g_h_m2 = 2.0;
    let lived_in = last_hour(&project, &weather);
    let source_kg_s = 2.0 * project.zones[0].floor_area_m2 / 3.6e6;
    let indoor = outdoor + source_kg_s / supplied_kg_s(&project);
    let expected = relative_humidity(lived_in.indoor_c, indoor);
    let found = lived_in.relative_humidity.unwrap();
    assert!((found - expected).abs() < 1e-3, "{found} {expected}");
}

#[test]
fn the_climate_library_gives_humidity_and_weather_without_it_gives_none() {
    let project = example_house();
    let hours = calculate(&project, &climate()).unwrap().simulation.zones;
    let is_plausible = |h: &ZoneHour| (0.05..=1.0).contains(&h.relative_humidity.unwrap());
    assert!(hours[0].iter().all(is_plausible));
    assert_eq!(
        last_hour(&project, &steady(5.0, None)).relative_humidity,
        None
    );
}

#[test]
fn a_project_that_needs_humidity_is_not_calculated_without_it() {
    let dry = steady(5.0, None);
    let mut with_coil = cooled_house();
    with_coil.zones[0].cooler_surface_c = None;
    assert!(calculate(&with_coil, &dry).is_ok());
    with_coil.air_handling_units[0].cool_supply_to_c = Some(18.0);
    with_coil.air_handling_units[0].coil_surface_c = Some(8.0);
    for project in [
        cooled_house(),
        with_coil,
        humidified_house(HumidifierHeat::Electricity),
    ] {
        assert!(matches!(
            calculate(&project, &dry),
            Err(SimulationError::UnknownHumidity)
        ));
        // One hour without a value is enough.
        let mut gap = climate();
        gap.hours[100].relative_humidity = None;
        assert!(calculate(&project, &gap).is_err());
        assert!(calculate(&project, &climate()).is_ok());
    }
}

#[test]
fn cooling_a_room_dries_its_air_and_costs_more_than_the_temperature_tells() {
    let project = cooled_house();
    let hour = last_hour(&project, &steady(30.0, Some(0.6)));
    assert!((hour.indoor_c - 25.0).abs() < 1e-6);
    let outdoor = at_relative_humidity_kg_kg(30.0, 0.6);
    let indoor = at_relative_humidity_kg_kg(hour.indoor_c, hour.relative_humidity.unwrap());
    // What the ventilation brings in and doesn't take out has condensed.
    let condensed_w = supplied_kg_s(&project) * (outdoor - indoor) * EVAPORATION_J_KG;
    assert!(hour.condensed_w > 50.0, "{hour:?}");
    assert!((hour.condensed_w / condensed_w - 1.0).abs() < 2e-3);
    assert!((hour.cooling_need_w() - hour.cooling_w - condensed_w).abs() < 1.0);

    let mut no_surface = project.clone();
    no_surface.zones[0].cooler_surface_c = None;
    let without = last_hour(&no_surface, &steady(30.0, Some(0.6)));
    assert_eq!(without.condensed_w, 0.0);
    assert!(without.relative_humidity > hour.relative_humidity);
    // Dry outdoor air has nothing to give.
    let dry = last_hour(&project, &steady(30.0, Some(0.2)));
    assert_eq!(dry.condensed_w, 0.0);
}

#[test]
fn a_cooling_coil_condenses_the_vapour_of_the_supply_air() {
    let mut project = cooled_house();
    project.zones[0].cooler_surface_c = None;
    let unit = &mut project.air_handling_units[0];
    unit.heat_recovery = None;
    unit.heat_supply_to_c = None;
    unit.supply_fan_kw_per_m3_s = 0.0;
    unit.cool_supply_to_c = Some(16.0);
    unit.coil_surface_c = Some(9.0);
    let hour = last_hour(&project, &steady(30.0, Some(0.6)));
    // 14 of the 21 degrees down to the surface.
    let outdoor = at_relative_humidity_kg_kg(30.0, 0.6);
    let after = outdoor - 14.0 / 21.0 * (outdoor - saturated_kg_kg(9.0));
    let after = after.min(saturated_kg_kg(16.0));
    let expected_w = supplied_kg_s(&project) * (outdoor - after) * EVAPORATION_J_KG;
    assert!(
        (hour.condensed_w / expected_w - 1.0).abs() < 2e-3,
        "{hour:?}"
    );
    let indoor = relative_humidity(hour.indoor_c, after);
    assert!((hour.relative_humidity.unwrap() - indoor).abs() < 1e-6);
}

#[test]
fn condensation_keeps_the_balance_and_is_bought_as_cooling() {
    let mut project = cooled_house();
    let climate = climate();
    let damp = calculate(&project, &climate).unwrap();
    assert_balanced(&damp);
    assert!(damp.year.condensation > 1.0, "{:?}", damp.year);
    project.zones[0].cooler_surface_c = None;
    let dry = calculate(&project, &climate).unwrap();
    let more = damp.year.cooling - dry.year.cooling;
    assert!((more - damp.year.condensation).abs() < 1e-6);
    let electricity = damp.year.chiller_electricity - dry.year.chiller_electricity;
    assert!((electricity - more / 3.0).abs() < 1e-6);
}

#[test]
fn a_humidifier_holds_the_humidity_with_heat_from_where_it_is_told() {
    let weather = steady(-5.0, Some(0.9));
    let project = humidified_house(HumidifierHeat::Electricity);
    let hour = last_hour(&project, &weather);
    assert!((hour.relative_humidity.unwrap() - 0.4).abs() < 1e-9);
    let missing =
        at_relative_humidity_kg_kg(hour.indoor_c, 0.4) - at_relative_humidity_kg_kg(-5.0, 0.9);
    let expected_w = supplied_kg_s(&project) * missing * EVAPORATION_J_KG;
    assert!((hour.steam_w / expected_w - 1.0).abs() < 2e-3, "{hour:?}");
    assert_eq!(hour.evaporated_w, 0.0);

    let by_heating = last_hour(&humidified_house(HumidifierHeat::HeatingSystem), &weather);
    assert_eq!(by_heating.steam_w, 0.0);
    assert!((by_heating.evaporated_w - hour.steam_w).abs() < 1e-9);
    assert!((by_heating.heat_need_w() - hour.heat_need_w() - hour.steam_w).abs() < 1e-6);
}

#[test]
fn humidification_keeps_the_balance_and_is_bought() {
    let climate = climate();
    let bought = |project: &Project| {
        let results = calculate(project, &climate).unwrap();
        assert_balanced(&results);
        (results.year, results.bought)
    };
    let (_, plain) = bought(&tight_house());
    let (year, electric) = bought(&humidified_house(HumidifierHeat::Electricity));
    assert!(year.humidification > 100.0, "{year:?}");
    assert!((year.humidifier_electricity - year.humidification).abs() < 1e-6);
    let more = electric.total() - plain.total();
    assert!((more - year.humidification).abs() < 1e-6);
    // The heat pump evaporates the water with less electricity than it takes to boil it.
    let (year, heated) = bought(&humidified_house(HumidifierHeat::HeatingSystem));
    assert_eq!(year.humidifier_electricity, 0.0);
    let less = heated.total() - plain.total();
    assert!(less > 0.0 && less < 0.6 * more, "{less} {more}");
}

#[test]
fn an_exchanger_that_recovers_moisture_leaves_less_to_the_humidifier() {
    let mut project = humidified_house(HumidifierHeat::Electricity);
    project.air_handling_units[0].heat_supply_to_c = None;
    let weather = steady(-5.0, Some(0.9));
    let without = last_hour(&project, &weather).steam_w;
    project.air_handling_units[0].moisture_recovery = 0.6;
    let with = last_hour(&project, &weather).steam_w;
    assert!((with / without - 0.4).abs() < 0.01, "{with} {without}");
}

#[test]
fn an_exhaust_air_heat_pump_also_takes_the_heat_of_what_condenses() {
    let mut project = tight_house();
    project.air_handling_units[0].heat_recovery = None;
    project.plant.boiler = Boiler {
        carrier: EnergyCarrier::DistrictHeating,
        efficiency: 1.0,
    };
    let pump = &mut project.plant.heat_pumps[0];
    pump.source = HeatSource::ExhaustAir { coldest_c: 5.0 };
    pump.rated_heat_w = 1e5;
    pump.rated_source_c = 20.0;
    let heat_from_air = |project: &Project, weather: &Climate| {
        let results = calculate(project, weather).unwrap();
        let hour = results.plant[8759];
        (
            hour.heat_pump_heat_w - hour.heat_pump_electricity_w,
            results.simulation.zones[0][8759],
        )
    };
    let (dry_w, _) = heat_from_air(&project, &steady(-5.0, None));
    project.operating_cases[0].moisture_g_h_m2 = 8.0;
    let (damp_w, hour) = heat_from_air(&project, &steady(-5.0, Some(0.9)));
    let vapour = hour.exhaust_vapour_kg_kg.unwrap();
    let condensed_w = supplied_kg_s(&project) * (vapour - saturated_kg_kg(5.0)) * EVAPORATION_J_KG;
    assert!(condensed_w > 20.0, "{condensed_w}");
    assert!(
        (damp_w - dry_w - condensed_w).abs() < 1.0,
        "{damp_w} {dry_w}"
    );
}

#[test]
fn vapour_follows_the_air_to_the_next_zone() {
    let mut project = tight_house();
    let mut bath = project.zones[0].clone();
    bath.id = 2;
    bath.supply_air_l_s = 0.0;
    bath.exhaust_air_l_s = 0.0;
    bath.air_handling_unit = None;
    let mut damp = project.operating_cases[0].clone();
    damp.id = 9;
    damp.moisture_g_h_m2 = 2.0;
    bath.operating_case = damp.id;
    project.operating_cases.push(damp);
    project.zones.push(bath);
    let weather = steady(-5.0, Some(0.9));
    for (zone, other) in [(0, 2), (1, 1)] {
        project.zones[zone].air_from = vec![AirFrom {
            zone: other,
            flow_l_s: 5000.0,
        }];
    }
    let results = calculate(&project, &weather).unwrap();
    // Only the first zone is ventilated, so the vapour of the second leaves through it.
    let source_kg_s = 2.0 * project.zones[1].floor_area_m2 / 3.6e6;
    let outdoor = at_relative_humidity_kg_kg(-5.0, 0.9);
    let expected = outdoor + source_kg_s / supplied_kg_s(&project);
    for hours in &results.simulation.zones {
        let hour = hours[8759];
        let vapour = at_relative_humidity_kg_kg(hour.indoor_c, hour.relative_humidity.unwrap());
        assert!(
            (vapour / expected - 1.0).abs() < 0.02,
            "{vapour} {expected}"
        );
    }
}

#[test]
fn a_humidifier_on_the_heating_system_needs_power_on_the_coldest_day() {
    let power = |project: &Project| {
        let compliance = check(project, &climate(), Level::NewNearlyZeroEnergy).unwrap();
        compliance.electric_power.value
    };
    let plain = power(&tight_house());
    let boiled = power(&humidified_house(HumidifierHeat::Electricity));
    let heated = power(&humidified_house(HumidifierHeat::HeatingSystem));
    assert!((boiled - plain).abs() < 1e-9);
    assert!(heated > plain + 0.5, "{heated} {plain}");
}

#[test]
fn humidifying_counts_in_the_energy_figure_whatever_heats_the_water() {
    let climate = climate();
    let energy = |project: &Project| {
        let rules = check(project, &climate, Level::NewNearlyZeroEnergy).unwrap();
        let steam_kwh_m2 = rules.typical.year.humidifier_electricity / project.floor_area_m2();
        (rules.energy_performance.unwrap().value, steam_kwh_m2)
    };
    let (plain, _) = energy(&tight_house());
    let (boiled, steam_kwh_m2) = energy(&humidified_house(HumidifierHeat::Electricity));
    let (heated, _) = energy(&humidified_house(HumidifierHeat::HeatingSystem));
    assert!(steam_kwh_m2 > 0.5, "{steam_kwh_m2}");
    let weighted = 1.8 * steam_kwh_m2;
    assert!(
        (boiled - plain - weighted).abs() < 1e-6,
        "{boiled} {plain} {weighted}"
    );
    assert!(heated > plain + 0.1, "{heated} {plain}");
}

#[test]
fn the_users_own_moisture_does_not_change_the_energy_figure() {
    let energy = |moisture_g_h_m2: f64| {
        let mut project = humidified_house(HumidifierHeat::Electricity);
        project.operating_cases[0].moisture_g_h_m2 = moisture_g_h_m2;
        let rules = check(&project, &climate(), Level::NewNearlyZeroEnergy).unwrap();
        rules.energy_performance.unwrap().value
    };
    assert_eq!(energy(0.0), energy(6.0));
}

#[test]
fn a_coil_that_is_switched_off_condenses_nothing() {
    let mut project = tight_house();
    let unit = &mut project.air_handling_units[0];
    unit.cool_supply_to_c = None;
    // Out of range, but the coil isn't there.
    unit.coil_surface_c = Some(90.0);
    assert!(!project.needs_humidity());
    assert_eq!(validate(&project), []);
}

#[test]
fn impossible_moisture_is_refused() {
    let problems = |change: fn(&mut Project)| {
        let mut project = cooled_house();
        change(&mut project);
        validate(&project)
            .into_iter()
            .map(|finding| (finding.place, finding.problem))
            .collect::<Vec<_>>()
    };
    assert_eq!(problems(|_| {}), []);
    // The house is cooled to 25 °C, but nothing cools below the surface.
    assert_eq!(
        problems(|p| {
            p.operating_cases[0].heat_to_c = 9.0;
            p.operating_cases[0].cool_to_c = Some(10.0);
        }),
        [(Place::Zone(1), Problem::CoolerTooWarm)]
    );
    assert_eq!(
        problems(|p| {
            let unit = &mut p.air_handling_units[0];
            unit.heat_supply_to_c = None;
            unit.cool_supply_to_c = Some(14.0);
            unit.coil_surface_c = Some(15.0);
        }),
        [(Place::AirHandlingUnit(1), Problem::CoolerTooWarm)]
    );
    let is_out_of_range = |change: fn(&mut Project), name: &str| {
        problems(change).iter().any(
            |(_, problem)| matches!(problem, Problem::OutOfRange { field, .. } if *field == name),
        )
    };
    assert!(is_out_of_range(
        |p| p.zones[0].cooler_surface_c = Some(-5.0),
        "cooler_surface"
    ));
    assert!(is_out_of_range(
        |p| p.air_handling_units[0].moisture_recovery = 1.0,
        "moisture_recovery"
    ));
    assert!(is_out_of_range(
        |p| p.operating_cases[0].moisture_g_h_m2 = -1.0,
        "moisture"
    ));
    assert!(is_out_of_range(
        |p| {
            p.zones[0].humidifier = Some(Humidifier {
                lowest_relative_humidity: 40.0,
                heat: HumidifierHeat::Electricity,
            });
        },
        "lowest_humidity"
    ));
}
