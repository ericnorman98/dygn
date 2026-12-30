//! The building's heat balance, hour by hour.
//!
//! In every hour a zone has two temperatures: that of the air, which the thermostat holds, and the
//! mean of the surfaces that radiate to each other (as in SS-EN ISO 52016-1). Everything answers
//! linearly to them, so both and the heating or cooling are solved exactly. Zones that border on
//! each other are solved in turn until none of them moves any more.

use thiserror::Error;

use crate::airflow::{Leaking, Opening, air_density_kg_m3, leakage};
use crate::climate::{Climate, Reading, Weather};
use crate::conduction::{
    Partition, Response, Slab, Surroundings, Wall, cut_in_middle, outward_share,
};
use crate::details::Unsolved;
use crate::ground::{GroundFloor, YearlySwing};
use crate::model::{
    AirHandlingUnit, Construction, Exposure, OperatingCase, Part, Project, Shading, ThermalBridge,
    Window, WindowType, Zone,
};
use crate::moist_air::{EVAPORATION_J_KG, at_relative_humidity_kg_kg, saturated_kg_kg};
use crate::moisture::{self, Led, Room, Stream, UnitAir, unit_air};
use crate::shade::Outlook;
use crate::solar::{Irradiance, Orientation, SunPosition};
use crate::validate::{self, Finding};
use crate::{HOURS_PER_YEAR, SECONDS_PER_HOUR};

pub(crate) const AIR_HEAT_J_KGK: f64 = 1006.0;
/// Fan flows are stated for air at this temperature, whatever the weather.
pub(crate) const FAN_AIR_C: f64 = 20.0;
/// Air and furniture, per square metre of floor (SS-EN ISO 52016-1).
const FURNITURE_J_M2K: f64 = 10_000.0;
const OUTER_SURFACE_M2K_W: f64 = 0.04;
/// A surface that no heat passes, such as the middle of a wall between two rooms.
const ADIABATIC_M2K_W: f64 = 1e12;
/// Radiation between the surfaces of a room (SS-EN ISO 52016-1).
const RADIATIVE_W_M2K: f64 = 5.13;
/// Heat radiated to a sky that is colder than the air (SS-EN ISO 52016-1).
const SKY_RADIATION_W_M2: f64 = 4.14 * 11.0;
/// Share of the sun and the internal gains that reaches surfaces before the air.
const SOLAR_TO_SURFACES: f64 = 0.9;
const GAINS_TO_SURFACES: f64 = 0.5;
/// Share of the light that ordinary walls, floors and furniture throw back into the room.
const INNER_REFLECTANCE: f64 = 0.4;
/// Diffuse light passes glass from all angles; the mean of `angle_factor` over the sky.
const DIFFUSE_ANGLE_FACTOR: f64 = 0.86;
/// Above the heating temperature by this much, heat recovery is bypassed.
const BYPASS_ABOVE_K: f64 = 2.0;
/// The building starts from the last weeks of the year, so that its mass has settled.
const WARM_UP_HOURS: usize = 60 * 24;

/// Neighbouring zones are solved in turn until no temperature moves more than this.
const SETTLED_K: f64 = 1e-7;
const MAX_PASSES: usize = 10_000;
/// The fans are controlled to within this share of their range.
const SETTLED_OPENING: f64 = 0.005;
/// Windows that open in one zone can close those of the next, and a heated floor can turn down the
/// one below. After this many turns they stay as they are. Zones that share ten times as much air
/// as an open door lets through need some hundreds.
const PASSES_WITH_MOVING_CONTROLS: usize = 1000;

/// The most that open windows change the air. An assumption, for windows on more than one side.
const AIRING_PER_HOUR: f64 = 4.0;

#[derive(Debug, Error)]
pub enum SimulationError {
    #[error("the project has {} problems", .0.len())]
    InvalidProject(Vec<Finding>),
    #[error("the climate has {0} hours, a year has {HOURS_PER_YEAR}")]
    IncompleteClimate(usize),
    #[error("invalid climate: {0}")]
    InvalidClimate(&'static str),
    #[error("weather at hour {hour}: {reading:?} is missing or impossible")]
    InvalidWeather { hour: usize, reading: Reading },
    /// The project has cooling that can condense water, or humidifiers.
    #[error("the climate doesn't tell how humid the air is")]
    UnknownHumidity,
    #[error("the detail {0:?} can't be solved: {1:?}")]
    Unsolved(String, Unsolved),
    /// Without it, the heat through a whole building part would count as a thermal bridge.
    #[error("the detail {0:?} has a building part that isn't deducted")]
    MissingDeduction(String),
}

/// One zone during one hour. Every power is a mean over the hour, in watts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ZoneHour {
    /// Air temperature.
    pub indoor_c: f64,
    /// What a person feels: the mean of the air and the surfaces.
    pub operative_c: f64,
    pub transmission_w: f64,
    pub window_transmission_w: f64,
    pub ground_w: f64,
    pub infiltration_w: f64,
    /// Through windows that are opened when it gets warm.
    pub airing_w: f64,
    /// What the ventilation air, and air from other zones, takes with it before any heat recovery.
    pub ventilation_w: f64,
    pub recovered_w: f64,
    pub solar_w: f64,
    pub people_w: f64,
    pub activity_electricity_w: f64,
    pub building_electricity_w: f64,
    pub circulation_gain_w: f64,
    pub supply_fan_heat_w: f64,
    /// From the zone's own heater, such as radiators.
    pub heating_w: f64,
    /// From pipes or cables inside floors, walls and ceilings, with what they lose outwards.
    pub layer_heating_w: f64,
    pub cooling_w: f64,
    pub coil_heating_w: f64,
    pub coil_cooling_w: f64,
    /// Through walls and floors to other zones. Adds up to zero for the building.
    pub to_zones_w: f64,
    /// Heat that went into the air and the building's mass.
    pub stored_w: f64,
    pub hot_water_w: f64,
    pub fan_electricity_w: f64,
    pub exhaust_air_l_s: f64,
    /// Temperature of the exhaust air after the heat recovery.
    pub exhaust_leaves_c: f64,
    pub infiltration_l_s: f64,
    /// Of the indoor air, from 0 to 1. `None` when the climate doesn't tell.
    pub relative_humidity: Option<f64>,
    /// Heat given off by vapour that turned to water in the cooling.
    pub condensed_w: f64,
    /// Heat that evaporated the water of the humidifier, from electricity or the heating system.
    pub steam_w: f64,
    pub evaporated_w: f64,
    /// Vapour in the exhaust air after the heat recovery.
    pub exhaust_vapour_kg_kg: Option<f64>,
}

impl ZoneHour {
    /// What the heating system has to deliver to the zone.
    pub fn heat_need_w(&self) -> f64 {
        self.heating_w + self.layer_heating_w + self.coil_heating_w + self.evaporated_w
    }

    /// What the cooling system has to take away, condensation included.
    pub fn cooling_need_w(&self) -> f64 {
        self.cooling_w + self.coil_cooling_w + self.condensed_w
    }
}

/// Ignore floating-point roundoff around the thermostat setpoint.
pub(crate) const SETPOINT_EPSILON_K: f64 = 1e-6;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UnmetHours {
    pub heating: usize,
    pub cooling: usize,
}

#[derive(Clone, Debug)]
pub struct Simulation {
    /// For each zone, every hour of the year.
    pub zones: Vec<Vec<ZoneHour>>,
    /// Hours outside the active air-temperature setpoint, in the same order as `zones`.
    pub unmet_hours: Vec<UnmetHours>,
}

impl Simulation {
    /// Leaves out the zones that `wanted` is false for, in the order of the zones.
    pub(crate) fn keep(&mut self, wanted: impl Iterator<Item = bool> + Clone) {
        let mut zones = wanted.clone();
        self.zones.retain(|_| zones.next().unwrap_or(false));
        let mut hours = wanted;
        self.unmet_hours.retain(|_| hours.next().unwrap_or(false));
    }
}

enum Outside {
    Air {
        orientation: Orientation,
        absorptance: f64,
    },
    Ground(GroundFloor),
    Unheated {
        reduction: f64,
    },
    Nothing,
}

struct Surface {
    wall: Wall,
    air_share: f64,
    area_m2: f64,
    outside: Outside,
    extra_w_k: f64,
}

/// A wall or floor between two zones.
struct Between {
    wall: Partition,
    area_m2: f64,
    extra_w_k: f64,
    /// The zone that the slabs are built towards, which controls any heating in them, and the one
    /// behind it.
    inner: usize,
    outer: usize,
}

