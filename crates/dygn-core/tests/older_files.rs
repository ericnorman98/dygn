//! Projects saved by released versions open and give the figures they gave then.

#![allow(
    clippy::unwrap_used,
    reason = "a failing helper points at the test that called it"
)]

use dygn_core::climate::Climate;
use dygn_core::compliance::check;
use dygn_core::file::{from_text, to_text};
use dygn_core::model::EnergyCarrier;
use dygn_core::results::calculate;

/// Written by Dygn 0.2.0, with every kind of installation it had.
const FORMAT_2: &str = include_str!("projects/format-2.dygn");

fn close(value: f64, expected: f64) -> bool {
    (value / expected - 1.0).abs() < 1e-6
}

#[test]
fn a_project_from_0_2_0_gives_the_same_figures() {
    let project = from_text(FORMAT_2).unwrap();
    let climate = Climate::from_library("goteborg").unwrap();
    let results = calculate(&project, &climate).unwrap();
    let electricity = results.bought.carrier(EnergyCarrier::Electricity);
    assert!(close(electricity, 1590.4819938497362), "{electricity}");

    let rules = check(&project, &climate, project.level).unwrap();
    let energy = rules.energy_performance.unwrap().value;
    assert!(close(energy, 16.38080381032778), "{energy}");
    let mean_u = rules.mean_u.value;
    assert!(close(mean_u, 0.22239977025637137), "{mean_u}");
    let power = rules.electric_power.value;
    assert!(close(power, 4.105681723349241), "{power}");
}

#[test]
fn a_project_from_0_2_0_survives_being_saved_again() {
    let project = from_text(FORMAT_2).unwrap();
    assert_eq!(from_text(&to_text(&project).unwrap()).unwrap(), project);
}

/// Version 0.2.0 wrote what a building lacks as `null`, and also read a file that left it out.
#[test]
fn a_project_from_0_2_0_can_lack_installations() {
    let project = from_text(FORMAT_2).unwrap();
    assert!(!project.plant.heat_pumps.is_empty() && !project.plant.solar_cells.is_empty());
    let mut file: serde_json::Value = serde_json::from_str(FORMAT_2).unwrap();
    let mut without = file.clone();
    for key in ["heat_pump", "solar_cells"] {
        assert!(file["project"]["plant"][key].is_object());
        file["project"]["plant"][key] = serde_json::Value::Null;
        let plant = without["project"]["plant"].as_object_mut().unwrap();
        plant.remove(key).unwrap();
    }
    for file in [file, without] {
        let empty = from_text(&file.to_string()).unwrap();
        assert!(empty.plant.heat_pumps.is_empty() && empty.plant.solar_cells.is_empty());
    }
}
