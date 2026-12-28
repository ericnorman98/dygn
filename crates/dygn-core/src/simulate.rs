//! The building's heat balance, hour by hour.
//!
//! In every hour a zone has two temperatures: that of the air, which the thermostat holds, and the
//! mean of the surfaces that radiate to each other (as in SS-EN ISO 52016-1). Everything answers
//! linearly to them, so both and the heating or cooling are solved exactly.

use thiserror::Error;

use crate::airflow::{Opening, air_density_kg_m3, infiltration_l_s};
use crate::climate::{Climate, Weather};
use crate::conduction::{Slab, Surroundings, Wall};
use crate::ground::{GroundFloor, YearlySwing};
use crate::model::{
    AirHandlingUnit, Exposure, OperatingCase, Project, Shading, Window, WindowType, Zone,
};
use crate::solar::{Irradiance, Orientation, SunPosition};
use crate::validate::{Finding, validate};
use crate::{HOURS_PER_YEAR, SECONDS_PER_HOUR};

const AIR_HEAT_J_KGK: f64 = 1006.0;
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
    #[error("weather at hour {hour}: {problem}")]
    InvalidWeather { hour: usize, problem: &'static str },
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
    /// What the ventilation air takes with it before any heat recovery.
    pub ventilation_w: f64,
    pub recovered_w: f64,
    pub solar_w: f64,
    pub people_w: f64,
    pub activity_electricity_w: f64,
    pub building_electricity_w: f64,
    pub circulation_gain_w: f64,
    pub supply_fan_heat_w: f64,
    pub heating_w: f64,
    pub cooling_w: f64,
    pub coil_heating_w: f64,
    pub coil_cooling_w: f64,
    /// Heat that went into the air and the building's mass.
    pub stored_w: f64,
    pub hot_water_w: f64,
    pub fan_electricity_w: f64,
    pub exhaust_air_l_s: f64,
    /// Temperature of the exhaust air after the heat recovery.
    pub exhaust_leaves_c: f64,
    pub infiltration_l_s: f64,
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

struct Glazing<'a> {
    window: &'a Window,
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
#[derive(Default)]
struct Envelope {
    air_w_k: f64,
    radiant_w_k: f64,
    across_w_k: f64,
    air_w: f64,
    radiant_w: f64,
}

/// The envelope as seen from the air alone, with the radiant temperature solved out.
struct SeenFromAir {
    conductance_w_k: f64,
    offset_w: f64,
    radiant_base_c: f64,
    radiant_per_degree: f64,
}

impl Envelope {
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
            };
        }
        let radiant_per_degree = -self.across_w_k / self.radiant_w_k;
        let radiant_base_c = -self.radiant_w / self.radiant_w_k;
        SeenFromAir {
            conductance_w_k: self.air_w_k + self.across_w_k * radiant_per_degree,
            offset_w: self.air_w + self.across_w_k * radiant_base_c,
            radiant_base_c,
            radiant_per_degree,
        }
    }
}

pub(crate) struct SupplyAir {
    temperature_c: f64,
    pub(crate) recovered_k: f64,
    pub(crate) fan_k: f64,
    pub(crate) heating_k: f64,
    pub(crate) cooling_k: f64,
    pub(crate) exhaust_leaves_c: f64,
}

