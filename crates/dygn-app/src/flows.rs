//! The energy flows in and out of the building, with their names and colours.

use dygn_core::results::Balance;
use gpui_kit::{Hsla, SharedString, rgb};

use crate::text::tr;

pub struct Flow {
    pub key: &'static str,
    pub color: u32,
    pub value: fn(&Balance) -> f64,
}

impl Flow {
    pub fn name(&self) -> SharedString {
        tr(&format!("flow.{}", self.key))
    }

    /// The colour on screen. On a dark page the darkest ones would vanish.
    pub fn hsla(&self, is_dark: bool) -> Hsla {
        let color: Hsla = rgb(self.color).into();
        if is_dark {
            Hsla {
                l: 0.45 + color.l * 0.5,
                ..color
            }
        } else {
            color
        }
    }
}

/// Heat in. Split signed net flows by direction for each period, including warm
/// outside air, the ground and the building's mass giving heat back to the room.
pub const SUPPLIED: &[Flow] = &[
    Flow {
        key: "solar",
        color: 0x00F0_B43C,
        value: |b| b.solar,
    },
    Flow {
        key: "people",
        color: 0x00E0_8F6B,
        value: |b| b.people,
    },
    Flow {
        key: "electricity_heat",
        color: 0x0093_6BB0,
        value: |b| b.activity_electricity + b.building_electricity + b.fan_heat,
    },
    Flow {
        key: "recovered",
        color: 0x0086_B89B,
        value: |b| b.recovered.max(0.0),
    },
    Flow {
        key: "solar_heat",
        color: 0x00D9_C36A,
        value: |b| b.solar_heat,
    },
    Flow {
        key: "heat_pump_heat",
        color: 0x00D9_7F2E,
        value: |b| b.heat_pump_heat,
    },
    Flow {
        key: "boiler_heat",
        color: 0x00A8_4316,
        value: |b| b.boiler_heat,
    },
    Flow {
        key: "condensation",
        color: 0x0058_A6A6,
        value: |b| b.condensation,
    },
    Flow {
        key: "steam",
        color: 0x00C7_6F9C,
        value: |b| b.humidifier_electricity,
    },
    Flow {
        key: "from_storage",
        color: 0x00B8_B0A0,
        value: |b| b.from_storage.max(0.0),
    },
    Flow {
        key: "transmission",
        color: 0x0027_4C77,
        value: |b| (-b.transmission).max(0.0),
    },
    Flow {
        key: "window_transmission",
        color: 0x0045_83B5,
        value: |b| (-b.window_transmission).max(0.0),
    },
    Flow {
        key: "ground",
        color: 0x007A_6A55,
        value: |b| (-b.ground).max(0.0),
    },
    Flow {
        key: "infiltration",
        color: 0x0093_BFD9,
        value: |b| (-b.infiltration).max(0.0),
    },
    Flow {
        key: "airing",
        color: 0x00B3_5C8A,
        value: |b| (-b.airing).max(0.0),
    },
    Flow {
        key: "ventilation",
        color: 0x002F_8F8B,
        value: |b| (-b.ventilation).max(0.0),
    },
];

/// Heat out.
pub const EMITTED: &[Flow] = &[
    Flow {
        key: "transmission",
        color: 0x0027_4C77,
        value: |b| b.transmission.max(0.0),
    },
    Flow {
        key: "window_transmission",
        color: 0x0045_83B5,
        value: |b| b.window_transmission.max(0.0),
    },
    Flow {
        key: "ground",
        color: 0x007A_6A55,
        value: |b| b.ground.max(0.0),
    },
    Flow {
        key: "infiltration",
        color: 0x0093_BFD9,
        value: |b| b.infiltration.max(0.0),
    },
    Flow {
        key: "airing",
        color: 0x00B3_5C8A,
        value: |b| b.airing.max(0.0),
    },
    Flow {
        key: "ventilation",
        color: 0x002F_8F8B,
        value: |b| b.ventilation.max(0.0),
    },
    Flow {
        key: "cold_recovery",
        color: 0x0086_B89B,
        value: |b| (-b.recovered).max(0.0),
    },
    Flow {
        key: "hot_water",
        color: 0x005E_6FC2,
        value: |b| b.hot_water,
    },
    Flow {
        key: "circulation_loss",
        color: 0x00A5_A0D6,
        value: |b| b.circulation_loss,
    },
    Flow {
        key: "cooling",
        color: 0x007F_D1CF,
        value: |b| b.cooling,
    },
    Flow {
        key: "humidification",
        color: 0x00C7_6F9C,
        value: |b| b.humidification,
    },
    Flow {
        key: "to_storage",
        color: 0x00B8_B0A0,
        value: |b| (-b.from_storage).max(0.0),
    },
];

/// Electricity to and from the installations, for the specification.
pub const ELECTRICITY: &[Flow] = &[
    Flow {
        key: "heat_pump_electricity",
        color: 0,
        value: |b| b.heat_pump_electricity,
    },
    Flow {
        key: "boiler_electricity",
        color: 0,
        value: |b| b.boiler_electricity,
    },
    Flow {
        key: "chiller_electricity",
        color: 0,
        value: |b| b.chiller_electricity,
    },
    Flow {
        key: "free_cooling_electricity",
        color: 0,
        value: |b| b.free_cooling_electricity,
    },
    Flow {
        key: "fan_electricity",
        color: 0,
        value: |b| b.fan_electricity,
    },
    Flow {
        key: "auxiliary_electricity",
        color: 0,
        value: |b| b.auxiliary_electricity,
    },
    Flow {
        key: "humidifier_electricity",
        color: 0,
        value: |b| b.humidifier_electricity,
    },
    Flow {
        key: "building_electricity",
        color: 0,
        value: |b| b.building_electricity,
    },
    Flow {
        key: "activity_electricity",
        color: 0,
        value: |b| b.activity_electricity,
    },
    Flow {
        key: "solar_cells",
        color: 0,
        value: |b| b.solar_cells,
    },
    Flow {
        key: "solar_cells_used",
        color: 0,
        value: |b| b.solar_cells_used,
    },
    Flow {
        key: "solar_cells_activity",
        color: 0,
        value: |b| b.solar_cells_activity,
    },
    Flow {
        key: "solar_cells_sold",
        color: 0,
        value: |b| b.solar_cells_sold,
    },
];

