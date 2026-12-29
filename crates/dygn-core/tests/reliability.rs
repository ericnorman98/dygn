//! Regression cases for projects that used to give plausible figures for the wrong service.

#![allow(
    clippy::unwrap_used,
    reason = "a failing test should show which calculation failed"
)]

use dygn_core::climate::{Climate, DesignWinter, Weather};
use dygn_core::compliance::{Envelope, Level, check, check_in_winter, with_typical_use};
use dygn_core::library::example_house;
use dygn_core::model::{
    Category, CoolingSource, Exposure, HeatSource, Project, ScheduleRule, SolarCollector,
};
use dygn_core::results::calculate;
use dygn_core::solar::Orientation;

const LEVEL: Level = Level::NewNearlyZeroEnergy;

fn climate() -> Climate {
    Climate::from_library("goteborg").unwrap()
}

fn cold_winter() -> DesignWinter {
    DesignWinter {
        temperatures_c: [-25.0; 30],
        ..DesignWinter::of("Göteborg").unwrap()
    }
}

fn daytime(operating_case: u32) -> ScheduleRule {
    ScheduleRule {
        operating_case,
        first_day: 1,
        last_day: 365,
        weekdays: [true; 7],
        from_hour: 8,
        to_hour: 20,
    }
}

#[test]
fn undersizing_the_radiators_cannot_turn_a_failure_into_a_pass() {
    let mut project = example_house();
    project.plant.heat_pumps.clear();
    let climate = climate();
    let full = check(&project, &climate, LEVEL).unwrap();
    let energy = full.energy_performance.as_ref().unwrap();
    assert_eq!(energy.is_met(), Some(false));
    project.zones[0].max_heating_w = Some(500.0);
    let actual = calculate(&project, &climate).unwrap();
    assert!(actual.simulation.zones[0].iter().any(|h| h.indoor_c < 15.0));
    let limited = check(&project, &climate, LEVEL).unwrap();
    assert_eq!(limited.energy_performance, full.energy_performance);
    assert!(
        limited.typical.simulation.zones[0]
            .iter()
            .all(|h| h.indoor_c >= 21.0 - 1e-6)
    );
}

#[test]
fn a_hot_office_with_no_cooling_estimate_cannot_pass_as_if_it_were_at_23_c() {
    let mut project = example_house();
    project.zones[0].category = Category::Office;
    project.operating_cases[0].air_out_above_c = None;
    let climate = climate();
    assert!(calculate(&project, &climate).is_ok());
    let uncooled = check(&project, &climate, LEVEL).unwrap();
    assert_eq!(uncooled.energy_performance.unwrap_err().limit_c, 23.0);
    // The envelope and the power for heating don't depend on the cooling.
    assert!(uncooled.mean_u.is_met().is_some());
    assert!(uncooled.electric_power.is_met().is_some());
    project.plant.cooling = Some(CoolingSource::Chiller {
        cop: 3.0,
        rated: None,
    });
    project.zones[0].max_cooling_w = Some(0.0);
    let rules = check(&project, &climate, LEVEL).unwrap();
    assert!(rules.typical.year.cooling > 0.0);
    assert!(
        rules.typical.simulation.zones[0]
            .iter()
            .all(|h| h.indoor_c <= 23.0 + 1e-6)
    );
}

#[test]
fn scheduled_cooling_and_building_electricity_are_counted_in_a_house() {
    let mut project = example_house();
    project.plant.cooling = Some(CoolingSource::Chiller {
        cop: 3.0,
        rated: None,
    });
    project.zones[0].schedule.push(daytime(2));
    project.operating_cases[0].air_out_above_c = None;
    let typical = check(&project, &climate(), LEVEL).unwrap().typical;
    assert!(typical.year.cooling > 0.0);
    // 12 h/day at the second case's 1.5 W/m². The other 12 h have neither lighting nor cooling.
    let lighting_kwh = 12.0 * 365.0 * 1.5 * 160.0 / 1000.0;
    assert!((typical.year.building_electricity - lighting_kwh).abs() < 1e-6);
    let gains = typical.year.building_electricity + typical.year.activity_electricity;
    assert!((gains - 3.7 * 160.0 * 8.76).abs() < 1e-6);
    for (i, hour) in typical.simulation.zones[0].iter().enumerate() {
        if !(8..20).contains(&(i % 24)) {
            assert_eq!(hour.cooling_w, 0.0);
            assert_eq!(hour.building_electricity_w, 0.0);
        }
    }
}

