//! The whole calculation on the example house: what must hold for any building.

#![allow(
    clippy::unwrap_used,
    reason = "a failing helper points at the test that called it"
)]

use dygn_core::climate::{Climate, Weather};
use dygn_core::library::example_house;
use dygn_core::model::{
    CoolingSource, Exposure, Obstacle, Overhang, Project, Shade, SolarCells, SolarCollector,
};
use dygn_core::results::{Results, calculate};
use dygn_core::simulate::SimulationError;
use dygn_core::solar::Orientation;

const SOUTH_45: Orientation = Orientation {
    azimuth_deg: 180.0,
    tilt_deg: 45.0,
};

fn goteborg() -> Climate {
    Climate::from_library("goteborg").unwrap()
}

fn run(project: &Project) -> Results {
    calculate(project, &goteborg()).unwrap()
}

/// No sun, no wind and the same temperature all year.
fn steady(temperature_c: f64) -> Climate {
    let hour = Weather {
        temperature_c,
        wind_speed_m_s: 0.0,
        wind_direction_deg: 0.0,
        global_horizontal_w_m2: 0.0,
        direct_normal_w_m2: 0.0,
        relative_humidity: None,
    };
    Climate {
        hours: vec![hour; 8760],
        ..goteborg()
    }
}

#[test]
fn heat_in_equals_heat_out_every_month_and_over_the_year() {
    let mut project = example_house();
    project.plant.solar_collector = Some(SolarCollector {
        area_m2: 6.0,
        orientation: SOUTH_45,
        zero_loss_efficiency: 0.75,
        loss_w_m2k: 4.0,
        tank_l: 300.0,
    });
    project.plant.cooling = Some(CoolingSource::Chiller {
        cop: 3.0,
        rated: None,
    });
    project.operating_cases[0].cool_to_c = Some(24.0);
    let results = run(&project);
    for balance in results.months.iter().chain([&results.year]) {
        let difference = balance.supplied() - balance.emitted();
        assert!(
            difference.abs() < 1e-3 * balance.emitted(),
            "{difference} {balance:?}"
        );
    }
    assert!(results.year.cooling > 0.0);
    assert!(results.year.solar_heat > 0.0);
}

#[test]
fn a_new_well_insulated_house_needs_a_plausible_amount_of_heat() {
    let results = run(&example_house());
    let heating = results.year.space_heating / results.floor_area_m2;
    assert!((15.0..50.0).contains(&heating), "{heating} kWh/m2");
    let bought = results.bought.total() / results.floor_area_m2;
    assert!((12.0..40.0).contains(&bought), "{bought} kWh/m2");
}

#[test]
fn a_steady_climate_gives_the_heat_loss_worked_out_by_hand() {
    let mut project = example_house();
    let zone = &mut project.zones[0];
    zone.parts
        .retain(|p| matches!(p.exposure, Exposure::Outdoor(o) if o.tilt_deg == 90.0));
    zone.windows.clear();
    zone.thermal_bridges.truncate(1);
    zone.air_handling_unit = None;
    zone.supply_air_l_s = 0.0;
    zone.exhaust_air_l_s = 0.0;
    let case = &mut project.operating_cases[0];
    case.activity_electricity_w_m2 = 0.0;
    case.people_w_m2 = 0.0;
    project.plant.circulation_loss_w = 0.0;
    project.constructions[0].leakage_50pa_l_sm2 = 0.0;

    let area: f64 = 38.0 + 46.0 + 36.6 + 34.6;
    let resistance = 0.04 + 0.05 / 0.033 + 0.24 / 0.044 + 0.013 / 0.25 + 0.13;
    let conductance = area * (1.0 / resistance + 0.005) + 0.12 * 36.0;
    // A wall sees half the cold sky, which lowers its outer temperature a little.
    let sky_k = 0.04 * 4.14 * 11.0 * 0.5;

    let results = calculate(&project, &steady(-10.0)).unwrap();
    let hour = results.simulation.zones[0][8000];
    // The walls are colder than the air, and answer to a mix of the air and each other.
    let radiant_c = 2.0 * hour.operative_c - hour.indoor_c;
    assert!((18.0..21.0).contains(&radiant_c), "{radiant_c}");
    let radiant_share = 5.13 * 0.13;
    let felt_c = radiant_share * radiant_c + (1.0 - radiant_share) * 21.0;
    let expected_w = conductance * (felt_c + 10.0) + area * (1.0 / resistance + 0.005) * sky_k;
    let heating_w = hour.heating_w;
    assert!(
        (heating_w - expected_w).abs() < 0.5,
        "{heating_w} {expected_w}"
    );
}

#[test]
fn the_zone_stays_between_its_limits_when_the_systems_are_strong_enough() {
    let mut project = example_house();
    project.operating_cases[0].cool_to_c = Some(25.0);
    project.plant.cooling = Some(CoolingSource::DistrictCooling);
    let results = run(&project);
    assert!(
        results.simulation.zones[0]
            .iter()
            .all(|h| (20.999..25.001).contains(&h.indoor_c)),
        "outside 21-25 C"
    );
}

