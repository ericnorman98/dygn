//! Projects saved by released versions open and give the figures they gave then.

#![allow(
    clippy::unwrap_used,
    reason = "a failing helper points at the test that called it"
)]

use dygn_core::climate::{Climate, Weather};
use dygn_core::compliance::check;
use dygn_core::file::{from_text, to_text};
use dygn_core::model::EnergyCarrier;
use dygn_core::results::calculate;

/// Written by Dygn 0.2.0, with every kind of installation it had.
const FORMAT_2: &str = include_str!("projects/format-2.dygn");

/// Written by Dygn 0.4.0: measured windows, a horizon, a blind and a drawn thermal bridge in two zones.
const FORMAT_3: &str = include_str!("projects/format-3.dygn");

/// Weather of its own, as the climate library changes when it is improved. A cold winter and a warm
/// summer, where every other day is clear.
fn weather() -> Climate {
    let wave = |part: f64| (std::f64::consts::TAU * part).cos();
    let hour = |index: usize| {
        let (day, time) = ((index / 24) as f64, (index % 24) as f64);
        let winter = wave((day - 20.0) / 365.0);
        let noon = wave((time - 12.0) / 24.0);
        let light = (noon * (0.6 - 0.4 * winter) - 0.1 * winter).max(0.0);
        let is_clear = index / 24 % 2 == 0;
        Weather {
            temperature_c: 8.0 - 11.0 * winter + 3.0 * noon,
            wind_speed_m_s: 4.0 + 2.0 * wave(day / 7.0),
            wind_direction_deg: (day * 37.0) % 360.0,
            global_horizontal_w_m2: if is_clear {
                800.0 * light
            } else {
                250.0 * light
            },
            direct_normal_w_m2: if is_clear && light > 0.0 { 700.0 } else { 0.0 },
            relative_humidity: None,
        }
    };
    Climate {
        name: "Prov".to_owned(),
        source: String::new(),
        latitude_deg: 57.7,
        longitude_deg: 12.0,
        utc_offset_h: 1.0,
        actual_year: None,
        hours: (0..8760).map(hour).collect(),
    }
}

fn close(value: f64, expected: f64) -> bool {
    (value / expected - 1.0).abs() < 1e-6
}

#[test]
fn a_project_from_0_2_0_gives_the_same_figures() {
    let project = from_text(FORMAT_2).unwrap();
    let climate = weather();
    let results = calculate(&project, &climate).unwrap();
    let electricity = results.bought.carrier(EnergyCarrier::Electricity);
    // What version 0.2.0 itself gives with this weather.
    assert!(close(electricity, 1791.2313266017782), "{electricity}");

    let rules = check(&project, &climate, project.level).unwrap();
    let energy = rules.energy_performance.unwrap().value;
    assert!(close(energy, 18.484051569306292), "{energy}");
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

#[test]
fn a_project_from_0_4_0_gives_the_same_figures() {
    let project = from_text(FORMAT_3).unwrap();
    let heating = calculate(&project, &weather()).unwrap().year.space_heating;
    // What version 0.4.0 itself gives with this weather.
    assert!(close(heating, 8622.898548356807), "{heating}");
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