#[test]
fn a_stopped_fan_does_not_change_the_supply_exhaust_ratio_at_typical_use() {
    let mut project = example_house();
    project.zones[0].supply_air_l_s = 120.0;
    project.zones[0].exhaust_air_l_s = 100.0;
    project.operating_cases[0].ventilation_share = 0.0;
    let typical = with_typical_use(&project);
    let zone = &typical.zones[0];
    assert!((zone.supply_air_l_s - 0.35 * 160.0).abs() < 1e-6);
    assert!((zone.exhaust_air_l_s / zone.supply_air_l_s - 100.0 / 120.0).abs() < 1e-6);
}

#[test]
fn the_rules_must_not_erase_bad_input_before_validating_it() {
    let mut project = example_house();
    project.zones[0].operating_case = 999;
    assert!(check(&project, &climate(), LEVEL).is_err());
}

#[test]
fn a_small_building_can_be_simulated_without_issuing_an_inapplicable_verdict() {
    let mut project = example_house();
    project.zones[0].floor_area_m2 = 49.9;
    let climate = climate();
    assert!(calculate(&project, &climate).is_ok());
    assert!(check(&project, &climate, LEVEL).is_err());
    project.zones[0].floor_area_m2 = 50.0;
    assert!(check(&project, &climate, LEVEL).is_ok());
}

fn balanced_house() -> Project {
    let mut project = example_house();
    project.zones[0].supply_air_l_s = project.zones[0].exhaust_air_l_s;
    project
}

#[test]
fn design_power_respects_the_frost_limit_on_recovery() {
    let (climate, winter) = (climate(), cold_winter());
    let mut project = balanced_house();
    project.air_handling_units[0].coldest_exhaust_c = 1.0;
    project.plant.heat_pumps.clear();
    let power = |p: &Project| {
        check_in_winter(p, &climate, &winter, LEVEL)
            .unwrap()
            .electric_power
            .value
    };
    let limited = power(&project);
    project.air_handling_units[0].heat_recovery = None;
    let no_recovery = power(&project);
    // 56 l/s from 21 to 1 °C. 82 % of the 46 K difference is unavailable in this frost.
    let recovered_w = 56.0 * 3.6 * 0.335 * 20.0;
    assert!(((no_recovery - limited) * 160.0 - recovered_w).abs() < 1e-6);
}

#[test]
fn an_exhaust_pump_cannot_take_the_same_heat_twice_at_design_conditions() {
    let (climate, winter) = (climate(), cold_winter());
    let mut project = balanced_house();
    project.plant.heat_pumps[0].source = HeatSource::ExhaustAir { coldest_c: 1.0 };
    let with_pump = check_in_winter(&project, &climate, &winter, LEVEL).unwrap();
    project.plant.heat_pumps.clear();
    let direct = check_in_winter(&project, &climate, &winter, LEVEL).unwrap();
    // The heat recovery already leaves the exhaust at the pump's lower temperature limit.
    assert!((with_pump.electric_power.value - direct.electric_power.value).abs() < 1e-6);
}

#[test]
fn an_internal_partition_has_the_same_heat_capacity_when_reversed() {
    let mut project = example_house();
    let before = check(&project, &climate(), LEVEL).unwrap();
    // The two finishes of this internal timber floor are different. Both see the same room.
    let floor = project
        .constructions
        .iter_mut()
        .find(|c| c.id == 6)
        .unwrap();
    floor.layers.reverse();
    let after = check(&project, &climate(), LEVEL).unwrap();
    assert!((before.time_constant_h - after.time_constant_h).abs() < 1e-6);
}

#[test]
fn the_unheated_space_reduction_applies_to_the_u_value_addition_too() {
    let mut project = example_house();
    let wall = &mut project.zones[0].parts[0];
    wall.exposure = Exposure::Unheated { reduction: 0.0 };
    let mut single = project.zones[0].clone();
    single.parts.truncate(1);
    single.windows.clear();
    single.thermal_bridges.clear();
    assert_eq!(Envelope::of(&project, &[single]).loss_w_k, 0.0);
}

#[test]
fn a_collector_cannot_credit_solar_energy_from_warm_air_in_the_dark() {
    let mut climate = climate();
    climate.hours.fill(Weather {
        temperature_c: 20.0,
        wind_speed_m_s: 0.0,
        wind_direction_deg: 0.0,
        global_horizontal_w_m2: 0.0,
        direct_normal_w_m2: 0.0,
        relative_humidity: None,
    });
    let mut project = example_house();
    let without = calculate(&project, &climate).unwrap();
    project.plant.solar_collector = Some(SolarCollector {
        area_m2: 6.0,
        orientation: Orientation {
            azimuth_deg: 180.0,
            tilt_deg: 45.0,
        },
        zero_loss_efficiency: 0.75,
        loss_w_m2k: 4.0,
        tank_l: 300.0,
    });
    let with = calculate(&project, &climate).unwrap();
    assert_eq!(with.year.solar_heat, 0.0);
    assert_eq!(with.bought.total(), without.bought.total());
}