/// The electricity that is bought, also for the people in the building.
pub fn bought_electricity(balance: &Balance) -> f64 {
    let uses = ELECTRICITY.iter();
    let uses = uses.filter(|flow| !flow.key.starts_with("solar_cells"));
    let used: f64 = uses.map(|flow| (flow.value)(balance)).sum();
    used - balance.solar_cells_used - balance.solar_cells_activity
}

pub fn total(flows: &[Flow], balance: &Balance) -> f64 {
    flows.iter().map(|flow| (flow.value)(balance)).sum()
}

#[cfg(test)]
mod tests {
    use dygn_core::climate::Climate;
    use dygn_core::library::example_house;
    use dygn_core::results::calculate;

    use super::*;

    #[test]
    fn every_flow_can_be_seen_on_a_dark_page() {
        use crate::theme::tests::{contrast, dark};

        for flow in SUPPLIED.iter().chain(EMITTED) {
            let contrast = contrast(flow.hsla(true), dark().surface);
            assert!(contrast >= 3.0, "{}: {contrast}", flow.key);
        }
    }

    /// A flow that is added to the engine but forgotten here would show as a difference.
    #[test]
    fn the_lists_hold_every_flow_in_the_balance() {
        let climate = Climate::from_library("umea").unwrap();
        let results = calculate(&example_house(), &climate).unwrap();
        for balance in results.months.iter().chain([&results.year]) {
            let (supplied, emitted) = (total(SUPPLIED, balance), total(EMITTED, balance));
            let reversed: f64 = [
                balance.from_storage,
                balance.recovered,
                balance.transmission,
                balance.window_transmission,
                balance.ground,
                balance.infiltration,
                balance.ventilation,
                balance.airing,
            ]
            .into_iter()
            .map(|value| (-value).max(0.0))
            .sum();
            assert!((supplied - balance.supplied() - reversed).abs() < 1e-6);
            assert!((emitted - balance.emitted() - reversed).abs() < 1e-6);
            assert!(
                (supplied - emitted).abs() < 1e-3 * emitted,
                "{supplied} {emitted}"
            );
        }
    }

    #[test]
    fn a_hot_month_shows_net_heat_gains_and_cold_recovery_on_the_correct_sides() {
        let month = Balance {
            transmission: -3.0,
            ventilation: -9.0,
            recovered: -7.0,
            cooling: 5.0,
            ..Balance::default()
        };
        assert_eq!(month.supplied(), month.emitted());
        assert_eq!(total(SUPPLIED, &month), 12.0);
        assert_eq!(total(EMITTED, &month), 12.0);
        assert!(
            SUPPLIED
                .iter()
                .chain(EMITTED)
                .all(|f| (f.value)(&month) >= 0.0)
        );
    }

    #[test]
    fn the_electricity_rows_reconcile_to_purchases_with_electric_heat_and_cooling() {
        use dygn_core::model::{
            CoolingSource, EnergyCarrier, FreeCooling, FreeCoolingSource, SolarCells,
        };

        let mut project = example_house();
        project.plant.heat_pumps.clear();
        project.plant.cooling = Some(CoolingSource::Chiller {
            cop: 3.0,
            rated: None,
        });
        project.operating_cases[0].cool_to_c = Some(23.0);
        project.plant.solar_cells.push(SolarCells {
            orientation: project.zones[0].windows[0].orientation,
            peak_power_w: 2000.0,
            performance_ratio: 0.8,
        });
        project.plant.free_cooling = Some(FreeCooling {
            source: FreeCoolingSource::OutdoorAir,
            max_power_w: 2000.0,
            warmest_source_c: 18.0,
            cop: 10.0,
        });
        project.plant.battery = Some(dygn_core::model::Battery {
            capacity_wh: 5000.0,
            max_power_w: 2500.0,
            efficiency: 0.9,
        });
        let climate = Climate::from_library("goteborg").unwrap();
        for district in [false, true] {
            if district {
                project.plant.cooling = Some(CoolingSource::DistrictCooling);
                project.plant.boiler.carrier = EnergyCarrier::DistrictHeating;
            }
            let results = calculate(&project, &climate).unwrap();
            let b = &results.year;
            assert!(b.boiler_heat > 0.0 && b.cooling > 0.0 && b.solar_cells_used > 0.0);
            assert!(b.free_cooling_electricity > 0.0);
            let gross: f64 = ELECTRICITY
                .iter()
                .filter(|f| !f.key.starts_with("solar_cells") && f.key != "activity_electricity")
                .map(|f| (f.value)(b))
                .sum();
            let purchased = results.bought.carrier(EnergyCarrier::Electricity);
            assert!((gross - b.solar_cells_used - purchased).abs() < 1e-6);
            let bought = purchased + results.bought.activity_electricity;
            assert!((bought_electricity(b) - bought).abs() < 1e-6);
        }
    }
}