struct Glazing<'a> {
    window: &'a Window,
    outlook: Outlook<'a>,
    kind: &'a WindowType,
}

struct ZoneState<'a> {
    zone: &'a Zone,
    surfaces: Vec<Surface>,
    glazing: Vec<Glazing<'a>>,
    openings: Vec<Opening>,
    bridges_w_k: f64,
    capacity_w_k: f64,
    surface_area_m2: f64,
    /// Share of the sun let in that stays in the zone.
    sun_kept: f64,
    circulation_gain_w: f64,
    unit: Option<&'a AirHandlingUnit>,
    indoor_c: f64,
    radiant_c: f64,
}

/// What an hour does to a zone, whatever temperature the zone gets.
struct Prepared {
    envelope: Envelope,
    windows_w_k: f64,
    window_sky_w: f64,
    solar_w: f64,
    people_w: f64,
    activity_electricity_w: f64,
    building_electricity_w: f64,
    /// The sun and the internal gains that go straight to the air.
    to_air_w: f64,
    absorbed_inside_w_m2: f64,
    /// Of each surface.
    faces: Vec<Face>,
}

/// How a whole surface answers to the zone during an hour, as in `Response`.
#[derive(Clone, Copy)]
struct Face {
    conductance_w_k: f64,
    offset_w: f64,
    /// Reaches the zone within the hour when the heating inside the part is fully on.
    heat_w: f64,
}

impl Face {
    fn whole(response: Response, area_m2: f64) -> Self {
        Self {
            conductance_w_k: response.conductance_w_m2k * area_m2,
            offset_w: response.offset_w_m2 * area_m2,
            heat_w: response.heat_w_m2 * area_m2,
        }
    }
}

/// What a zone gets from the zones it borders on, at the temperatures they have so far.
#[derive(Clone, Copy, Default)]
struct FromNeighbours {
    /// Through the walls they have in common, from the heating inside those too.
    conducted_w: f64,
    air_w_k: f64,
    /// The heat of that air, counted from 0 °C.
    air_w: f64,
}

#[derive(Clone, Copy)]
struct Solved {
    indoor_c: f64,
    radiant_c: f64,
    heating_w: f64,
    cooling_w: f64,
    controls: Controls,
}

/// What a zone adjusts to keep its temperature, besides its heater and cooler.
#[derive(Clone, Copy, Default)]
struct Controls {
    /// How far the windows are open.
    airing_w_k: f64,
    /// How far the heating inside floors, walls and ceilings is turned up, from 0 to 1.
    layer_heat_share: f64,
}

impl Solved {
    fn felt_by(&self, air_share: f64) -> f64 {
        air_share * self.indoor_c + (1.0 - air_share) * self.radiant_c
    }
}

/// The air that enters a zone during an hour.
struct ZoneAir {
    flow: ZoneFlow,
    supply: SupplyAir,
    /// From outdoors, through leaks and valves.
    leaking_l_s: f64,
    /// From zones that are supplied with more than is extracted.
    from_zones_l_s: f64,
    from_zones_c: f64,
    /// What the zone gives to others, negative when it takes from them.
    left_over_l_s: f64,
}

/// What every zone shares during an hour.
struct Hour<'a> {
    weather: &'a Weather,
    sun: SunPosition,
    ground_reflectance: f64,
    wind_speed_m_s: f64,
    swing: &'a YearlySwing,
    hour_of_year: usize,
}

/// Collects everything that exchanges heat with both the air and the surfaces of a zone.
#[derive(Clone, Copy, Default)]
struct Envelope {
    air_w_k: f64,
    radiant_w_k: f64,
    across_w_k: f64,
    air_w: f64,
    radiant_w: f64,
    /// From the heating inside the parts when it is fully on.
    heat_to_air_w: f64,
    heat_to_radiant_w: f64,
}

/// The envelope as seen from the air alone, with the radiant temperature solved out.
struct SeenFromAir {
    conductance_w_k: f64,
    offset_w: f64,
    radiant_base_c: f64,
    radiant_per_degree: f64,
    /// What the heating inside the parts gives the air when it is fully on, and what it adds to the
    /// radiant temperature.
    layer_heat_w: f64,
    layer_heat_k: f64,
}

impl Envelope {
    fn add_face(&mut self, air_share: f64, face: &Face, area_m2: f64) {
        self.add(air_share, face.conductance_w_k, face.offset_w);
        self.heat_to_air_w += air_share * face.heat_w;
        self.heat_to_radiant_w += (1.0 - air_share) * face.heat_w;
        self.add_surface(air_share, area_m2);
    }

    /// Heat leaving the zone = `conductance * (mix of air and radiant temperature) + offset`.
    fn add(&mut self, air_share: f64, conductance_w_k: f64, offset_w: f64) {
        let radiant_share = 1.0 - air_share;
        self.air_w_k += air_share * air_share * conductance_w_k;
        self.radiant_w_k += radiant_share * radiant_share * conductance_w_k;
        self.across_w_k += air_share * radiant_share * conductance_w_k;
        self.air_w += air_share * offset_w;
        self.radiant_w += radiant_share * offset_w;
    }

    /// The surface also carries heat between the air and the other surfaces.
    fn add_surface(&mut self, air_share: f64, area_m2: f64) {
        let exchange = air_share * RADIATIVE_W_M2K * area_m2;
        self.air_w_k += exchange;
        self.radiant_w_k += exchange;
        self.across_w_k -= exchange;
    }

