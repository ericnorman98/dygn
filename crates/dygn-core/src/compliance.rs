//! Compares a building with Boverket's rules on energy, BFS 2026:9.
//!
//! The rules judge the building with typical use for its category, not with the project's own
//! operating cases, so the year is calculated once more with the values of annex 1.

use std::collections::BTreeMap;

use crate::climate::{Climate, DesignWinter};
use crate::conduction::{Slab, outward_share, u_value};
use crate::ground::GroundFloor;
pub use crate::model::Level;
use crate::model::{
    AirHandlingUnit, Category, Construction, EnergyCarrier, Exposure, HumidifierHeat, Id, Layer,
    OperatingCase, Part, Project, Zone,
};
use crate::moist_air::{EVAPORATION_J_KG, at_relative_humidity_kg_kg, saturated_kg_kg};
use crate::resolve::resolved;
use crate::results::{Results, add_up};
use crate::simulate::{
    AIR_HEAT_J_KGK, PARTITION_M2K_W, PassedOn, SETPOINT_EPSILON_K, SimulationError, SupplyAir,
    Transfer, ZoneFlow, ZoneHour, heated_from, inner_surface_m2k_w, simulate, supply_air,
};
use crate::systems::{ExhaustAir, Sources, run_heat_pumps, supply_temperature_c};

const MUNICIPALITIES: &str = include_str!("../data/municipalities.csv");
const HOURS_PER_YEAR: f64 = 8760.0;
const OUTER_SURFACE_M2K_W: f64 = 0.04;
const AIR_WH_M3K: f64 = 0.335;
/// The rules give no temperature for opening windows in summer, so the same is assumed for every
/// building. Otherwise the energy figure would depend on the user's own habit.
pub const AIRING_ABOVE_C: f64 = 24.0;
/// Nor do they tell how much moisture people, cooking and washing give off, which matters where
/// there are humidifiers or cooling that condenses water. About what a small family gives off in a
/// house, or an office where everybody is at work.
pub const MOISTURE_G_H_M2: f64 = 2.0;
// Humidifying is not named in the rules either. It treats the air of the ventilation, which the
// energy figure covers (chapter 1, section 8), so electricity for steam counts there. The electric
// power only covers heating and hot water (section 15), so steam is left out of it. Heat from the
// heating system counts in both, whatever it evaporates.
const MOST_FLOW_STEPS: usize = 100;
/// Atemp only counts space meant to be heated to more than this (chapter 1, section 5).
pub(crate) const COLDEST_COUNTED_C: f64 = 10.0;

/// Annex 1, tables 2-10.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TypicalUse {
    pub heat_to_c: f64,
    pub cool_to_c: Option<f64>,
    pub outdoor_air_l_sm2: f64,
    pub internal_load_w_m2: f64,
    pub hot_water_kwh_m2: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Requirement {
    pub value: f64,
    /// `None` where the rules set no limit for the building as a whole.
    pub limit: Option<f64>,
}

impl Requirement {
    /// `None` when there is nothing to compare with.
    pub fn is_met(&self) -> Option<bool> {
        self.limit.map(|limit| self.value <= limit)
    }
}

/// The energy figure needs an estimate of the cooling, even where none is installed.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[error("zone {zone} exceeds {limit_c} °C for {hours} hours and has no cooling estimate")]
pub struct CoolingEstimate {
    pub zone: String,
    pub limit_c: f64,
    pub hours: usize,
}

#[derive(Clone, Debug)]
pub struct Compliance {
    pub level: Level,
    /// E-tal, kWh/m² and year.
    pub energy_performance: Result<Requirement, CoolingEstimate>,
    /// Um, W/m²K.
    pub mean_u: Requirement,
    /// Pel, W/m².
    pub electric_power: Requirement,
    pub fossil_free: bool,
    pub geographic_factor: f64,
    pub time_constant_h: f64,
    pub design_temperature_c: f64,
    /// Where Boverket gives that temperature for.
    pub design_place: &'static str,
    /// The year with typical use, for the report. Without the zones that aren't counted.
    pub typical: Results,
}

