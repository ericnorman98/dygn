//! Installations that work together: heat pumps, boreholes, free cooling, solar cells, battery.

#![allow(
    clippy::unwrap_used,
    reason = "a failing helper points at the test that called it"
)]

use dygn_core::climate::Climate;
use dygn_core::compliance::{Level, check};
use dygn_core::doubts::{Doubt, doubts};
use dygn_core::library::example_house;
use dygn_core::model::{
    Battery, Boreholes, ChillerRating, CoolingSource, EnergyCarrier, FreeCooling,
    FreeCoolingSource, Project, SolarCells,
};
use dygn_core::results::{Results, calculate};
use dygn_core::solar::Orientation;
use dygn_core::validate::{Place, Problem, validate};

fn run(project: &Project) -> Results {
    let climate = Climate::from_library("goteborg").unwrap();
    let results = calculate(project, &climate).unwrap();
    for balance in results.months.iter().chain([&results.year]) {
        let difference = balance.supplied() - balance.emitted();
        assert!(difference.abs() < 1e-3 * balance.emitted(), "{balance:?}");
    }
    results
}

/// The example house with one borehole of its own.
fn with_borehole(depth_m: f64) -> Project {
    let mut project = example_house();
    project.plant.boreholes = Some(Boreholes {
        rows: 1,
        per_row: 1,
        spacing_m: 20.0,
        depth_m,
        undisturbed_c: 8.0,
        conductivity_w_mk: 3.5,
        resistance_mk_w: 0.1,
        years_in_use: 10,
    });
    project
}

fn cooled(mut project: Project) -> Project {
    project.operating_cases[0].cool_to_c = Some(23.0);
    project.operating_cases[0].air_out_above_c = None;
    project.plant.cooling = Some(CoolingSource::Chiller {
        cop: 3.0,
        rated: None,
    });
    project
}

const FREE: FreeCooling = FreeCooling {
    source: FreeCoolingSource::Boreholes,
    max_power_w: 3000.0,
    warmest_source_c: 14.0,
    cop: 20.0,
};

#[test]
fn the_brine_follows_what_is_taken_from_the_borehole() {
    let results = run(&with_borehole(120.0));
    let brine_c: Vec<f64> = results.plant.iter().filter_map(|h| h.brine_c).collect();
    assert_eq!(brine_c.len(), 8760);
    let mean = |hours: std::ops::Range<usize>| {
        let count = hours.len() as f64;
        brine_c[hours].iter().sum::<f64>() / count
    };
    let (winter, summer) = (mean(24..60 * 24), mean(200 * 24..230 * 24));
    assert!(winter + 1.0 < summer && summer < 8.0, "{winter} {summer}");
    // What came out of the ground and the electricity became heat.
    for hour in &results.plant {
        let given_w = hour.from_ground_w + hour.heat_pump_electricity_w;
        assert!((given_w - hour.heat_pump_heat_w).abs() < 1e-6);
    }
    // The end of the year goes on into its beginning.
    assert!((brine_c[8759] - brine_c[0]).abs() < 2.0);
}

#[test]
fn a_short_borehole_costs_electricity_and_is_pointed_out() {
    let electricity = |project: &Project| run(project).year.heat_pump_electricity;
    let (short, long) = (with_borehole(35.0), with_borehole(150.0));
    assert!(electricity(&short) > 1.05 * electricity(&long));

    let is_cold = |project: &Project| {
        let found = doubts(project, &run(project));
        found
            .iter()
            .any(|d| matches!(d, Doubt::ColdBoreholes { .. }))
    };
    assert!(is_cold(&short) && !is_cold(&long));

    let climate = Climate::from_library("goteborg").unwrap();
    let power = |project: &Project| {
        let rules = check(project, &climate, Level::NewNearlyZeroEnergy).unwrap();
        rules.electric_power.value
    };
    assert!(power(&short) > power(&long));
}

#[test]
fn cooling_from_the_borehole_replaces_the_chiller_and_warms_the_winter() {
    let without = run(&cooled(with_borehole(120.0)));
    let mut project = cooled(with_borehole(120.0));
    project.plant.free_cooling = Some(FREE);
    let with = run(&project);
    assert_eq!(with.year.cooling, without.year.cooling);
    assert!(with.year.chiller_electricity < 0.1 * without.year.chiller_electricity);
    assert!(with.year.free_cooling_electricity > 0.0);
    assert!(with.bought.total() < without.bought.total());
    for (hour, before) in with.plant.iter().zip(&without.plant) {
        assert!(hour.free_cooling_w <= hour.cooling_w + 1e-9);
        assert_eq!(hour.cooling_w, before.cooling_w);
    }
    assert!(with.coldest_brine_c() > without.coldest_brine_c());
}

#[test]
fn outdoor_air_only_cools_when_it_is_cold_enough() {
    let mut project = cooled(example_house());
    // Enough people to need cooling in the winter too.
    project.operating_cases[0].people_w_m2 = 40.0;
    project.plant.free_cooling = Some(FreeCooling {
        source: FreeCoolingSource::OutdoorAir,
        warmest_source_c: 8.0,
        ..FREE
    });
    let climate = Climate::from_library("goteborg").unwrap();
    let results = run(&project);
    let mut both = [0, 0];
    for (hour, weather) in results.plant.iter().zip(&climate.hours) {
        if weather.temperature_c < 8.0 {
            assert!((hour.free_cooling_w - hour.cooling_w.min(3000.0)).abs() < 1e-9);
            both[0] += usize::from(hour.free_cooling_w > 0.0);
        } else {
            assert_eq!(hour.free_cooling_w, 0.0);
            both[1] += usize::from(hour.cooling_w > 0.0);
        }
        let left_w = hour.cooling_w - hour.free_cooling_w;
        assert!((hour.cooling_energy_w - left_w / 3.0).abs() < 1e-9);
    }
    assert!(both.iter().all(|hours| *hours > 500), "{both:?}");
}