    fn seen_from_air(&self) -> SeenFromAir {
        if self.radiant_w_k <= 0.0 {
            return SeenFromAir {
                conductance_w_k: self.air_w_k,
                offset_w: self.air_w,
                radiant_base_c: 0.0,
                radiant_per_degree: 1.0,
                layer_heat_w: self.heat_to_air_w,
                layer_heat_k: 0.0,
            };
        }
        let radiant_per_degree = -self.across_w_k / self.radiant_w_k;
        let radiant_base_c = -self.radiant_w / self.radiant_w_k;
        let layer_heat_k = self.heat_to_radiant_w / self.radiant_w_k;
        SeenFromAir {
            conductance_w_k: self.air_w_k + self.across_w_k * radiant_per_degree,
            offset_w: self.air_w + self.across_w_k * radiant_base_c,
            radiant_base_c,
            radiant_per_degree,
            layer_heat_w: self.heat_to_air_w - self.across_w_k * layer_heat_k,
            layer_heat_k,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SupplyAir {
    pub(crate) temperature_c: f64,
    pub(crate) recovered_k: f64,
    pub(crate) fan_k: f64,
    pub(crate) heating_k: f64,
    pub(crate) cooling_k: f64,
    pub(crate) exhaust_leaves_c: f64,
    /// The part of the supply air that comes from the rooms, and its temperature.
    pub(crate) recirculated_share: f64,
    pub(crate) extract_c: f64,
    /// The part of the extracted air that leaves the building.
    pub(crate) leaving_share: f64,
}

impl SupplyAir {
    /// Without a unit, air comes straight from outdoors and leaves as it is indoors.
    pub(crate) fn without_unit(outdoor_c: f64, indoor_c: f64) -> Self {
        Self {
            temperature_c: outdoor_c,
            recovered_k: 0.0,
            fan_k: 0.0,
            heating_k: 0.0,
            cooling_k: 0.0,
            exhaust_leaves_c: indoor_c,
            recirculated_share: 0.0,
            extract_c: indoor_c,
            leaving_share: 1.0,
        }
    }

    /// Heat that the supply air carries out of a zone, before any heat recovery. Air from the rooms
    /// only carries what the zone differs from the others.
    pub(crate) fn carried_w(&self, supply_w_k: f64, indoor_c: f64, outdoor_c: f64) -> f64 {
        supply_w_k
            * ((1.0 - self.recirculated_share) * (indoor_c - outdoor_c)
                + self.recirculated_share * (indoor_c - self.extract_c))
    }
}

/// Zones that get more air than leaves them pass it on to those that get less.
pub(crate) struct PassedOn {
    /// The part of what a zone lacks that comes from other zones.
    share: f64,
    pub(crate) temperature_c: f64,
}

impl PassedOn {
    /// Each zone's surplus of air, negative when it lacks air, and its temperature.
    pub(crate) fn between(zones: &[(f64, f64)]) -> Self {
        let given: f64 = zones.iter().map(|(surplus, _)| surplus.max(0.0)).sum();
        let lacking: f64 = zones.iter().map(|(surplus, _)| (-surplus).max(0.0)).sum();
        if given <= 0.0 || lacking <= 0.0 {
            return Self {
                share: 0.0,
                temperature_c: 0.0,
            };
        }
        let heat: f64 = zones
            .iter()
            .map(|(s, indoor_c)| s.max(0.0) * indoor_c)
            .sum();
        Self {
            share: (given / lacking).min(1.0),
            temperature_c: heat / given,
        }
    }

    pub(crate) fn to(&self, surplus: f64) -> f64 {
        (-surplus).max(0.0) * self.share
    }
}

/// Air that the project leads from one zone to another. The zones are places in `Project::zones`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Transfer {
    pub(crate) from: usize,
    pub(crate) to: usize,
    pub(crate) flow_l_s: f64,
}

impl Transfer {
    pub(crate) fn all(project: &Project) -> Vec<Self> {
        let zones = project.zones.iter().enumerate();
        zones
            .flat_map(|(to, zone)| {
                zone.air_from.iter().filter_map(move |air| {
                    Some(Self {
                        from: project.zone_index(air.zone)?,
                        to,
                        flow_l_s: air.flow_l_s,
                    })
                })
            })
            .collect()
    }

    /// What a zone gets less what it gives away.
    pub(crate) fn net_l_s(transfers: &[Self], zone: usize) -> f64 {
        let flows = transfers
            .iter()
            .map(|t| match (t.to == zone, t.from == zone) {
                (true, false) => t.flow_l_s,
                (false, true) => -t.flow_l_s,
                _ => 0.0,
            });
        flows.sum()
    }
}

/// What a zone sends through its air handling unit.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ZoneFlow {
    pub(crate) supply_l_s: f64,
    pub(crate) exhaust_l_s: f64,
    pub(crate) indoor_c: f64,
    pub(crate) heat_to_c: f64,
    pub(crate) cooled: bool,
}

/// The part of the supply air that is taken from the rooms. Air that is cooler outdoors than
/// indoors is let in when the mixture would be warmer than wanted, up to nothing but outdoor air.
fn recirculated_share(
    unit: &AirHandlingUnit,
    extracted_per_supplied: f64,
    outdoor_c: f64,
    exhaust_c: f64,
    wanted_c: Option<f64>,
) -> f64 {
    let most = unit.recirculated_share.min(extracted_per_supplied);
    match wanted_c {
        Some(wanted_c) if exhaust_c > outdoor_c && !unit.holds_outdoor_air => {
            most.min(((wanted_c - outdoor_c) / (exhaust_c - outdoor_c)).max(0.0))
        }
        _ => most,
    }
}

/// The air that a unit supplies to all its zones. The exchanger sees their exhaust air mixed, so
/// a unit can supply some rooms and extract from others.
///
/// Shared by the hourly calculation and the winter design point. The heat pump can only draw
/// from the exhaust left by this same exchanger.
pub(crate) fn supply_air(
    unit: &AirHandlingUnit,
    zones: &[ZoneFlow],
    outdoor_c: f64,
    air_heat_j_m3k: f64,
) -> SupplyAir {
    let supply_l_s: f64 = zones.iter().map(|z| z.supply_l_s).sum();
    let exhaust_l_s: f64 = zones.iter().map(|z| z.exhaust_l_s).sum();
    let mixed = |value: fn(&ZoneFlow) -> f64| {
        if exhaust_l_s > 0.0 {
            zones.iter().map(|z| value(z) * z.exhaust_l_s).sum::<f64>() / exhaust_l_s
        } else {
            outdoor_c
        }
    };
    let exhaust_c = mixed(|z| z.indoor_c);
    let mut result = SupplyAir::without_unit(outdoor_c, exhaust_c);
    if supply_l_s <= 0.0 {
        return result;
    }
    result.fan_k = unit.supply_fan_kw_per_m3_s * 1000.0 / air_heat_j_m3k;
    let warm_indoors = exhaust_c > mixed(|z| z.heat_to_c) + BYPASS_ABOVE_K;
    // Without a heating coil, nothing heats the air past where the cooling coil would start.
    let wanted_c = match (unit.heat_supply_to_c, unit.cool_supply_to_c) {
        (None, _) if warm_indoors => Some(f64::NEG_INFINITY),
        (Some(target), _) | (None, Some(target)) => Some(target - result.fan_k),
        (None, None) => None,
    };
    let share = recirculated_share(
        unit,
        exhaust_l_s / supply_l_s,
        outdoor_c,
        exhaust_c,
        wanted_c,
    );
    let outdoor_l_s = supply_l_s * (1.0 - share);
    let leaving_l_s = exhaust_l_s - supply_l_s * share;
    result.recirculated_share = share;
    if exhaust_l_s > 0.0 {
        result.leaving_share = leaving_l_s / exhaust_l_s;
    }
    let before_recovery_c = outdoor_c + share * (exhaust_c - outdoor_c);
    let exchanging_l_s = leaving_l_s.min(outdoor_l_s);
    if let Some(efficiency) = unit.heat_recovery.filter(|_| exchanging_l_s > 0.0) {
        // Everything here is per litre of supply air, of which the exchanger may only see a part.
        let mut recovered = efficiency * exchanging_l_s / supply_l_s * (exhaust_c - outdoor_c);
        if recovered > 0.0 {
            if let Some(wanted_c) = wanted_c {
                recovered = recovered.min((wanted_c - before_recovery_c).max(0.0));
            }
            let coldest_drop = (exhaust_c - unit.coldest_exhaust_c).max(0.0);
            recovered = recovered.min(coldest_drop * leaving_l_s / supply_l_s);
        } else if !zones.iter().any(|z| z.cooled) {
            // Cold recovery is only of use where a zone is cooled.
            recovered = 0.0;
        }
        result.recovered_k = recovered;
        result.exhaust_leaves_c = exhaust_c - recovered * supply_l_s / leaving_l_s;
    }
    let before_coils = before_recovery_c + result.fan_k + result.recovered_k;
    result.heating_k = unit
        .heat_supply_to_c
        .map_or(0.0, |t| (t - before_coils).max(0.0));
    result.cooling_k = unit
        .cool_supply_to_c
        .map_or(0.0, |t| (before_coils - t).max(0.0));
    result.temperature_c = before_coils + result.heating_k - result.cooling_k;
    result
}

pub const fn inner_surface_m2k_w(tilt_deg: f64) -> f64 {
    if tilt_deg < 60.0 {
        0.10
    } else if tilt_deg <= 120.0 {
        0.13
    } else {
        0.17
    }
}

/// Share of a surface's heat exchange that goes to the air, the rest being radiation.
fn air_share(inner_surface_m2k_w: f64) -> f64 {
    1.0 - RADIATIVE_W_M2K * inner_surface_m2k_w
}

/// Share of the heat gain left when the sun strikes glass at an angle. The exponent fits windows
/// with two or three panes: about 0.8 is left at 60 degrees.
fn angle_factor(cos_incidence: f64) -> f64 {
    let half_angle = cos_incidence.clamp(0.0, 1.0).acos() / 2.0;
    1.0 - half_angle.tan().powi(3)
}

/// Share of the sun let in that is reflected around the room until it leaves through the glass.
/// `glass_share` is the part of the room's surfaces that light passes, 1 being an open box.
fn reflected_out(glass_share: f64) -> f64 {
    INNER_REFLECTANCE * glass_share / (1.0 - INNER_REFLECTANCE * (1.0 - glass_share))
}

fn sky_share(tilt_deg: f64) -> f64 {
    f64::midpoint(1.0, tilt_deg.to_radians().cos())
}

/// Heat capacity flow of an air stream, W/K.
fn air_w_k(flow_l_s: f64, temperature_c: f64) -> f64 {
    flow_l_s / 1000.0 * air_density_kg_m3(temperature_c) * AIR_HEAT_J_KGK
}

/// Cuts a part in the middle, so that each half answers to the room it faces.
fn halves(slabs: &[Slab]) -> [Vec<Slab>; 2] {
    let [mut first, second] = cut_in_middle(slabs);
    // Walls are built towards the room, so the half that faces outwards is turned round.
    first.reverse();
    [first, second]
}

/// The surface resistance on both sides of a wall between two zones. The project doesn't tell which
/// way it faces.
pub(crate) const PARTITION_M2K_W: f64 = inner_surface_m2k_w(90.0);

/// Whether most of the heat released inside a part between two zones comes out in the zone behind
/// it, as from a heated floor that is entered in the storey below.
fn heats_outwards(construction: &Construction) -> bool {
    outward_share(&construction.slabs(), PARTITION_M2K_W, PARTITION_M2K_W) > 0.5
}

/// The place of the zone that controls the heating inside a part, since most of it comes out there.
pub(crate) fn heated_from(project: &Project, owner: usize, part: &Part) -> usize {
    let Exposure::Zone { id } = part.exposure else {
        return owner;
    };
    let turned = project
        .construction(part.construction)
        .is_some_and(heats_outwards);
    let behind = project.zone_index(id).filter(|_| turned);
    behind.unwrap_or(owner)
}

/// The walls and floors between zones, which belong to both of them.
fn between_zones(project: &Project, start_c: f64) -> Vec<Between> {
    let zones = project.zones.iter().enumerate();
    zones
        .flat_map(|(inner, zone)| {
            zone.parts.iter().filter_map(move |part| {
                let Exposure::Zone { id } = part.exposure else {
                    return None;
                };
                let construction = project.construction(part.construction)?;
                let mut slabs = construction.slabs();
                let mut sides = [inner, project.zone_index(id)?];
                if heats_outwards(construction) {
                    slabs.reverse();
                    sides.reverse();
                }
                Some(Between {
                    wall: Partition::new(&slabs, PARTITION_M2K_W, start_c)?,
                    area_m2: part.area_m2,
                    extra_w_k: construction.extra_u_w_m2k * part.area_m2,
                    inner: sides[0],
                    outer: sides[1],
                })
            })
        })
        .collect()
}

impl<'a> ZoneState<'a> {
    /// `shared_m2` is the area of the walls and floors that the zone has in common with others.
    fn new(
        project: &'a Project,
        zone: &'a Zone,
        shared_m2: f64,
        circulation_gain_w: f64,
        start_c: f64,
    ) -> Self {
        let mut surfaces = Vec::new();
        let mut openings = Vec::new();
        for part in &zone.parts {
            let Some(construction) = project.construction(part.construction) else {
                continue;
            };
            let slabs = construction.slabs();
            let mut add = |slabs: &[Slab], outer: f64, inner: f64, area_m2, extra_w_k, outside| {
                if let Some(wall) = Wall::new(slabs, outer, inner, start_c) {
                    surfaces.push(Surface {
                        wall,
                        air_share: air_share(inner),
                        area_m2,
                        outside,
                        extra_w_k,
                    });
                }
            };
            let extra_w_k = construction.extra_u_w_m2k * part.area_m2;
            match part.exposure {
                Exposure::Outdoor(orientation) => {
                    let inner = inner_surface_m2k_w(orientation.tilt_deg);
                    let absorptance = construction.solar_absorptance;
                    let outside = Outside::Air {
                        orientation,
                        absorptance,
                    };
                    add(
                        &slabs,
                        OUTER_SURFACE_M2K_W,
                        inner,
                        part.area_m2,
                        extra_w_k,
                        outside,
                    );
                    openings.push(Opening {
                        leakage_50pa_l_s: construction.leakage_50pa_l_sm2 * part.area_m2,
                        height_m: part.height_m,
                        facing_deg: (60.0..=120.0)
                            .contains(&orientation.tilt_deg)
                            .then_some(orientation.azimuth_deg),
                    });
                }
                Exposure::Ground { perimeter_m } => {
                    let inner = inner_surface_m2k_w(180.0);
                    let floor_m2k_w: f64 = slabs.iter().map(Slab::resistance_m2k_w).sum();
                    let conductivity = project.site.ground_conductivity_w_mk;
                    let floor = GroundFloor::new(
                        part.area_m2,
                        perimeter_m,
                        floor_m2k_w,
                        inner + OUTER_SURFACE_M2K_W,
                        conductivity,
                    );
                    // Half a metre of soil stores heat; a massless resistance makes up the rest.
                    let soil = Slab {
                        thickness_m: 0.5,
                        conductivity_w_mk: conductivity,
                        density_kg_m3: 1800.0,
                        specific_heat_j_kgk: 1100.0,
                        full_heat_w_m2: 0.0,
                    };
                    let rest = 1.0 / floor.u_w_m2k - floor_m2k_w - inner - soil.resistance_m2k_w();
                    let with_soil: Vec<Slab> = std::iter::once(soil).chain(slabs).collect();
                    let outside = Outside::Ground(floor);
                    add(
                        &with_soil,
                        rest.max(1e-3),
                        inner,
                        part.area_m2,
                        extra_w_k,
                        outside,
                    );
                }
                Exposure::Unheated { reduction } => {
                    let inner = inner_surface_m2k_w(90.0);
                    let outside = Outside::Unheated { reduction };
                    add(&slabs, inner, inner, part.area_m2, extra_w_k, outside);
                }
                Exposure::Internal => {
                    for half in halves(&slabs) {
                        let inner = inner_surface_m2k_w(90.0);
                        add(
                            &half,
                            ADIABATIC_M2K_W,
                            inner,
                            part.area_m2,
                            0.0,
                            Outside::Nothing,
                        );
                    }
                }
                // Belongs to two zones, see `between_zones`.
                Exposure::Zone { .. } => {}
            }
        }
        let glazing: Vec<Glazing> = zone
            .windows
            .iter()
            .filter_map(|window| {
                let shade = window.shade.and_then(|id| project.shade(id));
                Some(Glazing {
                    window,
                    outlook: Outlook::new(window.orientation, window.horizon_deg, shade),
                    kind: project.window_type(window.window_type)?,
                })
            })
            .collect();
        openings.extend(glazing.iter().map(|g| Opening {
            leakage_50pa_l_s: g.kind.leakage_50pa_l_sm2 * g.window.area_m2,
            height_m: g.window.height_m,
            facing_deg: Some(g.window.orientation.azimuth_deg),
        }));
        let surface_area_m2 = shared_m2 + surfaces.iter().map(|s| s.area_m2).sum::<f64>();
        let window_area_m2: f64 = glazing.iter().map(|g| g.window.area_m2).sum();
        let passes_light_m2: f64 = glazing
            .iter()
            .map(|g| g.window.area_m2 * g.kind.glazed_share * g.kind.solar_factor)
            .sum::<f64>()
            * DIFFUSE_ANGLE_FACTOR;
        let sun_kept = if window_area_m2 > 0.0 {
            1.0 - reflected_out(passes_light_m2 / (surface_area_m2 + window_area_m2))
        } else {
            1.0
        };
        let air_j_k = zone.air_volume_m3 * air_density_kg_m3(20.0) * AIR_HEAT_J_KGK;
        Self {
            zone,
            bridges_w_k: zone
                .thermal_bridges
                .iter()
                .map(ThermalBridge::loss_w_k)
                .sum(),
            capacity_w_k: (air_j_k + zone.floor_area_m2 * FURNITURE_J_M2K) / SECONDS_PER_HOUR,
            surface_area_m2,
            sun_kept,
            circulation_gain_w,
            unit: zone
                .air_handling_unit
                .and_then(|id| project.air_handling_unit(id)),
            indoor_c: start_c,
            radiant_c: start_c,
            surfaces,
            glazing,
            openings,
        }
    }