impl Compliance {
    /// A new building may burn no fossil fuel at all on site (chapter 2, section 2). For an
    /// altered building it depends on the alteration.
    pub fn is_fossil_rule_met(&self) -> Option<bool> {
        match self.level {
            Level::Existing if !self.fossil_free => None,
            _ => Some(self.fossil_free),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ComplianceError {
    #[error("the project has no comparison level")]
    NoLevel,
    #[error("no geographic factor for the municipality \"{0}\"")]
    UnknownMunicipality(String),
    #[error("the weather is not from Sweden")]
    ForeignClimate,
    /// 1 kap. 9 § asks for the weather of a normal year.
    #[error("{0} is not a normal year")]
    ActualYear(i32),
    #[error("the conditioned area is below 50 m²")]
    BelowMinimumArea,
    #[error("the rules leave out every zone")]
    NothingCounted,
    #[error("zone {0} is heated to at most {COLDEST_COUNTED_C} °C")]
    TooColdToCount(String),
    #[error("no design air flow for zone {0}")]
    NoAirFlow(String),
    #[error("building electricity exceeds the typical internal load in zone {0}")]
    ExcessBuildingGains(String),
    #[error(transparent)]
    Simulation(#[from] SimulationError),
}

/// Every municipality with its geographic factor, in alphabetical order (annex 3).
pub fn municipalities() -> impl Iterator<Item = (&'static str, f64)> {
    MUNICIPALITIES.lines().skip(1).filter_map(|line| {
        let (name, factor) = line.split_once(';')?;
        Some((name, factor.parse().ok()?))
    })
}

pub fn geographic_factor(municipality: &str) -> Option<f64> {
    municipalities()
        .find(|(name, _)| *name == municipality)
        .map(|(_, factor)| factor)
}

pub fn weighting_factor(carrier: EnergyCarrier) -> f64 {
    match carrier {
        EnergyCarrier::Electricity | EnergyCarrier::FossilFuel => 1.8,
        EnergyCarrier::DistrictHeating => 0.7,
        EnergyCarrier::DistrictCooling | EnergyCarrier::RenewableFuel => 0.6,
    }
}

/// `None` for what the rules leave out.
pub fn typical_use(category: Category) -> Option<TypicalUse> {
    let (heat_to_c, cool_to_c, outdoor_air_l_sm2, internal_load_w_m2, hot_water_kwh_m2) =
        match category {
            Category::SmallHouse => (21.0, None, 0.35, 3.7, 20.0),
            Category::Apartments => (21.0, None, 0.35, 3.7, 25.0),
            Category::Office => (21.0, Some(23.0), 0.43, 4.6, 4.0),
            Category::Education => (21.0, Some(24.0), 0.84, 5.4, 7.0),
            Category::Hospital => (22.0, Some(24.0), 1.8, 7.3, 17.0),
            Category::LodgingRestaurant => (22.0, Some(24.0), 1.4, 7.0, 24.0),
            Category::Sports => (20.0, None, 0.88, 7.1, 17.0),
            Category::RetailCulture => (20.0, Some(23.0), 1.1, 7.9, 10.0),
            Category::Other => (15.0, None, 0.10, 2.1, 5.0),
            Category::NotCounted => return None,
        };
    Some(TypicalUse {
        heat_to_c,
        cool_to_c,
        outdoor_air_l_sm2,
        internal_load_w_m2,
        hot_water_kwh_m2,
    })
}

/// Annex 2, tables 1-3. `area_m2` is the area of the whole building.
fn energy_limit(level: Level, category: Category, area_m2: f64, factor: f64) -> f64 {
    let size = if area_m2 < 90.0 {
        0
    } else if area_m2 < 130.0 {
        1
    } else {
        2
    };
    type Row = (f64, f64);
    let (houses, others): ([Row; 3], [Row; 8]) = match level {
        Level::NewNearlyZeroEnergy => (
            [(20.0, 80.0), (19.0, 76.0), (18.0, 72.0)],
            [
                (40.0, 35.0),
                (29.0, 46.0),
                (38.0, 44.0),
                (78.0, 45.0),
                (72.0, 30.0),
                (42.0, 48.0),
                (58.0, 41.0),
                (16.0, 28.0),
            ],
        ),
        Level::NewZeroEmission => (
            [(18.0, 72.0), (18.0, 68.0), (17.0, 64.0)],
            [
                (39.0, 29.0),
                (27.0, 41.0),
                (36.0, 38.0),
                (74.0, 37.0),
                (70.0, 22.0),
                (40.0, 41.0),
                (55.0, 34.0),
                (15.0, 25.0),
            ],
        ),
        Level::Existing => (
            [(23.0, 96.0), (21.0, 89.0), (20.0, 80.0)],
            [
                (41.0, 42.0),
                (34.0, 59.0),
                (42.0, 59.0),
                (81.0, 50.0),
                (78.0, 53.0),
                (46.0, 68.0),
                (62.0, 49.0),
                (22.0, 55.0),
            ],
        ),
    };
    let (fixed, per_factor) = match category {
        Category::SmallHouse => houses[size],
        Category::Apartments => others[0],
        Category::Office => others[1],
        Category::Education => others[2],
        Category::Hospital => others[3],
        Category::LodgingRestaurant => others[4],
        Category::Sports => others[5],
        Category::RetailCulture => others[6],
        // Only counted zones are asked for a limit on energy or power.
        Category::Other | Category::NotCounted => others[7],
    };
    fixed + per_factor * factor
}

/// Annex 2, table 4.
fn mean_u_limit(category: Category, storeys: u16) -> f64 {
    match category {
        Category::SmallHouse if storeys <= 1 => 0.30,
        Category::SmallHouse | Category::Apartments => 0.40,
        _ => 0.50,
    }
}

/// Annex 2, table 5.
fn power_limit(category: Category, area_m2: f64, factor: f64) -> f64 {
    let (fixed, per_factor) = match category {
        Category::SmallHouse if area_m2 < 130.0 => (11.0, 18.0 * 130.0 / area_m2),
        Category::SmallHouse => (11.0, 18.0),
        Category::Apartments | Category::LodgingRestaurant => (13.0, 10.0),
        Category::Office => (1.0, 12.0),
        Category::Education => (4.0, 17.0),
        Category::Hospital => (9.0, 13.0),
        Category::Sports => (9.0, 15.0),
        Category::RetailCulture => (5.0, 14.0),
        Category::Other | Category::NotCounted => (3.0, 7.0),
    };
    fixed + per_factor * factor
}

/// A building with several categories gets their limits in proportion to their areas.
fn weighted(project: &Project, limit: impl Fn(&Zone) -> f64) -> f64 {
    project
        .zones
        .iter()
        .map(|z| limit(z) * z.floor_area_m2)
        .sum::<f64>()
        / project.floor_area_m2()
}

/// The typical use of a zone in this project, after its deductions.
pub fn typical_use_in(project: &Project, zone: &Zone) -> Option<TypicalUse> {
    let use_ = typical_use(zone.category)?;
    Some(TypicalUse {
        outdoor_air_l_sm2: use_.outdoor_air_l_sm2 * (1.0 - project.deductions.outdoor_air_share),
        hot_water_kwh_m2: use_.hot_water_kwh_m2 * (1.0 - project.deductions.hot_water_share),
        ..use_
    })
}

fn is_counted(zone: &Zone) -> bool {
    zone.category != Category::NotCounted
}

/// The building without the zones that the rules leave out. The other zones keep their share, by
/// area, of what the whole building has in common. What is left can border on zones that are gone,
/// so it holds the installations and the areas but can't be simulated.
fn counted(project: &Project) -> Project {
    let mut rest = project.clone();
    rest.zones.retain(is_counted);
    let share = rest.floor_area_m2() / project.floor_area_m2();
    let plant = &mut rest.plant;
    plant.circulation_loss_w *= share;
    plant.auxiliary_electricity_w *= share;
    for pump in &mut plant.heat_pumps {
        pump.rated_heat_w *= share;
    }
    if let Some(boreholes) = &mut plant.boreholes {
        // Shorter boreholes answer nearly the same for each metre.
        boreholes.depth_m *= share;
    }
    if let Some(cooling) = &mut plant.free_cooling {
        cooling.max_power_w *= share;
    }
    if let Some(collector) = &mut plant.solar_collector {
        collector.area_m2 *= share;
        collector.tank_l *= share;
    }
    for cells in &mut plant.solar_cells {
        cells.peak_power_w *= share;
    }
    if let Some(battery) = &mut plant.battery {
        battery.capacity_wh *= share;
        battery.max_power_w *= share;
    }
    rest
}

/// What a unit supplies, extracts, and at most sends back to the rooms, l/s.
fn unit_flows_l_s(project: &Project, unit: &AirHandlingUnit) -> (f64, f64, f64) {
    let zones = project.zones.iter();
    let (supply, exhaust) = zones
        .filter(|zone| zone.air_handling_unit == Some(unit.id))
        .fold((0.0, 0.0), |(supply, exhaust), zone| {
            (supply + zone.supply_air_l_s, exhaust + zone.exhaust_air_l_s)
        });
    let returned = f64::min(unit.recirculated_share * supply, exhaust);
    (supply, exhaust, returned)
}

/// Raises the flows of the counted zones until as much air comes from outdoors as before, now
/// that their units send some of it back.
fn make_up_for_recirculation(project: &mut Project) {
    for index in 0..project.air_handling_units.len() {
        let id = Some(project.air_handling_units[index].id);
        let wanted: Vec<(f64, f64)> = project
            .zones
            .iter()
            .map(|zone| (zone.supply_air_l_s, zone.exhaust_air_l_s))
            .collect();
        // Once is enough, unless a zone that keeps its own flow is on the unit too.
        for _ in 0..MOST_FLOW_STEPS {
            let (supply, exhaust, returned) =
                unit_flows_l_s(project, &project.air_handling_units[index]);
            let through = supply.max(exhaust);
            if through <= 0.0 {
                break;
            }
            let rise = through / (through - returned);
            let mut moved_l_s: f64 = 0.0;
            for (zone, (supply, exhaust)) in project.zones.iter_mut().zip(&wanted) {
                if is_counted(zone) && zone.air_handling_unit == id {
                    moved_l_s = moved_l_s
                        .max((supply * rise - zone.supply_air_l_s).abs())
                        .max((exhaust * rise - zone.exhaust_air_l_s).abs());
                    zone.supply_air_l_s = supply * rise;
                    zone.exhaust_air_l_s = exhaust * rise;
                }
            }
            if moved_l_s < 1e-9 {
                break;
            }
        }
    }
}

/// The same building at typical use. Retain the timing of installed equipment, including
/// lighting, and the project's comfort cooling where Annex 1 gives no cooling temperature.
/// Zones that the rules leave out keep their own use.
pub fn with_typical_use(project: &Project) -> Project {
    let mut typical = project.clone();
    typical.operating_cases.clear();
    let (mut supply_l_s, mut exhaust_l_s, mut wanted_l_s) = (0.0, 0.0, 0.0);
    for zone in &mut typical.zones {
        let use_ = typical_use_in(project, zone);
        if let Some(use_) = use_ {
            // Power limits affect delivered heat and comfort in the project run. Using that
            // shortfall as an energy saving here would reward an undersized installation.
            zone.max_heating_w = None;
            zone.max_cooling_w = None;
            // The rules set the flow, whatever the temperature.
            zone.boost = None;
            // The flow ratio belongs to the installation, even when the schedule stops the fans.
            let flow = zone.supply_air_l_s.max(zone.exhaust_air_l_s);
            let wanted = use_.outdoor_air_l_sm2 * zone.floor_area_m2;
            if flow > 0.0 {
                zone.supply_air_l_s *= wanted / flow;
                zone.exhaust_air_l_s *= wanted / flow;
                supply_l_s += zone.supply_air_l_s;
                exhaust_l_s += zone.exhaust_air_l_s;
            }
            wanted_l_s += wanted;
        }

        let lighting = zone.mean_building_electricity_w_m2(project);
        // An operating case can serve several categories. Remap references per zone and
        // preserve the schedule order, including exceptions that override earlier rules.
        let mut mapped = BTreeMap::new();
        let ids = std::iter::once(&mut zone.operating_case).chain(
            zone.schedule
                .iter_mut()
                .map(|rule| &mut rule.operating_case),
        );
        for id in ids {
            let Some(own) = project.operating_case(*id) else {
                continue;
            };
            *id = *mapped.entry(*id).or_insert_with(|| {
                let id = typical.operating_cases.len() as u32 + 1;
                let own = OperatingCase { id, ..own.clone() };
                typical.operating_cases.push(match use_ {
                    None => own,
                    Some(use_) => OperatingCase {
                        heat_to_c: use_.heat_to_c,
                        // The project's own limits can lie below the temperature the category is
                        // heated to, for example at night. The room is never cooled below it.
                        cool_to_c: use_
                            .cool_to_c
                            .or(own.cool_to_c)
                            .map(|limit| limit.max(use_.heat_to_c))
                            .filter(|_| project.plant.cooling.is_some()),
                        air_out_above_c: own.air_out_above_c.map(|_| AIRING_ABOVE_C),
                        activity_electricity_w_m2: (use_.internal_load_w_m2 - lighting).max(0.0),
                        people_w_m2: 0.0,
                        moisture_g_h_m2: MOISTURE_G_H_M2,
                        activity: None,
                        hot_water_w_m2: use_.hot_water_kwh_m2 * 1000.0 / HOURS_PER_YEAR,
                        ventilation_share: 1.0,
                        ..own
                    },
                });
                id
            });
        }
    }
    // Where some zones are supplied and others extracted from, the same air serves both.
    let through_l_s = f64::max(supply_l_s, exhaust_l_s);
    if through_l_s > 0.0 {
        for zone in &mut typical.zones {
            if is_counted(zone) {
                zone.supply_air_l_s *= wanted_l_s / through_l_s;
                zone.exhaust_air_l_s *= wanted_l_s / through_l_s;
            }
        }
    }
    make_up_for_recirculation(&mut typical);
    for unit in &mut typical.air_handling_units {
        unit.holds_outdoor_air = true;
    }
    typical
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LossKind {
    Part,
    Window,
    ThermalBridge,
}

/// What one part of the envelope lets through per degree.
#[derive(Clone, Debug, PartialEq)]
pub struct Loss {
    pub zone: Id,
    pub kind: LossKind,
    pub name: String,
    /// U in W/m²K, or for a thermal bridge Ψ in W/mK or χ in W/K.
    pub transmittance: f64,
    /// Area in m², or for a thermal bridge its length in m or how many there are.
    pub size: f64,
}

impl Loss {
    pub fn w_k(&self) -> f64 {
        self.transmittance * self.size
    }
}

/// Heat losses per degree through the envelope, and its inner area.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Envelope {
    pub loss_w_k: f64,
    pub area_m2: f64,
}

impl Envelope {
    /// The effective transmittance used for Um, including corrections and the boundary
    /// on the other side. Walls and floors within the building have no entry in the envelope.
    pub fn part_u_w_m2k(project: &Project, part: &Part) -> Option<f64> {
        let construction = project.construction(part.construction)?;
        let slabs = construction.slabs();
        let extra = construction.extra_u_w_m2k;
        Some(match part.exposure {
            Exposure::Internal | Exposure::Zone { .. } => return None,
            Exposure::Outdoor(orientation) => {
                u_value(
                    &slabs,
                    OUTER_SURFACE_M2K_W,
                    inner_surface_m2k_w(orientation.tilt_deg),
                ) + extra
            }
            Exposure::Unheated { reduction } => {
                let inner = inner_surface_m2k_w(90.0);
                (u_value(&slabs, inner, inner) + extra) * reduction
            }
            Exposure::Ground { perimeter_m } => {
                let layers = slabs.iter().map(|s| s.resistance_m2k_w()).sum();
                let surfaces = inner_surface_m2k_w(180.0) + OUTER_SURFACE_M2K_W;
                let conductivity = project.site.ground_conductivity_w_mk;
                GroundFloor::new(part.area_m2, perimeter_m, layers, surfaces, conductivity).u_w_m2k
                    + extra
            }
        })
    }

    /// Every part of the envelope by itself.
    pub fn losses(project: &Project, zones: &[Zone]) -> Vec<Loss> {
        let mut losses = Vec::new();
        for zone in zones {
            let mut add = |kind, name: &str, transmittance, size| {
                losses.push(Loss {
                    zone: zone.id,
                    kind,
                    name: name.to_owned(),
                    transmittance,
                    size,
                });
            };
            for part in &zone.parts {
                if let Some(u) = Self::part_u_w_m2k(project, part) {
                    add(LossKind::Part, &part.name, u, part.area_m2);
                }
            }
            for window in &zone.windows {
                let window_type = project.window_type(window.window_type);
                let u = window_type.map_or(0.0, |w| w.u_w_m2k);
                add(LossKind::Window, &window.name, u, window.area_m2);
            }
            for bridge in &zone.thermal_bridges {
                let kind = LossKind::ThermalBridge;
                add(kind, &bridge.name, bridge.psi_w_mk, bridge.length_m);
            }
        }
        losses
    }

    pub fn of(project: &Project, zones: &[Zone]) -> Self {
        let losses = Self::losses(project, zones);
        let areas = losses
            .iter()
            .filter(|loss| loss.kind != LossKind::ThermalBridge);
        Self {
            loss_w_k: losses.iter().map(Loss::w_k).sum(),
            area_m2: areas.map(|loss| loss.size).sum(),
        }
    }

    pub fn mean_u_w_m2k(&self) -> f64 {
        if self.area_m2 > 0.0 {
            self.loss_w_k / self.area_m2
        } else {
            0.0
        }
    }
}

/// Heat stored per degree in the layers nearest the rooms, at most 10 cm and only inside the
/// insulation (SS-EN ISO 13786, simplified).
fn effective_capacity_wh_k(project: &Project) -> f64 {
    fn face_wh_m2k<'a>(layers: impl Iterator<Item = &'a Layer>, depth_m: f64) -> f64 {
        const INSULATION_W_MK: f64 = 0.06;
        let mut left = depth_m.min(0.1);
        let mut capacity = 0.0;
        for layer in layers {
            let slab = layer.slab();
            if slab.conductivity_w_mk < INSULATION_W_MK || left <= 0.0 {
                break;
            }
            let used = slab.thickness_m.min(left);
            left -= used;
            capacity += used * slab.density_kg_m3 * slab.specific_heat_j_kgk / 3600.0;
        }
        capacity
    }

    let mut total = 0.0;
    for zone in &project.zones {
        total += zone.floor_area_m2 * 10_000.0 / 3600.0;
        for part in &zone.parts {
            let Some(construction) = project.construction(part.construction) else {
                continue;
            };
            let layers = &construction.layers;
            let thickness_m: f64 = layers.iter().map(|l| l.thickness_m).sum();
            // The two finishes can differ. Stop at the middle to count each layer only once.
            let is_inside = matches!(part.exposure, Exposure::Internal | Exposure::Zone { .. });
            let capacity = if is_inside {
                face_wh_m2k(layers.iter().rev(), thickness_m / 2.0)
                    + face_wh_m2k(layers.iter(), thickness_m / 2.0)
            } else {
                face_wh_m2k(layers.iter().rev(), thickness_m)
            };
            total += part.area_m2 * capacity;
        }
    }
    total
}

/// Winter estimate of normal leakage as a twentieth of the flow at 50 Pa.
fn leakage_l_s(project: &Project, zone: &Zone) -> f64 {
    zone.parts
        .iter()
        .filter(|p| matches!(p.exposure, Exposure::Outdoor(_)))
        .filter_map(|p| Some(project.construction(p.construction)?.leakage_50pa_l_sm2 * p.area_m2))
        .chain(zone.windows.iter().filter_map(|w| {
            Some(project.window_type(w.window_type)?.leakage_50pa_l_sm2 * w.area_m2)
        }))
        .sum::<f64>()
        / 20.0
}

fn total_l_s(zones: &[Zone], flow: fn(&Zone) -> f64) -> f64 {
    zones.iter().map(flow).sum()
}

/// The building with the flows that the operating case of each zone asks of its fans.
fn with_running_fans(project: &Project) -> Project {
    let mut running = project.clone();
    for zone in &mut running.zones {
        let case = project.operating_case(zone.operating_case);
        let share = case.map_or(1.0, |case| case.ventilation_share);
        zone.supply_air_l_s *= share;
        zone.exhaust_air_l_s *= share;
    }
    running
}

/// Nominal recovery for the time constant, before selecting the design temperature.
fn air_loss_w_k(project: &Project) -> f64 {
    let recovered = |unit: &AirHandlingUnit| {
        let (supply, exhaust, returned) = unit_flows_l_s(project, unit);
        returned + unit.heat_recovery.unwrap_or(0.0) * (f64::min(supply, exhaust) - returned)
    };
    let supply = total_l_s(&project.zones, |z| z.supply_air_l_s);
    let exhaust = total_l_s(&project.zones, |z| z.exhaust_air_l_s);
    let leaking: f64 = project.zones.iter().map(|z| leakage_l_s(project, z)).sum();
    let recovered: f64 = project.air_handling_units.iter().map(recovered).sum();
    (supply.max(exhaust) - recovered + leaking) * 3.6 * AIR_WH_M3K
}

/// Heat transfer coefficient of a wall between two zones, from room to room.
pub fn partition_u_w_m2k(construction: &Construction) -> f64 {
    u_value(&construction.slabs(), PARTITION_M2K_W, PARTITION_M2K_W) + construction.extra_u_w_m2k
}

/// Heat that zones give each other through their walls and floors, W per zone.
fn to_zones_w(project: &Project, indoor_c: &[f64]) -> Vec<f64> {
    let mut leaves_w = vec![0.0; project.zones.len()];
    for (inner, zone) in project.zones.iter().enumerate() {
        for part in &zone.parts {
            let Exposure::Zone { id } = part.exposure else {
                continue;
            };
            let (Some(outer), Some(construction)) = (
                project.zone_index(id),
                project.construction(part.construction),
            ) else {
                continue;
            };
            let passes_w = partition_u_w_m2k(construction)
                * part.area_m2
                * (indoor_c[inner] - indoor_c[outer]);
            leaves_w[inner] += passes_w;
            leaves_w[outer] -= passes_w;
        }
    }
    leaves_w
}

/// What the heating inside floors, walls and ceilings has to give on top of what the zone needs,
/// since some of it leaves the counted building instead, W. The zone's own heater covers the rest.
fn lost_from_layers_w(project: &Project, zone: usize, needed_w: f64) -> f64 {
    let (mut reaches_w, mut lost_w) = (0.0, 0.0);
    for (owner, other) in project.zones.iter().enumerate() {
        for part in &other.parts {
            let Some(construction) = project.construction(part.construction) else {
                continue;
            };
            let full_w = construction.full_heat_w_m2() * part.area_m2;
            if full_w <= 0.0 || heated_from(project, owner, part) != zone {
                continue;
            }
            let lost_share = lost_share(project, (owner, part), zone, construction);
            reaches_w += full_w * (1.0 - lost_share);
            lost_w += full_w * lost_share;
        }
    }
    if reaches_w <= 0.0 {
        return 0.0;
    }
    lost_w * (needed_w.max(0.0) / reaches_w).min(1.0)
}

/// The share of the heat released inside a part that leaves the counted building when nothing
/// changes. `zone` is the one that it heats, and `owner` the one that it is entered in.
fn lost_share(
    project: &Project,
    (owner, part): (usize, &Part),
    zone: usize,
    construction: &Construction,
) -> f64 {
    let slabs = construction.slabs();
    let layers_m2k_w: f64 = slabs.iter().map(Slab::resistance_m2k_w).sum();
    match part.exposure {
        Exposure::Outdoor(orientation) => {
            let inner = inner_surface_m2k_w(orientation.tilt_deg);
            outward_share(&slabs, OUTER_SURFACE_M2K_W, inner)
        }
        Exposure::Unheated { .. } => {
            let inner = inner_surface_m2k_w(90.0);
            outward_share(&slabs, inner, inner)
        }
        Exposure::Ground { perimeter_m } => {
            let inner = inner_surface_m2k_w(180.0);
            let surfaces = inner + OUTER_SURFACE_M2K_W;
            let conductivity = project.site.ground_conductivity_w_mk;
            let floor = GroundFloor::new(
                part.area_m2,
                perimeter_m,
                layers_m2k_w,
                surfaces,
                conductivity,
            );
            outward_share(&slabs, 1.0 / floor.u_w_m2k - layers_m2k_w - inner, inner)
        }
        Exposure::Internal => 0.0,
        Exposure::Zone { id } => {
            let outwards = outward_share(&slabs, PARTITION_M2K_W, PARTITION_M2K_W);
            let behind = if owner == zone {
                project.zone_index(id)
            } else {
                Some(owner)
            };
            let behind = behind.and_then(|behind| project.zones.get(behind));
            // Whatever reaches another counted zone is of use there.
            match behind.map(is_counted) {
                Some(true) | None => 0.0,
                Some(false) if owner == zone => outwards,
                Some(false) => 1.0 - outwards,
            }
        }
    }
}

/// Heat that the heating system gives a humidifier for the outdoor air in a zone, W. The air is
/// taken to be saturated outdoors, as it nearly is on a cold day.
fn evaporation_w(zone: &Zone, indoor_c: f64, outdoor_l_s: f64, design_c: f64) -> f64 {
    let Some(humidifier) = zone
        .humidifier
        .filter(|humidifier| humidifier.heat == HumidifierHeat::HeatingSystem)
    else {
        return 0.0;
    };
    let wanted = at_relative_humidity_kg_kg(indoor_c, humidifier.lowest_relative_humidity);
    let missing_kg_kg = (wanted - saturated_kg_kg(design_c)).max(0.0);
    outdoor_l_s * 3.6 * AIR_WH_M3K / AIR_HEAT_J_KGK * missing_kg_kg * EVAPORATION_J_KG
}

/// Electric power for heating and hot water at the design temperature, in watts. `whole` is the
/// building at typical use, and `counted` what is left of it without the zones left out. Those
/// keep the temperature and the fans of their own use, and only matter for what they exchange with
/// the others.
/// `brine_c` is what the boreholes give then, when the project tells how they are made.
fn electric_power_w(
    whole: &Project,
    counted: &Project,
    design_c: f64,
    brine_c: Option<f64>,
) -> f64 {
    let area_m2 = counted.floor_area_m2();
    let plant = &counted.plant;
    let useful_w = plant.circulation_loss_w * plant.circulation_loss_useful_share;
    let mut water_w = plant.circulation_loss_w;
    let mut heating_w = 0.0;
    let mut exhaust = Vec::with_capacity(counted.zones.len());
    let flows: Vec<ZoneFlow> = whole
        .zones
        .iter()
        .map(|zone| {
            let own = whole.operating_case(zone.operating_case);
            let use_ = typical_use(zone.category);
            // The references have been validated.
            let heat_to_c = use_
                .map(|u| u.heat_to_c)
                .or(own.map(|case| case.heat_to_c))
                .unwrap_or(f64::NAN);
            ZoneFlow {
                supply_l_s: zone.supply_air_l_s,
                exhaust_l_s: zone.exhaust_air_l_s,
                indoor_c: heat_to_c,
                heat_to_c,
                cooled: use_.is_some_and(|u| u.cool_to_c.is_some()),
            }
        })
        .collect();
    let indoor_c: Vec<f64> = flows.iter().map(|flow| flow.indoor_c).collect();
    let to_zones_w = to_zones_w(whole, &indoor_c);
    let transfers = Transfer::all(whole);
    let left_over: Vec<(f64, f64)> = flows
        .iter()
        .enumerate()
        .map(|(zone, flow)| {
            let led_l_s = Transfer::net_l_s(&transfers, zone);
            (flow.supply_l_s - flow.exhaust_l_s + led_l_s, flow.indoor_c)
        })
        .collect();
    let passed_on = PassedOn::between(&left_over);
    for (index, (zone, flow)) in whole.zones.iter().zip(&flows).enumerate() {
        let Some(use_) = typical_use_in(whole, zone) else {
            continue;
        };
        let indoor_c = flow.indoor_c;
        let unit = zone
            .air_handling_unit
            .and_then(|id| whole.air_handling_unit(id));
        let supply = match unit {
            Some(unit) => {
                let zones = whole.zones.iter().zip(&flows);
                let on_unit: Vec<ZoneFlow> = zones
                    .filter(|(other, _)| other.air_handling_unit == Some(unit.id))
                    .map(|(_, flow)| *flow)
                    .collect();
                supply_air(unit, &on_unit, design_c, AIR_WH_M3K * 3600.0)
            }
            None => SupplyAir::without_unit(design_c, indoor_c),
        };
        exhaust.push(ExhaustAir {
            flow_l_s: flow.exhaust_l_s * supply.leaving_share,
            temperature_c: supply.exhaust_leaves_c,
            // Little condenses from the dry air of a cold day, so it isn't counted on.
            vapour_kg_kg: None,
        });

        let envelope = Envelope::of(whole, std::slice::from_ref(zone));
        let w_k = |flow_l_s: f64| flow_l_s * 3.6 * AIR_WH_M3K;
        let led_w: f64 = transfers
            .iter()
            .filter(|t| t.to == index)
            .map(|t| w_k(t.flow_l_s) * (indoor_c - flows[t.from].indoor_c))
            .sum();
        let surplus_l_s = left_over[index].0;
        let from_zones_l_s = passed_on.to(surplus_l_s);
        let supply_w_k = w_k(flow.supply_l_s);
        let drawn_in_l_s = (-surplus_l_s).max(0.0) - from_zones_l_s;
        let loss_w = (envelope.loss_w_k + w_k(drawn_in_l_s + leakage_l_s(whole, zone)))
            * (indoor_c - design_c)
            + supply.carried_w(supply_w_k, indoor_c, design_c)
            + w_k(from_zones_l_s) * (indoor_c - passed_on.temperature_c)
            + led_w
            + to_zones_w[index];
        let gain_w = (use_.internal_load_w_m2 + useful_w / area_m2) * zone.floor_area_m2
            + supply.fan_k * supply_w_k;
        // The room can need no heat, but an installed supply heater still runs to its target.
        let need_w = loss_w - gain_w - supply_w_k * (supply.recovered_k - supply.cooling_k);
        let coil_w = supply_w_k * supply.heating_k;
        heating_w += need_w.max(coil_w) + lost_from_layers_w(whole, index, need_w - coil_w);
        let moisture_kept = unit
            .filter(|unit| unit.heat_recovery.is_some())
            .map_or(0.0, |unit| unit.moisture_recovery);
        let dry_l_s = flow.supply_l_s * (1.0 - supply.recirculated_share) * (1.0 - moisture_kept)
            + drawn_in_l_s
            + leakage_l_s(whole, zone);
        heating_w += evaporation_w(zone, indoor_c, dry_l_s, design_c);
        water_w += use_.hot_water_kwh_m2 * zone.floor_area_m2 * 1000.0 / HOURS_PER_YEAR;
    }

    let mut left_w = water_w + heating_w;
    let mut electricity_w = 0.0;
    let sources = Sources {
        outdoor_c: design_c,
        exhaust: ExhaustAir::mix(exhaust.into_iter()),
        brine_c,
    };
    let supply_c = supply_temperature_c(plant, design_c, design_c);
    let delivered = run_heat_pumps(
        &plant.heat_pumps,
        &sources,
        (water_w, plant.hot_water_c),
        (heating_w, supply_c),
    );
    left_w -= delivered.hot_water_w + delivered.heating_w;
    electricity_w += delivered.electricity_w;
    if plant.boiler.carrier == EnergyCarrier::Electricity {
        electricity_w += left_w.max(0.0) / plant.boiler.efficiency;
    }
    electricity_w
}

/// Compares the building with the rules, at the design winter of its municipality.
pub fn check(
    project: &Project,
    climate: &Climate,
    level: impl Into<Option<Level>>,
) -> Result<Compliance, ComplianceError> {
    let municipality = &project.site.municipality;
    let winter = DesignWinter::of(municipality)
        .ok_or_else(|| ComplianceError::UnknownMunicipality(municipality.clone()))?;
    check_in_winter(project, climate, &winter, level)
}

/// As `check`, in another winter than that of the municipality.
pub fn check_in_winter(
    project: &Project,
    climate: &Climate,
    winter: &DesignWinter,
    level: impl Into<Option<Level>>,
) -> Result<Compliance, ComplianceError> {
    let project = &resolved(project)?;
    let level = crate::validate::for_compliance(project, level.into())?;
    let factor = geographic_factor(&project.site.municipality)
        .ok_or_else(|| ComplianceError::UnknownMunicipality(project.site.municipality.clone()))?;
    if !climate.is_in_sweden() {
        return Err(ComplianceError::ForeignClimate);
    }
    if let Some(year) = climate.actual_year {
        return Err(ComplianceError::ActualYear(year));
    }

    // The envelope is judged as a whole, but energy and power without the zones left out.
    let whole = with_typical_use(project);
    let typical_project = counted(&whole);
    let mut simulation = simulate(&whole, climate)?;
    simulation.keep(whole.zones.iter().map(is_counted));
    let typical = add_up(&typical_project, climate, simulation);
    let coldest_brine_c = typical.coldest_brine_c();
    let area_m2 = typical_project.floor_area_m2();
    let weighted_energy: f64 = typical
        .bought
        .building
        .iter()
        .map(|(carrier, energy)| energy * weighting_factor(*carrier))
        .sum();

    let envelope = Envelope::of(project, &project.zones);
    let on_the_coldest_day = with_running_fans(&whole);
    let loss_w_k = envelope.loss_w_k + air_loss_w_k(&on_the_coldest_day);
    let time_constant_h = effective_capacity_wh_k(project) / loss_w_k;
    let design_temperature_c = winter.temperature_c(time_constant_h);
    // Chapter 2 is for new buildings. When an existing one is altered, the limits for the
    // envelope and the power concern the altered part (chapter 3, section 1).
    let when_new = |limit: f64| (level != Level::Existing).then_some(limit);
    let storeys = project
        .zones
        .iter()
        .filter(|z| z.category == Category::SmallHouse)
        .map(|z| z.storeys)
        .max()
        .unwrap_or(1);

    Ok(Compliance {
        level,
        energy_performance: match missing_cooling(&typical_project, &typical) {
            Some(missing) => Err(missing),
            None => Ok(Requirement {
                value: weighted_energy / area_m2,
                limit: Some(weighted(&typical_project, |z| {
                    energy_limit(level, z.category, area_m2, factor)
                })),
            }),
        },
        mean_u: Requirement {
            value: envelope.mean_u_w_m2k(),
            limit: when_new(weighted(project, |z| mean_u_limit(z.category, storeys))),
        },
        electric_power: Requirement {
            value: electric_power_w(
                &on_the_coldest_day,
                &typical_project,
                design_temperature_c,
                coldest_brine_c,
            ) / area_m2,
            limit: when_new(weighted(&typical_project, |z| {
                power_limit(z.category, area_m2, factor)
            })),
        },
        fossil_free: project.plant.boiler.carrier != EnergyCarrier::FossilFuel,
        geographic_factor: factor,
        time_constant_h,
        design_temperature_c,
        design_place: winter.place,
        typical,
    })
}

/// A passively cooled building may already keep the temperature. Otherwise an engineer must
/// supply an estimate of the cooling service, not an arbitrary carrier or COP.
fn missing_cooling(typical: &Project, results: &Results) -> Option<CoolingEstimate> {
    if typical.plant.cooling.is_some() {
        return None;
    }
    let zones = typical.zones.iter().zip(&results.simulation.zones);
    zones
        .filter_map(|(zone, year)| {
            let limit_c = typical_use(zone.category)?.cool_to_c?;
            let too_warm = |h: &&ZoneHour| h.indoor_c > limit_c + SETPOINT_EPSILON_K;
            Some(CoolingEstimate {
                zone: zone.name.clone(),
                limit_c,
                hours: year.iter().filter(too_warm).count(),
            })
        })
        .find(|estimate| estimate.hours > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::example_house;

    fn climate() -> Climate {
        Climate::from_library("goteborg").unwrap()
    }

    #[test]
    fn has_a_factor_for_every_swedish_municipality() {
        assert_eq!(municipalities().count(), 290);
        assert_eq!(geographic_factor("Göteborg"), Some(0.9));
        assert_eq!(geographic_factor("Kiruna"), Some(1.8));
        assert_eq!(geographic_factor("goteborg"), None);
    }

    #[test]
    fn limits_follow_the_tables() {
        let new = |category, area| energy_limit(Level::NewNearlyZeroEnergy, category, area, 1.0);
        assert_eq!(new(Category::SmallHouse, 89.9), 100.0);
        assert_eq!(new(Category::SmallHouse, 90.0), 95.0);
        assert_eq!(new(Category::SmallHouse, 130.0), 90.0);
        assert_eq!(new(Category::Apartments, 1000.0), 75.0);
        assert_eq!(
            energy_limit(Level::NewZeroEmission, Category::Office, 1.0, 2.0),
            109.0
        );
        assert_eq!(
            energy_limit(Level::Existing, Category::Other, 1.0, 1.0),
            77.0
        );
        assert_eq!(power_limit(Category::SmallHouse, 65.0, 1.0), 47.0);
        assert_eq!(power_limit(Category::SmallHouse, 200.0, 1.0), 29.0);
        assert_eq!(mean_u_limit(Category::SmallHouse, 1), 0.30);
        assert_eq!(mean_u_limit(Category::SmallHouse, 2), 0.40);
        assert_eq!(mean_u_limit(Category::Office, 1), 0.50);
    }

    #[test]
    fn a_mixed_building_gets_a_limit_in_proportion_to_its_areas() {
        let mut project = example_house();
        let mut office = project.zones[0].clone();
        office.category = Category::Office;
        office.floor_area_m2 = project.zones[0].floor_area_m2 * 3.0;
        project.zones.push(office);
        assert_eq!(weighted(&project, |z| mean_u_limit(z.category, 2)), 0.475);
    }

    #[test]
    fn typical_use_replaces_the_projects_own() {
        let mut project = example_house();
        project.operating_cases[0].heat_to_c = 23.0;
        project.operating_cases[0].hot_water_w_m2 = 50.0;
        let typical = with_typical_use(&project);
        let case = typical
            .operating_case(typical.zones[0].operating_case)
            .unwrap();
        assert_eq!((case.heat_to_c, case.cool_to_c), (21.0, None));
        assert!((case.hot_water_w_m2 * 8.76 - 20.0).abs() < 1e-9);
        let flow = typical.zones[0]
            .supply_air_l_s
            .max(typical.zones[0].exhaust_air_l_s);
        assert!((flow / typical.zones[0].floor_area_m2 - 0.35).abs() < 1e-9);
    }

    #[test]
    fn own_use_does_not_change_the_result() {
        let project = example_house();
        let mut wasteful = project.clone();
        // Different from typical use but still below the 24 °C airing threshold.
        wasteful.operating_cases[0].heat_to_c = 23.0;
        wasteful.operating_cases[0].hot_water_w_m2 = 9.0;
        let value = |p: &Project| {
            let rules = check(p, &climate(), Level::NewNearlyZeroEnergy).unwrap();
            rules.energy_performance.unwrap().value
        };
        assert!((value(&project) - value(&wasteful)).abs() < 1e-9);
    }

    #[test]
    fn fossil_fuel_on_site_is_never_allowed() {
        let mut project = example_house();
        project.plant.boiler.carrier = EnergyCarrier::FossilFuel;
        assert!(
            !check(&project, &climate(), Level::Existing)
                .unwrap()
                .fossil_free
        );
    }

    #[test]
    fn says_what_is_missing_instead_of_guessing() {
        let mut project = example_house();
        let foreign = Climate {
            latitude_deg: 39.8,
            longitude_deg: -104.7,
            ..climate()
        };
        assert!(matches!(
            check(&project, &foreign, Level::Existing),
            Err(ComplianceError::ForeignClimate)
        ));
        let last_year = Climate {
            actual_year: Some(2025),
            ..climate()
        };
        assert!(matches!(
            check(&project, &last_year, Level::Existing),
            Err(ComplianceError::ActualYear(2025))
        ));
        project.site.municipality = "Atlantis".to_owned();
        assert!(matches!(
            check(&project, &climate(), Level::Existing),
            Err(ComplianceError::UnknownMunicipality(name)) if name == "Atlantis"
        ));
    }

    #[test]
    fn without_a_heat_pump_all_electric_heat_counts_as_power() {
        let mut project = example_house();
        let with_pump = check(&project, &climate(), Level::Existing)
            .unwrap()
            .electric_power
            .value;
        project.plant.heat_pumps.clear();
        project.plant.boiler.carrier = EnergyCarrier::Electricity;
        let direct = check(&project, &climate(), Level::Existing)
            .unwrap()
            .electric_power
            .value;
        project.plant.boiler.carrier = EnergyCarrier::DistrictHeating;
        let district = check(&project, &climate(), Level::Existing)
            .unwrap()
            .electric_power
            .value;
        assert!(direct > 1.5 * with_pump, "{direct} {with_pump}");
        assert_eq!(district, 0.0);
    }
}
