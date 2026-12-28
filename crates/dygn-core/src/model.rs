//! What a project contains: the building, how it is used and its installations.

use serde::{Deserialize, Serialize};

use crate::conduction::Slab;
use crate::solar::Orientation;

/// Refers to something else in the same project.
pub type Id = u32;

/// Which limit for the energy performance figure applies (annex 2, tables 1-3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Level {
    NewNearlyZeroEnergy,
    NewZeroEmission,
    Existing,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    /// Older projects did not record the level. Never inherit it from another building.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<Level>,
    pub info: Info,
    pub site: Site,
    pub constructions: Vec<Construction>,
    pub window_types: Vec<WindowType>,
    pub operating_cases: Vec<OperatingCase>,
    pub air_handling_units: Vec<AirHandlingUnit>,
    pub zones: Vec<Zone>,
    pub plant: Plant,
    #[serde(default)]
    pub deductions: Deductions,
}

/// What efficient installations save of the air and hot water in typical use. The rules allow it,
/// but give no figures (BFS 2026:9, chapter 1, sections 10 and 17).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Deductions {
    pub outdoor_air_share: f64,
    pub hot_water_share: f64,
    pub reason: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Info {
    pub name: String,
    pub property: String,
    pub number: String,
    pub engineer: String,
    pub company: String,
    pub notes: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ClimateChoice {
    /// A place in the built-in library.
    Library(String),
    /// The path of an EPW file.
    File(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Site {
    pub climate: ClimateChoice,
    pub municipality: String,
    /// Wind at the building as a share of the wind at the weather station.
    pub wind_share: f64,
    pub ground_reflectance: f64,
    pub ground_conductivity_w_mk: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Material {
    pub name: String,
    pub conductivity_w_mk: f64,
    pub density_kg_m3: f64,
    pub specific_heat_j_kgk: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layer {
    pub material: Material,
    pub thickness_m: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Construction {
    pub id: Id,
    pub name: String,
    /// From the outside in.
    pub layers: Vec<Layer>,
    /// Added to the U-value for fasteners and gaps in the insulation.
    pub extra_u_w_m2k: f64,
    pub solar_absorptance: f64,
    /// Air leakage at a pressure difference of 50 Pa.
    pub leakage_50pa_l_sm2: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WindowType {
    pub id: Id,
    pub name: String,
    /// The whole window, frame included.
    pub u_w_m2k: f64,
    /// Share of the sun on the glass that ends up as heat indoors, straight on.
    pub solar_factor: f64,
    pub glazed_share: f64,
    pub shading: Option<Shading>,
    pub leakage_50pa_l_sm2: f64,
}

/// A blind or awning that is lowered when both limits are passed.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shading {
    /// Share of the solar heat that still gets in.
    pub transmitted_share: f64,
    pub above_irradiance_w_m2: f64,
    pub above_indoor_c: f64,
}

/// What is on the other side of a building part.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Exposure {
    Outdoor(Orientation),
    /// Slab on ground: the outer edge of the floor sets how much heat it loses.
    Ground {
        perimeter_m: f64,
    },
    /// Unheated space. 0 is as warm as indoors, 1 as cold as outdoors.
    Unheated {
        reduction: f64,
    },
    /// Inside the zone: stores heat but loses none.
    Internal,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    pub name: String,
    pub construction: Id,
    pub area_m2: f64,
    pub exposure: Exposure,
    /// Height of the middle of the part above the ground.
    pub height_m: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Window {
    pub name: String,
    pub window_type: Id,
    pub area_m2: f64,
    pub orientation: Orientation,
    pub height_m: f64,
    /// Height of what stands in front of the window, as an angle.
    pub horizon_deg: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThermalBridge {
    pub name: String,
    pub psi_w_mk: f64,
    pub length_m: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Category {
    SmallHouse,
    Apartments,
    Office,
    Education,
    Hospital,
    LodgingRestaurant,
    Sports,
    RetailCulture,
    Other,
    /// Worship, industry, workshops and farming. The rules leave them out of the energy and
    /// power figures, but not out of the envelope's (chapter 1, sections 7, 14 and 15).
    NotCounted,
}

/// How a zone is used during some of its hours.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OperatingCase {
    pub id: Id,
    pub name: String,
    pub heat_to_c: f64,
    /// `None` when the zone isn't cooled.
    pub cool_to_c: Option<f64>,
    /// Windows are opened above this. `None` when nobody opens them.
    pub air_out_above_c: Option<f64>,
    /// Electricity for the activity in the building. Becomes heat, but isn't building energy.
    pub activity_electricity_w_m2: f64,
    /// Electricity for the building itself, such as common lighting, that heats the zone.
    pub building_electricity_w_m2: f64,
    pub people_w_m2: f64,
    pub hot_water_w_m2: f64,
    /// Share of the full air flow.
    pub ventilation_share: f64,
}

/// Uses another operating case at certain times. Later rules win over earlier ones.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScheduleRule {
    pub operating_case: Id,
    /// Days of the year from 1 to 365, both included. A first day after the last spans New Year.
    pub first_day: u16,
    pub last_day: u16,
    /// From Monday to Sunday.
    pub weekdays: [bool; 7],
    /// Hours of the day from 0 to 24, the last not included.
    pub from_hour: u8,
    pub to_hour: u8,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Zone {
    pub id: Id,
    pub name: String,
    pub category: Category,
    /// Area heated to more than 10 °C, measured to the inside of the envelope.
    pub floor_area_m2: f64,
    pub air_volume_m3: f64,
    /// Of the whole building, which sets the limit for a small house.
    pub storeys: u16,
    pub parts: Vec<Part>,
    pub windows: Vec<Window>,
    pub thermal_bridges: Vec<ThermalBridge>,
    pub operating_case: Id,
    pub schedule: Vec<ScheduleRule>,
    pub air_handling_unit: Option<Id>,
    pub supply_air_l_s: f64,
    pub exhaust_air_l_s: f64,
    /// `None` when the heating always keeps up.
    pub max_heating_w: Option<f64>,
    pub max_cooling_w: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AirHandlingUnit {
    pub id: Id,
    pub name: String,
    /// Temperature efficiency of the heat recovery, `None` without one.
    pub heat_recovery: Option<f64>,
    /// The recovery is held back so that exhaust air never leaves colder than this.
    pub coldest_exhaust_c: f64,
    /// The heating coil warms the supply air to this. `None` without a coil.
    pub heat_supply_to_c: Option<f64>,
    pub cool_supply_to_c: Option<f64>,
    /// Specific fan power for each air stream.
    pub supply_fan_kw_per_m3_s: f64,
    pub exhaust_fan_kw_per_m3_s: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum EnergyCarrier {
    Electricity,
    DistrictHeating,
    DistrictCooling,
    RenewableFuel,
    FossilFuel,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum HeatSource {
    /// From outdoor air, whose temperature follows the weather.
    OutdoorAir,
    /// From boreholes or ground loops at a steady temperature.
    Ground { brine_c: f64 },
    /// From the exhaust air, never cooled below the given temperature.
    ExhaustAir { coldest_c: f64 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeatPump {
    pub source: HeatSource,
    /// Heat output and coefficient of performance at the rated temperatures.
    pub rated_heat_w: f64,
    pub rated_cop: f64,
    pub rated_source_c: f64,
    pub rated_supply_c: f64,
    pub makes_hot_water: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Boiler {
    pub carrier: EnergyCarrier,
    /// Heat delivered per unit of bought energy.
    pub efficiency: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum CoolingSource {
    Chiller { cop: f64 },
    DistrictCooling,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SolarCollector {
    pub area_m2: f64,
    pub orientation: Orientation,
    pub zero_loss_efficiency: f64,
    pub loss_w_m2k: f64,
    pub tank_l: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SolarCells {
    pub peak_power_w: f64,
    pub orientation: Orientation,
    /// Everything lost between the cells' rating and the socket.
    pub performance_ratio: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plant {
    /// Used first, up to its capacity.
    pub heat_pump: Option<HeatPump>,
    /// Covers what the heat pump doesn't.
    pub boiler: Boiler,
    pub cooling: Option<CoolingSource>,
    /// Water temperature to the heating system on the coldest day and at 20 °C outdoors.
    pub supply_c_coldest: f64,
    pub supply_c_warmest: f64,
    pub hot_water_c: f64,
    /// Heat lost all year from hot water circulation, and the share of it that heats the zones.
    pub circulation_loss_w: f64,
    pub circulation_loss_useful_share: f64,
    /// Electricity for pumps and controls, all year.
    pub auxiliary_electricity_w: f64,
    pub solar_collector: Option<SolarCollector>,
    pub solar_cells: Option<SolarCells>,
}

impl Layer {
    pub fn slab(&self) -> Slab {
        Slab {
            thickness_m: self.thickness_m,
            conductivity_w_mk: self.material.conductivity_w_mk,
            density_kg_m3: self.material.density_kg_m3,
            specific_heat_j_kgk: self.material.specific_heat_j_kgk,
        }
    }
}

impl Construction {
    pub fn slabs(&self) -> Vec<Slab> {
        self.layers.iter().map(Layer::slab).collect()
    }
}

impl ScheduleRule {
    /// January 1 is Monday in the model year, including when a period spans New Year.
    pub(crate) fn applies_in_typical_year(&self, day: u16, hour: u8) -> bool {
        self.applies(day, usize::from(day % 7), hour)
    }

    /// `day` counts from 0 for 1 January, `weekday` from 0 for Monday.
    pub fn applies(&self, day: u16, weekday: usize, hour: u8) -> bool {
        let day = day + 1;
        let in_period = if self.first_day <= self.last_day {
            (self.first_day..=self.last_day).contains(&day)
        } else {
            day >= self.first_day || day <= self.last_day
        };
        in_period
            && self.weekdays.get(weekday).copied().unwrap_or(false)
            && (self.from_hour..self.to_hour).contains(&hour)
    }
}

impl Zone {
    /// Count the hours of each actual case, including overrides, before weighting the loads.
    pub(crate) fn mean_building_electricity_w_m2(&self, project: &Project) -> f64 {
        let mut hours = std::collections::BTreeMap::new();
        for hour in 0..crate::HOURS_PER_YEAR {
            *hours.entry(self.case_at(hour)).or_insert(0_u32) += 1;
        }
        hours
            .into_iter()
            .filter_map(|(id, count)| {
                let case = project.operating_case(id)?;
                Some(case.building_electricity_w_m2 * f64::from(count))
            })
            .sum::<f64>()
            / crate::HOURS_PER_YEAR as f64
    }

    /// The operating case for an hour of the year. The typical year starts on a Monday.
    pub fn case_at(&self, hour_of_year: usize) -> Id {
        let day = hour_of_year / 24;
        let hour = (hour_of_year % 24) as u8;
        self.schedule
            .iter()
            .rev()
            .find(|rule| rule.applies_in_typical_year(day as u16, hour))
            .map_or(self.operating_case, |rule| rule.operating_case)
    }
}

impl Project {
    pub fn construction(&self, id: Id) -> Option<&Construction> {
        self.constructions.iter().find(|c| c.id == id)
    }

    pub fn window_type(&self, id: Id) -> Option<&WindowType> {
        self.window_types.iter().find(|w| w.id == id)
    }

    pub fn operating_case(&self, id: Id) -> Option<&OperatingCase> {
        self.operating_cases.iter().find(|c| c.id == id)
    }

    pub fn air_handling_unit(&self, id: Id) -> Option<&AirHandlingUnit> {
        self.air_handling_units.iter().find(|a| a.id == id)
    }

    pub fn floor_area_m2(&self) -> f64 {
        let sum: f64 = self.zones.iter().map(|z| z.floor_area_m2).sum();
        // Areas such as 10.2 + 21.9 + 17.9 must reach a limit of 50 exactly.
        (sum * 1e6).round() / 1e6
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(first_day: u16, last_day: u16) -> ScheduleRule {
        ScheduleRule {
            operating_case: 2,
            first_day,
            last_day,
            weekdays: [true, true, true, true, true, false, false],
            from_hour: 8,
            to_hour: 17,
        }
    }

    #[test]
    fn a_rule_applies_within_its_days_weekdays_and_hours() {
        let rule = rule(1, 31);
        assert!(rule.applies(0, 0, 8));
        assert!(rule.applies(30, 0, 16));
        assert!(!rule.applies(31, 0, 8), "after the last day");
        assert!(!rule.applies(0, 5, 8), "on a Saturday");
        assert!(!rule.applies(0, 0, 7), "before the first hour");
        assert!(!rule.applies(0, 0, 17), "the last hour is not included");
    }

    #[test]
    fn a_period_can_span_new_year() {
        let rule = rule(350, 10);
        assert!(rule.applies(349, 0, 8));
        assert!(rule.applies(9, 0, 8));
        assert!(!rule.applies(100, 0, 8));
    }
}