    fn shading_share(&self, shading: Option<Shading>, sun: &Irradiance) -> f64 {
        match shading {
            Some(s)
                if sun.total_w_m2() > s.above_irradiance_w_m2
                    && self.indoor_c > s.above_indoor_c =>
            {
                s.transmitted_share
            }
            _ => 1.0,
        }
    }

    fn prepare(&mut self, case: &OperatingCase, hour: &Hour) -> Prepared {
        let zone = self.zone;
        let outdoor_c = hour.weather.temperature_c;
        let irradiance = |orientation: Orientation, outlook: &Outlook| {
            hour.sun
                .irradiance(hour.weather, orientation, hour.ground_reflectance, outlook)
        };

        let mut solar_w = 0.0;
        let mut envelope = Envelope::default();
        let upright = air_share(inner_surface_m2k_w(90.0));
        // Conductances straight to the outdoor air, and the heat they lose to the cold sky.
        let mut windows_w_k = 0.0;
        let mut window_sky_w = 0.0;
        for Glazing {
            window,
            outlook,
            kind,
        } in &self.glazing
        {
            let sun = irradiance(window.orientation, outlook);
            let through = sun.beam_w_m2 * angle_factor(sun.cos_incidence)
                + sun.diffuse_w_m2 * DIFFUSE_ANGLE_FACTOR;
            solar_w += through
                * window.area_m2
                * kind.glazed_share
                * kind.solar_factor
                * self.shading_share(kind.shading, &sun)
                * self.sun_kept;
            let conductance = kind.u_w_m2k * window.area_m2;
            windows_w_k += conductance;
            window_sky_w += conductance
                * OUTER_SURFACE_M2K_W
                * SKY_RADIATION_W_M2
                * sky_share(window.orientation.tilt_deg);
            envelope.add_surface(upright, window.area_m2);
        }
        envelope.add(upright, windows_w_k, window_sky_w - windows_w_k * outdoor_c);
        envelope.add(upright, self.bridges_w_k, -self.bridges_w_k * outdoor_c);

        let area_w = |per_m2: f64| per_m2 * zone.floor_area_m2;
        let people_w = area_w(case.people_w_m2);
        let activity_electricity_w = area_w(case.activity_electricity_w_m2);
        let building_electricity_w = area_w(case.building_electricity_w_m2);
        let gains_w =
            people_w + activity_electricity_w + building_electricity_w + self.circulation_gain_w;
        let (to_surfaces_w, absorbed_inside_w_m2) = if self.surface_area_m2 > 0.0 {
            let radiant = solar_w * SOLAR_TO_SURFACES + gains_w * GAINS_TO_SURFACES;
            (radiant, radiant / self.surface_area_m2)
        } else {
            (0.0, 0.0)
        };

        let previous_c = self.indoor_c;
        let mut faces = Vec::with_capacity(self.surfaces.len());
        for surface in &mut self.surfaces {
            let outer_c = match &surface.outside {
                Outside::Air {
                    orientation,
                    absorptance,
                } => {
                    let sun = irradiance(*orientation, &Outlook::OPEN).total_w_m2() * absorptance;
                    let sky = SKY_RADIATION_W_M2 * sky_share(orientation.tilt_deg);
                    outdoor_c + (sun - sky) * OUTER_SURFACE_M2K_W
                }
                Outside::Ground(floor) => floor.temperature_c(hour.swing, hour.hour_of_year),
                Outside::Unheated { reduction } => {
                    previous_c + (outdoor_c - previous_c) * reduction
                }
                Outside::Nothing => 0.0,
            };
            let response = surface.wall.prepare(Surroundings {
                outer_c,
                absorbed_inside_w_m2,
            });
            let mut face = Face::whole(response, surface.area_m2);
            face.conductance_w_k += surface.extra_w_k;
            face.offset_w -= surface.extra_w_k * outer_c;
            envelope.add_face(surface.air_share, &face, surface.area_m2);
            faces.push(face);
        }
        Prepared {
            envelope,
            windows_w_k,
            window_sky_w,
            solar_w,
            people_w,
            activity_electricity_w,
            building_electricity_w,
            to_air_w: solar_w + gains_w - to_surfaces_w,
            absorbed_inside_w_m2,
            faces,
        }
    }