#[test]
fn a_weak_heating_system_lets_the_temperature_fall() {
    let mut project = example_house();
    project.zones[0].max_heating_w = Some(500.0);
    let hours = &run(&project).simulation.zones[0];
    assert!(hours.iter().all(|h| h.heating_w <= 500.0));
    assert!(hours.iter().any(|h| h.indoor_c < 19.0));
}

#[test]
fn each_improvement_lowers_the_heating() {
    let base = run(&example_house()).year.space_heating;
    let changed = |change: fn(&mut Project)| {
        let mut project = example_house();
        change(&mut project);
        run(&project).year.space_heating
    };
    assert!(changed(|p| p.air_handling_units[0].heat_recovery = Some(0.5)) > base);
    assert!(changed(|p| p.window_types[0].u_w_m2k = 1.5) > base);
    assert!(changed(|p| p.constructions[0].leakage_50pa_l_sm2 = 1.5) > base);
    assert!(changed(|p| p.zones[0].thermal_bridges.clear()) < base);
    assert!(changed(|p| p.operating_cases[0].heat_to_c = 22.0) > base);
}

#[test]
fn solar_cells_only_replace_electricity_used_in_the_same_hour() {
    let without = run(&example_house());
    let mut project = example_house();
    project.plant.solar_cells.push(SolarCells {
        peak_power_w: 8000.0,
        orientation: SOUTH_45,
        performance_ratio: 0.85,
    });
    let with = run(&project);
    assert!(with.year.solar_cells_used < 0.6 * with.year.solar_cells);
    let saved = without.bought.total() - with.bought.total();
    assert!((saved - with.year.solar_cells_used).abs() < 1e-6);
    let per_kw = with.year.solar_cells / 8.0;
    assert!((800.0..1150.0).contains(&per_kw), "{per_kw} kWh per kW");
}

#[test]
fn an_invalid_project_is_refused_with_its_problems() {
    let mut project = example_house();
    project.zones[0].operating_case = 99;
    project.zones[0].floor_area_m2 = f64::NAN;
    match calculate(&project, &goteborg()) {
        Err(SimulationError::InvalidProject(findings)) => assert_eq!(findings.len(), 2),
        other => panic!("expected problems, got {:?}", other.map(|r| r.year)),
    }
}

#[test]
fn open_windows_keep_the_house_cool_without_costing_more_heat() {
    let mut project = example_house();
    let limit_c = project.operating_cases[0].air_out_above_c.unwrap();
    let aired = run(&project);
    project.operating_cases[0].air_out_above_c = None;
    let closed = run(&project);

    let too_warm = |results: &Results| {
        results.simulation.zones[0]
            .iter()
            .filter(|h| h.operative_c > 26.0)
            .count()
    };
    assert!(too_warm(&aired) * 5 < too_warm(&closed));
    assert_eq!(closed.year.airing, 0.0);
    assert!(aired.year.space_heating < closed.year.space_heating * 1.15);

    let climate = goteborg();
    for (hour, weather) in aired.simulation.zones[0].iter().zip(&climate.hours) {
        assert!(hour.airing_w >= 0.0, "windows never let heat in");
        if hour.airing_w > 0.0 {
            assert!(hour.indoor_c > weather.temperature_c.max(limit_c) - 1e-6);
        }
    }
}

#[test]
fn airing_and_heating_never_work_against_each_other() {
    let results = run(&example_house());
    let zone = &results.simulation.zones[0];
    assert!(zone.iter().all(|h| h.airing_w == 0.0 || h.heating_w == 0.0));
}

#[test]
fn a_shade_lets_in_less_sun_than_nothing_and_more_than_a_high_horizon() {
    let sun = |change: &dyn Fn(&mut Project)| {
        let mut project = example_house();
        for window in &mut project.zones[0].windows {
            window.horizon_deg = 0.0;
        }
        change(&mut project);
        let hours = &run(&project).simulation.zones[0];
        hours.iter().map(|hour| hour.solar_w).sum::<f64>()
    };
    let shaded = |change: &dyn Fn(&mut Shade)| {
        sun(&|project| {
            let mut shade = Shade {
                id: 1,
                name: String::new(),
                opening_width_m: 1.2,
                opening_height_m: 1.4,
                overhang: None,
                left: None,
                right: None,
                obstacles: Vec::new(),
            };
            change(&mut shade);
            project.shades.push(shade);
            for window in &mut project.zones[0].windows {
                window.shade = Some(1);
            }
        })
    };
    let obstacle = |from_deg, to_deg| Obstacle {
        name: String::new(),
        from_deg,
        to_deg,
        height_deg: 30.0,
    };
    let open = sun(&|_| {});
    let closed_in = sun(&|project| {
        for window in &mut project.zones[0].windows {
            window.horizon_deg = 30.0;
        }
    });
    assert_eq!(shaded(&|_| {}), open);
    let south = shaded(&|shade| shade.obstacles.push(obstacle(135.0, 225.0)));
    let north = shaded(&|shade| shade.obstacles.push(obstacle(315.0, 45.0)));
    assert!(closed_in < south && south < north && north < open);

    let eaves = |depth_m| {
        shaded(&move |shade| {
            shade.overhang = Some(Overhang {
                depth_m,
                distance_m: 0.3,
                past_sides_m: 2.0,
            });
        })
    };
    assert!(eaves(1.5) < eaves(0.5) && eaves(0.5) < open);
}