/// Shared by the hourly calculation and the winter design point. The heat pump
/// can only draw from the exhaust left by this same exchanger.
pub(crate) fn supply_air(
    unit: Option<&AirHandlingUnit>,
    indoor_c: f64,
    (heat_to_c, cool_to_c): (f64, Option<f64>),
    outdoor_c: f64,
    supply_l_s: f64,
    exhaust_l_s: f64,
    air_heat_j_m3k: f64,
) -> SupplyAir {
    let mut result = SupplyAir {
        temperature_c: outdoor_c,
        recovered_k: 0.0,
        fan_k: 0.0,
        heating_k: 0.0,
        cooling_k: 0.0,
        exhaust_leaves_c: indoor_c,
    };
    let Some(unit) = unit else { return result };
    if supply_l_s <= 0.0 {
        return result;
    }
    result.fan_k = unit.supply_fan_kw_per_m3_s * 1000.0 / air_heat_j_m3k;
    let difference = indoor_c - outdoor_c;
    let warm_indoors = indoor_c > heat_to_c + BYPASS_ABOVE_K;
    if let Some(efficiency) = unit.heat_recovery {
        let ratio = (exhaust_l_s / supply_l_s).min(1.0);
        let mut recovered = efficiency * ratio * difference;
        if recovered > 0.0 {
            let after_fan = outdoor_c + result.fan_k;
            recovered = match unit.heat_supply_to_c {
                Some(target) => recovered.min((target - after_fan).max(0.0)),
                None if warm_indoors => 0.0,
                None => recovered,
            };
            let coldest_drop = (indoor_c - unit.coldest_exhaust_c).max(0.0);
            recovered = recovered.min(coldest_drop * exhaust_l_s / supply_l_s);
        } else if cool_to_c.is_none() {
            // Cold recovery is only of use where the zone is cooled.
            recovered = 0.0;
        }
        result.recovered_k = recovered;
        if exhaust_l_s > 0.0 {
            result.exhaust_leaves_c = indoor_c - recovered * supply_l_s / exhaust_l_s;
        }
    }
    let before_coils = outdoor_c + result.fan_k + result.recovered_k;
    result.heating_k = unit
        .heat_supply_to_c
        .map_or(0.0, |t| (t - before_coils).max(0.0));
    result.cooling_k = unit
        .cool_supply_to_c
        .map_or(0.0, |t| (before_coils - t).max(0.0));
    result.temperature_c = before_coils + result.heating_k - result.cooling_k;
    result
}

pub fn inner_surface_m2k_w(tilt_deg: f64) -> f64 {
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
    let middle = slabs.iter().map(|s| s.thickness_m).sum::<f64>() / 2.0;
    let (mut first, mut second) = (Vec::new(), Vec::new());
    let mut depth = 0.0;
    for slab in slabs {
        let before = (middle - depth).clamp(0.0, slab.thickness_m);
        depth += slab.thickness_m;
        if before > 0.0 {
            first.push(Slab {
                thickness_m: before,
                ..*slab
            });
        }
        if before < slab.thickness_m {
            second.push(Slab {
                thickness_m: slab.thickness_m - before,
                ..*slab
            });
        }
    }
    // Walls are built towards the room, so the half that faces outwards is turned round.
    first.reverse();
    [first, second]
}