    /// The temperatures of the zone, and the heating or cooling it takes. `held` is how the zone
    /// has its windows and heated layers, when that has already been settled.
    fn solve(
        &self,
        case: &OperatingCase,
        outdoor_c: f64,
        prepared: &Prepared,
        air: &ZoneAir,
        neighbours: FromNeighbours,
        held: Option<Controls>,
    ) -> Solved {
        let zone = self.zone;
        let previous_c = self.indoor_c;
        let supply = &air.supply;
        let leaking_w_k = air_w_k(air.leaking_l_s, outdoor_c);
        let supply_w_k = air_w_k(air.flow.supply_l_s, FAN_AIR_C);
        let from_zones_w_k = air_w_k(air.from_zones_l_s, outdoor_c);

        let mut envelope = prepared.envelope;
        let upright = air_share(inner_surface_m2k_w(90.0));
        envelope.add(upright, 0.0, -neighbours.conducted_w);
        let envelope = envelope.seen_from_air();
        let closed_w_k = self.capacity_w_k
            + envelope.conductance_w_k
            + leaking_w_k
            + supply_w_k
            + from_zones_w_k
            + neighbours.air_w_k;
        let closed_sources_w = self.capacity_w_k * previous_c - envelope.offset_w
            + leaking_w_k * outdoor_c
            + supply_w_k * supply.temperature_c
            + from_zones_w_k * air.from_zones_c
            + neighbours.air_w
            + prepared.to_air_w;
        // Windows are opened just as much as it takes. They can't make the zone cooler than
        // outdoors, but on a hot day a warmer zone still gains from having them open.
        let opened_w_k = |limit_c: f64| {
            let reached_c = limit_c.max(outdoor_c);
            let mut surplus_w = closed_sources_w - closed_w_k * reached_c;
            // Where the cooler holds a lower temperature, the windows only open if it has
            // already run out of capacity. At the same temperature free cooling comes first.
            if case.cool_to_c.is_some_and(|target| target < reached_c) {
                let Some(max_w) = zone.max_cooling_w else {
                    return 0.0;
                };
                surplus_w -= max_w;
            }
            if surplus_w <= 0.0 {
                return 0.0;
            }
            let most_w_k = air_w_k(AIRING_PER_HOUR * zone.air_volume_m3 / 3.6, outdoor_c);
            if limit_c > outdoor_c {
                (surplus_w / (limit_c - outdoor_c)).min(most_w_k)
            } else {
                most_w_k
            }
        };
        let airing_w_k = held.map_or_else(
            || case.air_out_above_c.map_or(0.0, opened_w_k),
            |held| held.airing_w_k,
        );
        let total_w_k = closed_w_k + airing_w_k;
        let sources_w = closed_sources_w + airing_w_k * outdoor_c;

        // Heated layers come first, as far as they reach within the hour. What they have stored
        // comes later, whether it is wanted then or not.
        let layer_heat_share = held.map_or_else(
            || {
                let needed_w = case.heat_to_c * total_w_k - sources_w;
                if needed_w > 0.0 && envelope.layer_heat_w > 0.0 {
                    (needed_w / envelope.layer_heat_w).min(1.0)
                } else {
                    0.0
                }
            },
            |held| held.layer_heat_share,
        );
        let floating_c = (sources_w + layer_heat_share * envelope.layer_heat_w) / total_w_k;

        let (mut heating_w, mut cooling_w) = (0.0, 0.0);
        if floating_c < case.heat_to_c {
            let needed = (case.heat_to_c - floating_c) * total_w_k;
            heating_w = zone.max_heating_w.map_or(needed, |max| needed.min(max));
        } else if let Some(cool_to_c) = case.cool_to_c.filter(|limit| floating_c > *limit) {
            let needed = (floating_c - cool_to_c) * total_w_k;
            cooling_w = zone.max_cooling_w.map_or(needed, |max| needed.min(max));
        }
        let indoor_c = floating_c + (heating_w - cooling_w) / total_w_k;
        Solved {
            indoor_c,
            radiant_c: envelope.radiant_base_c
                + envelope.radiant_per_degree * indoor_c
                + envelope.layer_heat_k * layer_heat_share,
            heating_w,
            cooling_w,
            controls: Controls {
                airing_w_k,
                layer_heat_share,
            },
        }
    }