#[test]
fn a_chiller_rated_in_the_heat_does_better_over_a_swedish_summer() {
    let mean = run(&cooled(example_house())).year;
    let mut project = cooled(example_house());
    project.plant.cooling = Some(CoolingSource::Chiller {
        cop: 3.0,
        rated: Some(ChillerRating {
            outdoor_c: 35.0,
            water_c: 7.0,
        }),
    });
    let rated = run(&project).year;
    assert_eq!(rated.cooling, mean.cooling);
    let saved = rated.chiller_electricity / mean.chiller_electricity;
    assert!((0.5..0.85).contains(&saved), "{saved}");
}

#[test]
fn a_second_heat_pump_takes_over_from_the_boiler() {
    let mut project = example_house();
    project.plant.heat_pumps[0].rated_heat_w = 1500.0;
    let one = run(&project);
    let second = project.plant.heat_pumps[0].clone();
    project.plant.heat_pumps.push(second);
    let two = run(&project);
    assert!(one.year.boiler_heat > 100.0);
    assert!(two.year.boiler_heat < 0.2 * one.year.boiler_heat);
    assert!(two.bought.total() < one.bought.total());
    let as_one = |project: &mut Project| {
        project.plant.heat_pumps.pop();
        project.plant.heat_pumps[0].rated_heat_w = 3000.0;
    };
    as_one(&mut project);
    let whole = run(&project);
    assert!((two.year.heat_pump_heat / whole.year.heat_pump_heat - 1.0).abs() < 1e-9);
}

fn array(azimuth_deg: f64, peak_power_w: f64) -> SolarCells {
    SolarCells {
        peak_power_w,
        orientation: Orientation {
            azimuth_deg,
            tilt_deg: 30.0,
        },
        performance_ratio: 0.85,
    }
}

#[test]
fn solar_arrays_add_up_and_a_battery_keeps_more_in_the_house() {
    let mut project = example_house();
    project.plant.solar_cells = vec![array(180.0, 3000.0)];
    let south = run(&project).year.solar_cells;
    project.plant.solar_cells = vec![array(270.0, 2000.0)];
    let west = run(&project).year.solar_cells;
    project.plant.solar_cells = vec![array(180.0, 3000.0), array(270.0, 2000.0)];
    let both = run(&project);
    assert!((both.year.solar_cells - south - west).abs() < 1e-6);
    let shared = |r: &Results| {
        r.year.solar_cells_used + r.year.solar_cells_activity + r.year.solar_cells_sold
    };
    assert!((shared(&both) - both.year.solar_cells).abs() < 1e-6);
    // The house buys what the cells don't give, for the building and for what people do in it.
    let bought = both.bought.activity_electricity + both.year.solar_cells_activity;
    assert!((bought - both.year.activity_electricity).abs() < 1e-6);

    project.plant.battery = Some(Battery {
        capacity_wh: 8000.0,
        max_power_w: 4000.0,
        efficiency: 0.9,
    });
    let with = run(&project);
    assert_eq!(with.year.solar_cells, both.year.solar_cells);
    assert!(with.year.solar_cells_used > 1.2 * both.year.solar_cells_used);
    assert!(with.year.solar_cells_sold < both.year.solar_cells_sold);
    // A tenth of what went through the battery is lost, and what is left at New Year.
    let through =
        shared(&with) - with.year.solar_cells_sold - (shared(&both) - both.year.solar_cells_sold);
    let lost = with.year.solar_cells - shared(&with);
    assert!((lost - through / 9.0).abs() < 8.0, "{lost} {through}");
    let electricity = |r: &Results| r.bought.carrier(EnergyCarrier::Electricity);
    let saved = electricity(&both) - electricity(&with);
    let used = with.year.solar_cells_used - both.year.solar_cells_used;
    assert!((saved - used).abs() < 1e-6);
}

#[test]
fn mistakes_in_the_plant_are_found() {
    let problems = |change: fn(&mut Project)| {
        let mut project = with_borehole(120.0);
        change(&mut project);
        validate(&project)
    };
    assert!(problems(|_| {}).is_empty());
    let found = problems(|p| {
        p.plant.boreholes = None;
        p.plant.free_cooling = Some(FREE);
    });
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].problem, Problem::Missing("boreholes"));

    let found = problems(|p| {
        let mut second = p.plant.heat_pumps[0].clone();
        second.rated_cop = 0.5;
        p.plant.heat_pumps.push(second);
    });
    assert_eq!((found.len(), found[0].place), (1, Place::Plant));
    assert_eq!(found[0].row.as_ref().map(|row| row.index), Some(1));

    let found = problems(|p| {
        p.plant.cooling = Some(CoolingSource::Chiller {
            cop: 3.0,
            rated: Some(ChillerRating {
                outdoor_c: 10.0,
                water_c: 10.0,
            }),
        });
    });
    assert_eq!(found[0].problem, Problem::InvalidRating);
    let found = problems(|p| p.plant.boreholes.as_mut().unwrap().years_in_use = 1);
    assert!(matches!(
        found[0].problem,
        Problem::OutOfRange {
            field: "years_in_use",
            ..
        }
    ));
}