impl<'a> ZoneState<'a> {
    fn new(project: &'a Project, zone: &'a Zone, circulation_gain_w: f64, start_c: f64) -> Self {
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
            }
        }
        let glazing: Vec<Glazing> = zone
            .windows
            .iter()
            .filter_map(|window| {
                Some(Glazing {
                    window,
                    kind: project.window_type(window.window_type)?,
                })
            })
            .collect();
        openings.extend(glazing.iter().map(|g| Opening {
            leakage_50pa_l_s: g.kind.leakage_50pa_l_sm2 * g.window.area_m2,
            height_m: g.window.height_m,
            facing_deg: Some(g.window.orientation.azimuth_deg),
        }));
        let surface_area_m2: f64 = surfaces.iter().map(|s| s.area_m2).sum();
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
                .map(|b| b.psi_w_mk * b.length_m)
                .sum(),
            capacity_w_k: (air_j_k + zone.floor_area_m2 * FURNITURE_J_M2K) / SECONDS_PER_HOUR,
            surface_area_m2,
            sun_kept,
            circulation_gain_w,
            unit: zone
                .air_handling_unit
                .and_then(|id| project.air_handling_unit(id)),
            indoor_c: start_c,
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

    fn step(&mut self, case: &OperatingCase, hour: &Hour) -> ZoneHour {
        let zone = self.zone;
        let outdoor_c = hour.weather.temperature_c;
        let irradiance = |orientation: Orientation, horizon_deg: f64| {
            hour.sun.irradiance(
                hour.weather,
                orientation,
                hour.ground_reflectance,
                horizon_deg,
            )
        };

        let mut solar_w = 0.0;
        let mut envelope = Envelope::default();
        let upright = air_share(inner_surface_m2k_w(90.0));
        // Conductances straight to the outdoor air, and the heat they lose to the cold sky.
        let mut windows_w_k = 0.0;
        let mut window_sky_w = 0.0;
        for Glazing { window, kind } in &self.glazing {
            let sun = irradiance(window.orientation, window.horizon_deg);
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
        let mut responses = Vec::with_capacity(self.surfaces.len());
        for surface in &mut self.surfaces {
            let outer_c = match &surface.outside {
                Outside::Air {
                    orientation,
                    absorptance,
                } => {
                    let sun = irradiance(*orientation, 0.0).total_w_m2() * absorptance;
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
            let conductance = response.conductance_w_m2k * surface.area_m2 + surface.extra_w_k;
            let offset = response.offset_w_m2 * surface.area_m2 - surface.extra_w_k * outer_c;
            envelope.add(surface.air_share, conductance, offset);
            envelope.add_surface(surface.air_share, surface.area_m2);
            responses.push((conductance, offset));
        }

        let supply_l_s = zone.supply_air_l_s * case.ventilation_share;
        let exhaust_l_s = zone.exhaust_air_l_s * case.ventilation_share;
        let supply = supply_air(
            self.unit,
            previous_c,
            (case.heat_to_c, case.cool_to_c),
            outdoor_c,
            supply_l_s,
            exhaust_l_s,
            air_density_kg_m3(outdoor_c) * AIR_HEAT_J_KGK,
        );
        let leaking_l_s = infiltration_l_s(
            &self.openings,
            previous_c,
            outdoor_c,
            hour.wind_speed_m_s,
            hour.weather.wind_direction_deg,
            supply_l_s - exhaust_l_s,
        )
        // What the fans remove has to come in somewhere, through valves if not through leaks.
        .max(exhaust_l_s - supply_l_s);
        let leaking_w_k = air_w_k(leaking_l_s, outdoor_c);
        let supply_w_k = air_w_k(supply_l_s, outdoor_c);

        let envelope = envelope.seen_from_air();
        let closed_w_k = self.capacity_w_k + envelope.conductance_w_k + leaking_w_k + supply_w_k;
        let closed_sources_w = self.capacity_w_k * previous_c - envelope.offset_w
            + leaking_w_k * outdoor_c
            + supply_w_k * supply.temperature_c
            + (solar_w + gains_w - to_surfaces_w);
        // Windows are opened just as much as it takes, and only when it is cooler outside.
        let airing_w_k = case
            .air_out_above_c
            .filter(|limit_c| *limit_c > outdoor_c)
            .map_or(0.0, |limit_c| {
                let mut surplus_w = closed_sources_w - closed_w_k * limit_c;
                // With a lower cooling setpoint the windows only open if the cooler
                // has already run out of capacity. At equal setpoints use free cooling first.
                if case.cool_to_c.is_some_and(|target| target < limit_c) {
                    let Some(max_w) = zone.max_cooling_w else {
                        return 0.0;
                    };
                    surplus_w -= max_w;
                }
                let most_l_s = AIRING_PER_HOUR * zone.air_volume_m3 / 3.6;
                (surplus_w / (limit_c - outdoor_c)).clamp(0.0, air_w_k(most_l_s, outdoor_c))
            });
        let total_w_k = closed_w_k + airing_w_k;
        let floating_c = (closed_sources_w + airing_w_k * outdoor_c) / total_w_k;

        let (mut heating_w, mut cooling_w) = (0.0, 0.0);
        if floating_c < case.heat_to_c {
            let needed = (case.heat_to_c - floating_c) * total_w_k;
            heating_w = zone.max_heating_w.map_or(needed, |max| needed.min(max));
        } else if let Some(cool_to_c) = case.cool_to_c.filter(|limit| floating_c > *limit) {
            let needed = (floating_c - cool_to_c) * total_w_k;
            cooling_w = zone.max_cooling_w.map_or(needed, |max| needed.min(max));
        }
        let indoor_c = floating_c + (heating_w - cooling_w) / total_w_k;
        let radiant_c = envelope.radiant_base_c + envelope.radiant_per_degree * indoor_c;
        let felt_by = |air_share: f64| air_share * indoor_c + (1.0 - air_share) * radiant_c;

        let mut result = ZoneHour {
            indoor_c,
            operative_c: f64::midpoint(indoor_c, radiant_c),
            transmission_w: self.bridges_w_k * (felt_by(upright) - outdoor_c),
            window_transmission_w: windows_w_k * (felt_by(upright) - outdoor_c) + window_sky_w,
            infiltration_w: leaking_w_k * (indoor_c - outdoor_c),
            airing_w: airing_w_k * (indoor_c - outdoor_c),
            ventilation_w: supply_w_k * (indoor_c - outdoor_c),
            recovered_w: supply_w_k * supply.recovered_k,
            supply_fan_heat_w: supply_w_k * supply.fan_k,
            coil_heating_w: supply_w_k * supply.heating_k,
            coil_cooling_w: supply_w_k * supply.cooling_k,
            solar_w,
            people_w,
            activity_electricity_w,
            building_electricity_w,
            circulation_gain_w: self.circulation_gain_w,
            heating_w,
            cooling_w,
            stored_w: self.capacity_w_k * (indoor_c - previous_c),
            hot_water_w: area_w(case.hot_water_w_m2),
            fan_electricity_w: self.unit.map_or(0.0, |unit| {
                supply_l_s * unit.supply_fan_kw_per_m3_s
                    + exhaust_l_s * unit.exhaust_fan_kw_per_m3_s
            }),
            exhaust_air_l_s: exhaust_l_s,
            exhaust_leaves_c: supply.exhaust_leaves_c,
            infiltration_l_s: leaking_l_s,
            ground_w: 0.0,
        };
        for (surface, (conductance, offset)) in self.surfaces.iter_mut().zip(responses) {
            let felt_c = felt_by(surface.air_share);
            surface.wall.finish(felt_c);
            let entered_w = conductance * felt_c + offset + absorbed_inside_w_m2 * surface.area_m2;
            match surface.outside {
                Outside::Air { .. } | Outside::Unheated { .. } => {
                    result.transmission_w += entered_w
                }
                Outside::Ground(_) => result.ground_w += entered_w,
                Outside::Nothing => result.stored_w += entered_w,
            }
        }
        self.indoor_c = indoor_c;
        result
    }
}

/// Calculates the whole year.
pub fn simulate(project: &Project, climate: &Climate) -> Result<Simulation, SimulationError> {
    let findings = validate(project);
    if !findings.is_empty() {
        return Err(SimulationError::InvalidProject(findings));
    }
    if climate.hours.len() != HOURS_PER_YEAR {
        return Err(SimulationError::IncompleteClimate(climate.hours.len()));
    }
    crate::validate::climate_site(climate).map_err(SimulationError::InvalidClimate)?;
    for (hour, weather) in climate.hours.iter().enumerate() {
        crate::validate::weather(weather)
            .map_err(|problem| SimulationError::InvalidWeather { hour, problem })?;
    }
    let swing = YearlySwing::fit(climate.hours.iter().map(|h| h.temperature_c));
    let useful_circulation_w =
        project.plant.circulation_loss_w * project.plant.circulation_loss_useful_share;
    let total_area_m2 = project.floor_area_m2();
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

    let (zones, unmet_hours) = project
        .zones
        .iter()
        .map(|zone| {
            let cases: Vec<&OperatingCase> = (0..HOURS_PER_YEAR)
                .filter_map(|hour| project.operating_case(zone.case_at(hour)))
                .collect();
            // All case references have been validated, including schedule overrides.
            let start_c = cases[HOURS_PER_YEAR - WARM_UP_HOURS].heat_to_c;
            let gain_w = useful_circulation_w * zone.floor_area_m2 / total_area_m2;
            let mut state = ZoneState::new(project, zone, gain_w, start_c);
            for hour in HOURS_PER_YEAR - WARM_UP_HOURS..HOURS_PER_YEAR {
                state.step(cases[hour], &shared[hour]);
            }
            let mut unmet = UnmetHours::default();
            let year = cases
                .into_iter()
                .zip(&shared)
                .map(|(case, hour)| {
                    let result = state.step(case, hour);
                    if result.indoor_c < case.heat_to_c - SETPOINT_EPSILON_K {
                        unmet.heating += 1;
                    }
                    if case
                        .cool_to_c
                        .is_some_and(|target| result.indoor_c > target + SETPOINT_EPSILON_K)
                    {
                        unmet.cooling += 1;
                    }
                    result
                })
                .collect();
            (year, unmet)
        })
        .unzip();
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