    /// Ends the hour with the temperatures it got, and adds up where the heat went.
    fn finish(
        &mut self,
        case: &OperatingCase,
        outdoor_c: f64,
        prepared: Prepared,
        air: &ZoneAir,
        neighbours: FromNeighbours,
        solved: &Solved,
    ) -> ZoneHour {
        let previous_c = self.indoor_c;
        let Solved {
            indoor_c,
            radiant_c,
            controls,
            ..
        } = *solved;
        let windows_w_k = prepared.windows_w_k;
        let supply = &air.supply;
        let supply_w_k = air_w_k(air.flow.supply_l_s, FAN_AIR_C);
        let upright_c = solved.felt_by(air_share(inner_surface_m2k_w(90.0)));
        let mut result = ZoneHour {
            indoor_c,
            operative_c: f64::midpoint(indoor_c, radiant_c),
            transmission_w: self.bridges_w_k * (upright_c - outdoor_c),
            window_transmission_w: windows_w_k * (upright_c - outdoor_c) + prepared.window_sky_w,
            infiltration_w: air_w_k(air.leaking_l_s, outdoor_c) * (indoor_c - outdoor_c),
            airing_w: controls.airing_w_k * (indoor_c - outdoor_c),
            ventilation_w: supply.carried_w(supply_w_k, indoor_c, outdoor_c)
                + air_w_k(air.from_zones_l_s, outdoor_c) * (indoor_c - air.from_zones_c)
                + neighbours.air_w_k * indoor_c
                - neighbours.air_w,
            recovered_w: supply_w_k * supply.recovered_k,
            supply_fan_heat_w: supply_w_k * supply.fan_k,
            coil_heating_w: supply_w_k * supply.heating_k,
            coil_cooling_w: supply_w_k * supply.cooling_k,
            solar_w: prepared.solar_w,
            people_w: prepared.people_w,
            activity_electricity_w: prepared.activity_electricity_w,
            building_electricity_w: prepared.building_electricity_w,
            circulation_gain_w: self.circulation_gain_w,
            heating_w: solved.heating_w,
            cooling_w: solved.cooling_w,
            stored_w: self.capacity_w_k * (indoor_c - previous_c),
            hot_water_w: case.hot_water_w_m2 * self.zone.floor_area_m2,
            fan_electricity_w: self.unit.map_or(0.0, |unit| {
                air.flow.supply_l_s * unit.supply_fan_kw_per_m3_s
                    + air.flow.exhaust_l_s * unit.exhaust_fan_kw_per_m3_s
            }),
            exhaust_air_l_s: air.flow.exhaust_l_s * supply.leaving_share,
            exhaust_leaves_c: supply.exhaust_leaves_c,
            infiltration_l_s: air.leaking_l_s,
            // Added up from the surfaces below.
            layer_heating_w: 0.0,
            ground_w: 0.0,
            to_zones_w: 0.0,
            // Filled in by `Building::follow_moisture`, when the climate tells how humid it is.
            relative_humidity: None,
            condensed_w: 0.0,
            steam_w: 0.0,
            evaporated_w: 0.0,
            exhaust_vapour_kg_kg: None,
        };
        let heat_share = controls.layer_heat_share;
        for (surface, face) in self.surfaces.iter_mut().zip(prepared.faces) {
            let felt_c = solved.felt_by(surface.air_share);
            surface.wall.finish(felt_c, heat_share);
            let released_w = heat_share * surface.wall.full_heat_w_m2() * surface.area_m2;
            result.layer_heating_w += released_w;
            // Everything the part got: from the zone, and from the heating inside it.
            let entered_w = face.conductance_w_k * felt_c + face.offset_w
                - heat_share * face.heat_w
                + prepared.absorbed_inside_w_m2 * surface.area_m2
                + released_w;
            match surface.outside {
                Outside::Air { .. } | Outside::Unheated { .. } => {
                    result.transmission_w += entered_w
                }
                Outside::Ground(_) => result.ground_w += entered_w,
                Outside::Nothing => result.stored_w += entered_w,
            }
        }
        self.indoor_c = indoor_c;
        self.radiant_c = radiant_c;
        result
    }
}

/// How a wall between two zones answers during an hour. "Inner" and "outer" as in `Between`.
struct Coupling {
    inner: Face,
    outer: Face,
    across_w_k: f64,
}

impl Between {
    /// Lets both zones feel the wall. What they feel of each other is left for `Building::settle`.
    fn prepare(&mut self, zones: &mut [Prepared]) -> Coupling {
        let absorbed = |zone: usize| zones[zone].absorbed_inside_w_m2;
        let response = self
            .wall
            .prepare(absorbed(self.inner), absorbed(self.outer));
        let whole = |response: Response| {
            let mut face = Face::whole(response, self.area_m2);
            face.conductance_w_k += self.extra_w_k;
            face
        };
        let coupling = Coupling {
            inner: whole(response.inner),
            outer: whole(response.outer),
            across_w_k: response.across_w_m2k * self.area_m2 + self.extra_w_k,
        };
        let upright = air_share(inner_surface_m2k_w(90.0));
        zones[self.inner]
            .envelope
            .add_face(upright, &coupling.inner, self.area_m2);
        // The inner zone controls the heating, so to the outer it comes from a neighbour.
        let unheated = Face {
            heat_w: 0.0,
            ..coupling.outer
        };
        zones[self.outer]
            .envelope
            .add_face(upright, &unheated, self.area_m2);
        coupling
    }

    /// What `zone` gets from the zone behind the wall. `None` when the wall isn't one of its own.
    fn conducted_to(&self, zone: usize, coupling: &Coupling, solved: &[Solved]) -> Option<f64> {
        let felt_c = |other: usize| solved[other].felt_by(air_share(inner_surface_m2k_w(90.0)));
        let across_w = |other: usize| coupling.across_w_k * felt_c(other);
        if zone == self.inner {
            Some(across_w(self.outer))
        } else if zone == self.outer {
            let heat_share = solved[self.inner].controls.layer_heat_share;
            Some(across_w(self.inner) + heat_share * coupling.outer.heat_w)
        } else {
            None
        }
    }

    /// Ends the hour. Each zone stores heat in its own half, and the rest goes to the other zone.
    fn finish(
        &mut self,
        coupling: &Coupling,
        solved: &[Solved],
        absorbed_w_m2: &[f64],
        hours: &mut [ZoneHour],
    ) {
        let felt_c = |zone: usize| solved[zone].felt_by(air_share(inner_surface_m2k_w(90.0)));
        let (inner_c, outer_c) = (felt_c(self.inner), felt_c(self.outer));
        let heat_share = solved[self.inner].controls.layer_heat_share;
        let released_w = heat_share * self.wall.full_heat_w_m2() * self.area_m2;
        hours[self.inner].layer_heating_w += released_w;
        let outwards_w = self.wall.finish(inner_c, outer_c, heat_share) * self.area_m2
            + self.extra_w_k * (inner_c - outer_c);
        for (zone, face, own_c, other_c, released_w, leaves_w) in [
            (
                self.inner,
                coupling.inner,
                inner_c,
                outer_c,
                released_w,
                outwards_w,
            ),
            (
                self.outer,
                coupling.outer,
                outer_c,
                inner_c,
                0.0,
                -outwards_w,
            ),
        ] {
            let entered_w = face.conductance_w_k * own_c - coupling.across_w_k * other_c
                + face.offset_w
                - heat_share * face.heat_w
                + absorbed_w_m2[zone] * self.area_m2
                + released_w;
            hours[zone].to_zones_w += leaves_w;
            hours[zone].stored_w += entered_w - leaves_w;
        }
    }
}

struct Building<'a> {
    zones: Vec<ZoneState<'a>>,
    between: Vec<Between>,
    transfers: Vec<Transfer>,
    /// In the air of each zone.
    vapour_kg_kg: Vec<f64>,
}

impl<'a> Building<'a> {
    /// Every zone starts at the temperature it is heated to.
    fn new(project: &'a Project, first_cases: &[&OperatingCase]) -> Self {
        let useful_circulation_w =
            project.plant.circulation_loss_w * project.plant.circulation_loss_useful_share;
        let total_area_m2 = project.floor_area_m2();
        let mean_c = first_cases.iter().map(|case| case.heat_to_c).sum::<f64>()
            / first_cases.len().max(1) as f64;
        let between = between_zones(project, mean_c);
        let zones = project.zones.iter().zip(first_cases).enumerate();
        let zones = zones.map(|(index, (zone, case))| {
            let shared_m2 = between
                .iter()
                .filter(|wall| wall.inner == index || wall.outer == index)
                .map(|wall| wall.area_m2)
                .sum();
            let gain_w = useful_circulation_w * zone.floor_area_m2 / total_area_m2;
            ZoneState::new(project, zone, shared_m2, gain_w, case.heat_to_c)
        });
        Self {
            zones: zones.collect(),
            transfers: Transfer::all(project),
            between,
            // Ventilation replaces it within a day of the warm-up. A zone without any keeps it.
            vapour_kg_kg: first_cases
                .iter()
                .map(|case| at_relative_humidity_kg_kg(case.heat_to_c, 0.5))
                .collect(),
        }
    }

    fn step(&mut self, cases: &[&OperatingCase], hour: &Hour) -> Vec<ZoneHour> {
        let outdoor_c = hour.weather.temperature_c;
        let zones = self.zones.iter_mut().zip(cases);
        let mut prepared: Vec<Prepared> = zones
            .map(|(state, case)| state.prepare(case, hour))
            .collect();
        let walls = self.between.iter_mut();
        let couplings: Vec<Coupling> = walls.map(|wall| wall.prepare(&mut prepared)).collect();
        let (air, solved) = self.control_air(cases, hour, &prepared, &couplings);

        let neighbours: Vec<FromNeighbours> = (0..self.zones.len())
            .map(|zone| self.neighbours_of(zone, &couplings, &solved))
            .collect();
        let absorbed_w_m2: Vec<f64> = prepared.iter().map(|p| p.absorbed_inside_w_m2).collect();
        let mut hours: Vec<ZoneHour> = self
            .zones
            .iter_mut()
            .zip(prepared)
            .enumerate()
            .map(|(i, (state, prepared))| {
                state.finish(
                    cases[i],
                    outdoor_c,
                    prepared,
                    &air[i],
                    neighbours[i],
                    &solved[i],
                )
            })
            .collect();
        for (wall, coupling) in self.between.iter_mut().zip(&couplings) {
            wall.finish(coupling, &solved, &absorbed_w_m2, &mut hours);
        }
        if let Some(humidity) = hour.weather.relative_humidity {
            let outdoor_kg_kg = at_relative_humidity_kg_kg(outdoor_c, humidity.min(1.0));
            self.follow_moisture(cases, outdoor_c, outdoor_kg_kg, &air, &solved, &mut hours);
        }
        hours
    }