#[test]
fn a_bad_hour_cannot_poison_a_whole_year_passed_directly_to_the_engine() {
    let mut climate = climate();
    climate.hours[123].temperature_c = f64::NAN;
    assert!(calculate(&example_house(), &climate).is_err());
}

#[test]
fn a_passive_office_that_stays_cool_needs_no_invented_chiller() {
    let mut project = example_house();
    project.zones[0].category = Category::Office;
    let mut climate = climate();
    climate.hours.fill(Weather {
        temperature_c: -5.0,
        wind_speed_m_s: 0.0,
        wind_direction_deg: 0.0,
        global_horizontal_w_m2: 0.0,
        direct_normal_w_m2: 0.0,
        relative_humidity: None,
    });
    let typical = check(&project, &climate, LEVEL).unwrap().typical;
    assert_eq!(typical.year.cooling, 0.0);
    assert!(
        typical.simulation.zones[0]
            .iter()
            .all(|h| h.indoor_c <= 23.0)
    );
}

#[test]
fn missing_air_distribution_and_excess_internal_gains_need_an_engineers_input() {
    use dygn_core::compliance::ComplianceError;

    let mut project = example_house();
    let climate = climate();
    project.zones[0].supply_air_l_s = 0.0;
    project.zones[0].exhaust_air_l_s = 0.0;
    assert!(matches!(
        check(&project, &climate, LEVEL),
        Err(ComplianceError::NoAirFlow(_))
    ));
    project.zones[0].exhaust_air_l_s = 56.0;
    project.operating_cases[0].building_electricity_w_m2 = 4.0;
    assert!(matches!(
        check(&project, &climate, LEVEL),
        Err(ComplianceError::ExcessBuildingGains(_))
    ));
    assert!(calculate(&project, &climate).is_ok());
}

#[test]
fn an_operating_case_shared_by_two_categories_gets_independent_typical_values() {
    let mut project = example_house();
    let mut office = project.zones[0].clone();
    office.id = 2;
    office.category = Category::Office;
    project.zones.push(office);
    project.plant.cooling = Some(CoolingSource::DistrictCooling);
    let typical = with_typical_use(&project);
    let uses: Vec<_> = typical
        .zones
        .iter()
        .map(|z| typical.operating_case(z.case_at(0)).unwrap())
        .collect();
    assert_eq!(uses[0].cool_to_c, None);
    assert_eq!(uses[1].cool_to_c, Some(23.0));
    assert_ne!(uses[0].hot_water_w_m2, uses[1].hot_water_w_m2);
}

#[test]
fn independent_zones_use_their_own_design_temperature_differences() {
    let (climate, winter) = (climate(), cold_winter());
    let mut house = balanced_house();
    house.plant.heat_pumps.clear();
    let mut store = house.clone();
    store.zones[0].category = Category::Other;
    store.zones[0].windows.clear();
    store.zones[0].id = 2;
    let mut mixed = house.clone();
    mixed.zones.extend(store.zones.clone());
    // Each separate building has a circulation loop. Keep both in the combined calculation.
    mixed.plant.circulation_loss_w += store.plant.circulation_loss_w;
    let watts = |p: &Project| {
        check_in_winter(p, &climate, &winter, LEVEL)
            .unwrap()
            .electric_power
            .value
            * p.floor_area_m2()
    };
    assert!((watts(&mixed) - watts(&house) - watts(&store)).abs() < 1e-6);
}

#[test]
fn an_exhaust_air_pump_without_a_source_must_leave_the_load_to_the_boiler() {
    use dygn_core::systems::{Delivered, Sources, run_heat_pumps};

    let mut pump = example_house().plant.heat_pumps.remove(0);
    pump.source = HeatSource::ExhaustAir { coldest_c: 1.0 };
    // A very low part-load COP can hit the model's lower bound of 1.
    pump.rated_cop = 1.1;
    let sources = Sources {
        outdoor_c: -25.0,
        ..Default::default()
    };
    let loads = run_heat_pumps(&[pump], &sources, (500.0, 60.0), (1000.0, 55.0));
    assert_eq!(loads, Delivered::default());
}