    /// Works out how humid the zones get in an hour whose temperatures and flows are known.
    fn follow_moisture(
        &mut self,
        cases: &[&OperatingCase],
        outdoor_c: f64,
        outdoor_kg_kg: f64,
        air: &[ZoneAir],
        solved: &[Solved],
        hours: &mut [ZoneHour],
    ) {
        let fan_air_kg = air_density_kg_m3(FAN_AIR_C) / 1000.0;
        let outdoor_air_kg = air_density_kg_m3(outdoor_c) / 1000.0;
        // As with the temperatures, units and leaks see the air as it was when the hour began.
        let before = &self.vapour_kg_kg;
        let mixed = |weight: &dyn Fn(usize) -> f64| {
            let all: f64 = (0..before.len()).map(weight).sum();
            let vapour: f64 = (0..before.len()).map(|z| weight(z) * before[z]).sum();
            (all > 0.0).then_some(vapour / all)
        };
        let passed_on = mixed(&|zone| air[zone].left_over_l_s.max(0.0)).unwrap_or(outdoor_kg_kg);
        let supplied: Vec<UnitAir> = self
            .zones
            .iter()
            .enumerate()
            .map(|(zone, state)| match state.unit {
                Some(unit) => {
                    let on_unit = |z: usize| self.zones[z].unit.is_some_and(|u| u.id == unit.id);
                    let extracted = |z: usize| air[z].flow.exhaust_l_s * f64::from(on_unit(z));
                    let extract_kg_kg = mixed(&extracted).unwrap_or(outdoor_kg_kg);
                    let supply = &air[zone].supply;
                    unit_air(unit, supply, outdoor_c, outdoor_kg_kg, extract_kg_kg)
                }
                None => UnitAir {
                    supplied_kg_kg: outdoor_kg_kg,
                    condensed_kg_kg: 0.0,
                    leaves_kg_kg: before[zone].min(saturated_kg_kg(solved[zone].indoor_c)),
                },
            })
            .collect();
        let rooms: Vec<Room> = self
            .zones
            .iter()
            .enumerate()
            .map(|(zone, state)| Room {
                zone: state.zone,
                indoor_c: solved[zone].indoor_c,
                air_kg: state.zone.air_volume_m3 * air_density_kg_m3(FAN_AIR_C),
                before_kg_kg: before[zone],
                streams: [
                    Stream {
                        flow_kg_s: air[zone].leaking_l_s * outdoor_air_kg
                            + solved[zone].controls.airing_w_k / AIR_HEAT_J_KGK,
                        vapour_kg_kg: outdoor_kg_kg,
                    },
                    Stream {
                        flow_kg_s: air[zone].flow.supply_l_s * fan_air_kg,
                        vapour_kg_kg: supplied[zone].supplied_kg_kg,
                    },
                    Stream {
                        flow_kg_s: air[zone].from_zones_l_s * outdoor_air_kg,
                        vapour_kg_kg: passed_on,
                    },
                ],
                source_kg_s: cases[zone].moisture_g_h_m2 * state.zone.floor_area_m2
                    / (1000.0 * SECONDS_PER_HOUR),
                cooling_w: solved[zone].cooling_w,
            })
            .collect();
        let led: Vec<Led> = self
            .transfers
            .iter()
            .map(|transfer| Led {
                from: transfer.from,
                to: transfer.to,
                flow_kg_s: transfer.flow_l_s * fan_air_kg,
            })
            .collect();
        let settled = moisture::settle(&rooms, &led);
        for (zone, hour) in hours.iter_mut().enumerate() {
            settled[zone].write_to(&rooms[zone], hour);
            let supply_kg_s = air[zone].flow.supply_l_s * fan_air_kg;
            hour.condensed_w += supply_kg_s * supplied[zone].condensed_kg_kg * EVAPORATION_J_KG;
            hour.exhaust_vapour_kg_kg = Some(supplied[zone].leaves_kg_kg);
        }
        self.vapour_kg_kg = settled.iter().map(|zone| zone.vapour_kg_kg).collect();
    }

    /// Finds the air flows that fit the temperatures they lead to. More air makes a zone cooler and
    /// lets the fans slow down, so the opening of each zone's dampers lies between two limits that
    /// close in on it.
    fn control_air(
        &self,
        cases: &[&OperatingCase],
        hour: &Hour,
        prepared: &[Prepared],
        couplings: &[Coupling],
    ) -> (Vec<ZoneAir>, Vec<Solved>) {
        let outdoor_c = hour.weather.temperature_c;
        // From 0, the flow of the operating case, to 1, the largest flow.
        let mut opening = vec![0.0; cases.len()];
        let mut limits = vec![(0.0, None); cases.len()];
        loop {
            let shares: Vec<f64> = self
                .zones
                .iter()
                .zip(cases)
                .zip(&opening)
                .map(|((state, case), opening)| {
                    let normal = case.ventilation_share;
                    let boost = state.zone.boost.filter(|_| normal > 0.0);
                    boost.map_or(normal, |b| {
                        normal + opening * (b.largest_share - normal).max(0.0)
                    })
                })
                .collect();
            let air = share_air(&self.zones, &self.transfers, cases, &shares, hour);
            let solved = self.settle(cases, outdoor_c, prepared, &air, couplings);
            let mut has_moved = false;
            for (zone, state) in self.zones.iter().enumerate() {
                let Some(boost) = state.zone.boost else {
                    continue;
                };
                let indoor_c = solved[zone].indoor_c;
                // More air is only of use when it is cooler than the room.
                let asked_for = if air[zone].supply.temperature_c < indoor_c {
                    ((indoor_c - boost.from_c) / (boost.to_c - boost.from_c)).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                if (asked_for - opening[zone]).abs() < SETTLED_OPENING {
                    continue;
                }
                let (low, high) = &mut limits[zone];
                if asked_for > opening[zone] {
                    *low = opening[zone];
                } else {
                    *high = Some(opening[zone]);
                }
                // The largest flow is tried first, so that a hot zone gets all of it.
                let next = high.map_or(1.0, |high: f64| f64::midpoint(*low, high));
                if next - *low >= SETTLED_OPENING / 2.0 {
                    opening[zone] = next;
                    has_moved = true;
                }
            }
            if !has_moved {
                return (air, solved);
            }
        }
    }

    fn neighbours_of(
        &self,
        zone: usize,
        couplings: &[Coupling],
        solved: &[Solved],
    ) -> FromNeighbours {
        let walls = self.between.iter().zip(couplings);
        let mut result = FromNeighbours {
            conducted_w: walls
                .filter_map(|(wall, coupling)| wall.conducted_to(zone, coupling, solved))
                .sum(),
            ..Default::default()
        };
        for transfer in self.transfers.iter().filter(|t| t.to == zone) {
            let w_k = air_w_k(transfer.flow_l_s, FAN_AIR_C);
            result.air_w_k += w_k;
            result.air_w += w_k * solved[transfer.from].indoor_c;
        }
        result
    }

    /// Finds the temperatures at which every zone agrees with its neighbours. Each zone answers to
    /// a neighbour by less than the neighbour moved, so taking them in turn ends as soon as the
    /// controls stay the same. Those can chase each other, so in the end they are held.
    fn settle(
        &self,
        cases: &[&OperatingCase],
        outdoor_c: f64,
        prepared: &[Prepared],
        air: &[ZoneAir],
        couplings: &[Coupling],
    ) -> Vec<Solved> {
        let start = self.zones.iter().map(|state| Solved {
            indoor_c: state.indoor_c,
            radiant_c: state.radiant_c,
            heating_w: 0.0,
            cooling_w: 0.0,
            controls: Controls::default(),
        });
        let mut solved: Vec<Solved> = start.collect();
        let independent = self.between.is_empty() && self.transfers.is_empty();
        for pass in 0..MAX_PASSES {
            let mut moved_k: f64 = 0.0;
            for (zone, state) in self.zones.iter().enumerate() {
                let before = solved[zone];
                let held = (pass >= PASSES_WITH_MOVING_CONTROLS).then_some(before.controls);
                let after = state.solve(
                    cases[zone],
                    outdoor_c,
                    &prepared[zone],
                    &air[zone],
                    self.neighbours_of(zone, couplings, &solved),
                    held,
                );
                moved_k = moved_k
                    .max((after.indoor_c - before.indoor_c).abs())
                    .max((after.radiant_c - before.radiant_c).abs());
                solved[zone] = after;
            }
            if independent || moved_k < SETTLED_K {
                break;
            }
        }
        solved
    }
}

/// Works out where the air in every zone comes from, at the temperatures an hour starts with.
/// `flow_shares` is how much of its full flow each zone gets.
fn share_air(
    zones: &[ZoneState],
    transfers: &[Transfer],
    cases: &[&OperatingCase],
    flow_shares: &[f64],
    hour: &Hour,
) -> Vec<ZoneAir> {
    let outdoor_c = hour.weather.temperature_c;
    let flows: Vec<ZoneFlow> = zones
        .iter()
        .zip(cases)
        .zip(flow_shares)
        .map(|((state, case), share)| ZoneFlow {
            supply_l_s: state.zone.supply_air_l_s * share,
            exhaust_l_s: state.zone.exhaust_air_l_s * share,
            indoor_c: state.indoor_c,
            heat_to_c: case.heat_to_c,
            cooled: case.cool_to_c.is_some(),
        })
        .collect();
    let on_unit = |unit: &AirHandlingUnit| -> Vec<ZoneFlow> {
        zones
            .iter()
            .zip(&flows)
            .filter(|(state, _)| state.unit.is_some_and(|other| other.id == unit.id))
            .map(|(_, flow)| *flow)
            .collect()
    };

    // The same mass of air takes less room when it is cold.
    let as_outdoor_air = air_density_kg_m3(FAN_AIR_C) / air_density_kg_m3(outdoor_c);
    let surplus_l_s: Vec<f64> = flows
        .iter()
        .enumerate()
        .map(|(zone, flow)| {
            let led_l_s = Transfer::net_l_s(transfers, zone);
            (flow.supply_l_s - flow.exhaust_l_s + led_l_s) * as_outdoor_air
        })
        .collect();
    let total_surplus_l_s: f64 = surplus_l_s.iter().sum();
    let leaking: Vec<Leaking> = zones
        .iter()
        .map(|state| Leaking {
            openings: &state.openings,
            indoor_c: state.indoor_c,
        })
        .collect();
    let mut leaks = leakage(
        &leaking,
        outdoor_c,
        hour.wind_speed_m_s,
        hour.weather.wind_direction_deg,
        total_surplus_l_s,
    );
    // What the fans remove has to come in somewhere, through valves if not through leaks.
    let net_leak_l_s: f64 = leaks.iter().map(|l| l.in_l_s - l.out_l_s).sum();
    let short_l_s = -total_surplus_l_s - net_leak_l_s;
    let extracted_l_s: f64 = surplus_l_s.iter().map(|s| (-s).max(0.0)).sum();
    if short_l_s > 0.0 && extracted_l_s > 0.0 {
        for (leak, surplus) in leaks.iter_mut().zip(&surplus_l_s) {
            leak.in_l_s += short_l_s * (-surplus).max(0.0) / extracted_l_s;
        }
    }

    let left_over: Vec<(f64, f64)> = surplus_l_s
        .iter()
        .zip(&leaks)
        .zip(&flows)
        .map(|((surplus, leak), flow)| (surplus + leak.in_l_s - leak.out_l_s, flow.indoor_c))
        .collect();
    let passed_on = PassedOn::between(&left_over);
    let air_heat_j_m3k = air_density_kg_m3(FAN_AIR_C) * AIR_HEAT_J_KGK;
    zones
        .iter()
        .zip(&flows)
        .zip(leaks.iter().zip(&left_over))
        .map(|((state, flow), (leak, (left_over, _)))| ZoneAir {
            flow: *flow,
            supply: match state.unit {
                Some(unit) => supply_air(unit, &on_unit(unit), outdoor_c, air_heat_j_m3k),
                None => SupplyAir::without_unit(outdoor_c, flow.indoor_c),
            },
            leaking_l_s: leak.in_l_s,
            from_zones_l_s: passed_on.to(*left_over),
            from_zones_c: passed_on.temperature_c,
            left_over_l_s: *left_over,
        })
        .collect()
}

/// Calculates the whole year.
/// Expects a project that has been `resolved`.
pub(crate) fn simulate(
    project: &Project,
    climate: &Climate,
) -> Result<Simulation, SimulationError> {
    validate::for_simulation(project, climate)?;
    let swing = YearlySwing::fit(climate.hours.iter().map(|h| h.temperature_c));
    let shared: Vec<Hour> = climate
        .hours
        .iter()
        .enumerate()
        .map(|(hour_of_year, weather)| Hour {
            weather,
            sun: SunPosition::at(climate, hour_of_year),
            ground_reflectance: project.site.ground_reflectance,
            wind_speed_m_s: weather.wind_speed_m_s * project.site.wind_share,
            swing: &swing,
            hour_of_year,
        })
        .collect();

    // All case references have been validated, including schedule overrides.
    let cases: Vec<Vec<&OperatingCase>> = (0..HOURS_PER_YEAR)
        .map(|hour| {
            let weekday = climate.weekday(hour / 24);
            let zones = project.zones.iter();
            zones
                .filter_map(|zone| project.operating_case(zone.case_on(weekday, hour)))
                .collect()
        })
        .collect();
    let warm_up = HOURS_PER_YEAR - WARM_UP_HOURS..HOURS_PER_YEAR;
    let mut building = Building::new(project, &cases[warm_up.start]);
    for hour in warm_up {
        building.step(&cases[hour], &shared[hour]);
    }

    let mut zones = vec![Vec::with_capacity(HOURS_PER_YEAR); project.zones.len()];
    let mut unmet_hours = vec![UnmetHours::default(); project.zones.len()];
    for (hour, cases) in cases.iter().enumerate() {
        for (zone, (result, case)) in building
            .step(cases, &shared[hour])
            .into_iter()
            .zip(cases)
            .enumerate()
        {
            let unmet = &mut unmet_hours[zone];
            if result.indoor_c < case.heat_to_c - SETPOINT_EPSILON_K {
                unmet.heating += 1;
            }
            let too_warm = |target| result.indoor_c > target + SETPOINT_EPSILON_K;
            if case.cool_to_c.is_some_and(too_warm) {
                unmet.cooling += 1;
            }
            zones[zone].push(result);
        }
    }
    Ok(Simulation { zones, unmet_hours })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_diffuse_factor_is_the_mean_of_the_angle_factor_over_the_sky() {
        let steps = 10_000;
        let mean: f64 = (0..steps)
            .map(|i| {
                let angle = (f64::from(i) + 0.5) / f64::from(steps) * std::f64::consts::FRAC_PI_2;
                2.0 * angle_factor(angle.cos()) * angle.cos() * angle.sin()
            })
            .sum::<f64>()
            * std::f64::consts::FRAC_PI_2
            / f64::from(steps);
        assert!((mean - DIFFUSE_ANGLE_FACTOR).abs() < 0.01, "{mean}");
    }

    #[test]
    fn little_sun_leaves_a_normal_room_and_much_leaves_an_open_box() {
        assert_eq!(reflected_out(0.0), 0.0);
        assert!((0.01..0.05).contains(&reflected_out(0.05)));
        assert!((reflected_out(1.0) - INNER_REFLECTANCE).abs() < 1e-12);
    }

    #[test]
    fn halves_keep_every_layer_and_end_at_the_room() {
        let slab = |thickness_m, conductivity_w_mk| Slab {
            thickness_m,
            conductivity_w_mk,
            density_kg_m3: 1.0,
            specific_heat_j_kgk: 1.0,
            full_heat_w_m2: 0.0,
        };
        let [first, second] = halves(&[slab(0.1, 1.0), slab(0.3, 2.0)]);
        // The middle lies 0.1 m into the second layer.
        let sizes = |half: &[Slab]| -> Vec<(i64, f64)> {
            half.iter()
                .map(|s| ((s.thickness_m * 1000.0).round() as i64, s.conductivity_w_mk))
                .collect()
        };
        assert_eq!(sizes(&first), [(100, 2.0), (100, 1.0)]);
        assert_eq!(sizes(&second), [(200, 2.0)]);
    }
}