#[test]
fn unmet_hours_follow_the_schedule_and_exclude_warmup_and_passive_hours() {
    let mut project = example_house();
    project.zones[0].schedule.push(daytime(2));
    project.plant.cooling = Some(CoolingSource::DistrictCooling);
    let mut climate = climate();
    climate.hours.fill(Weather {
        temperature_c: 30.0,
        wind_speed_m_s: 0.0,
        wind_direction_deg: 0.0,
        global_horizontal_w_m2: 0.0,
        direct_normal_w_m2: 0.0,
        relative_humidity: None,
    });
    let full = calculate(&project, &climate).unwrap();
    assert_eq!(full.simulation.unmet_hours[0], Default::default());
    project.zones[0].max_cooling_w = Some(0.0);
    let limited = calculate(&project, &climate).unwrap();
    assert_eq!(limited.simulation.unmet_hours[0].cooling, 12 * 365);
    assert_eq!(limited.simulation.unmet_hours[0].heating, 0);
}

#[test]
fn cooling_that_holds_23_c_keeps_the_24_c_windows_closed() {
    let mut project = example_house();
    project.zones[0].category = Category::Office;
    project.operating_cases[0].cool_to_c = Some(23.0);
    project.plant.cooling = Some(CoolingSource::Chiller {
        cop: 3.0,
        rated: None,
    });
    let climate = climate();
    let active = calculate(&project, &climate).unwrap();
    let typical = check(&project, &climate, LEVEL).unwrap().typical;
    for run in [&active, &typical] {
        assert!(run.year.cooling > 0.0);
        assert!(
            run.simulation.zones[0].iter().all(|h| h.airing_w >= -1e-6),
            "airing must not bring heat into a cooled room"
        );
        assert_eq!(run.year.airing, 0.0);
    }
    project.operating_cases[0].air_out_above_c = None;
    let closed = calculate(&project, &climate).unwrap();
    assert_eq!(active.year.cooling, closed.year.cooling);
}

#[test]
fn windows_help_limited_cooling_only_when_the_room_reaches_the_opening_temperature() {
    let mut project = example_house();
    project.operating_cases[0].cool_to_c = Some(23.0);
    project.plant.cooling = Some(CoolingSource::DistrictCooling);
    project.zones[0].max_cooling_w = Some(500.0);
    let limited = calculate(&project, &climate()).unwrap();
    assert!(limited.year.airing > 0.0);
    for hour in &limited.simulation.zones[0] {
        if hour.airing_w.abs() > 1e-6 {
            assert!(hour.indoor_c >= 24.0 - 1e-6, "{}", hour.indoor_c);
            assert!((hour.cooling_w - 500.0).abs() < 1e-6);
            assert!(hour.airing_w > 0.0);
        }
    }
}

#[test]
fn at_the_same_temperature_free_cooling_still_gets_priority() {
    let mut project = example_house();
    project.operating_cases[0].cool_to_c = Some(24.0);
    project.plant.cooling = Some(CoolingSource::DistrictCooling);
    let climate = climate();
    let open = calculate(&project, &climate).unwrap();
    project.operating_cases[0].air_out_above_c = None;
    let closed = calculate(&project, &climate).unwrap();
    assert!(open.year.airing > 0.0);
    assert!(open.year.cooling < closed.year.cooling);
    assert!(open.simulation.zones[0].iter().all(|h| h.airing_w >= -1e-6));
}

#[test]
fn night_cooling_below_the_typical_heating_temperature_still_gets_a_verdict() {
    let mut project = example_house();
    project.zones[0].category = Category::Office;
    project.plant.cooling = Some(CoolingSource::Chiller {
        cop: 3.0,
        rated: None,
    });
    let night = &mut project.operating_cases[2];
    night.heat_to_c = 18.0;
    night.air_out_above_c = Some(20.0);
    let id = night.id;
    project.zones[0].schedule.push(ScheduleRule {
        from_hour: 0,
        to_hour: 6,
        ..daytime(id)
    });
    let climate = climate();
    assert!(calculate(&project, &climate).is_ok());
    let typical = check(&project, &climate, LEVEL).unwrap().typical;
    // The windows must not cool the room below what the radiators then have to restore.
    assert!(
        typical.simulation.zones[0]
            .iter()
            .all(|h| h.airing_w.abs() < 1e-6 || h.indoor_c >= 21.0 - 1e-6)
    );
}

#[test]
fn comfort_cooling_below_the_typical_heating_temperature_still_gets_a_verdict() {
    let mut project = example_house();
    project.plant.cooling = Some(CoolingSource::DistrictCooling);
    project.operating_cases[0].heat_to_c = 19.0;
    project.operating_cases[0].cool_to_c = Some(20.5);
    let typical = check(&project, &climate(), LEVEL).unwrap().typical;
    assert!(typical.year.cooling > 0.0);
    assert!(
        typical.simulation.zones[0]
            .iter()
            .all(|h| h.indoor_c >= 21.0 - 1e-6)
    );
}
