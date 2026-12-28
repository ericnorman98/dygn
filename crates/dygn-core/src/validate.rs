//! Checks a project before it is calculated. Past this point the engine relies on its values.

use crate::model::{Exposure, HeatSource, Id, Project, Zone};

/// Where a problem is, so that the interface can take the user there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Site,
    Construction(Id),
    WindowType(Id),
    OperatingCase(Id),
    AirHandlingUnit(Id),
    Zone(Id),
    Plant,
    Project,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The value of the named field is outside what is possible.
    OutOfRange(&'static str),
    /// The named reference points to something that doesn't exist.
    Missing(&'static str),
    NoZones,
    NoLayers,
    DuplicateId,
    HeatsAboveCooling,
    HeatsAboveAiring,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub place: Place,
    pub problem: Problem,
}

#[derive(Default)]
struct Findings(Vec<Finding>);

impl Findings {
    fn add(&mut self, place: Place, problem: Problem) {
        let finding = Finding { place, problem };
        if !self.0.contains(&finding) {
            self.0.push(finding);
        }
    }

    /// `NaN` is never within a range, so it is reported too.
    fn range(&mut self, place: Place, field: &'static str, value: f64, min: f64, max: f64) {
        if !(min..=max).contains(&value) {
            self.add(place, Problem::OutOfRange(field));
        }
    }

    fn unique(&mut self, ids: impl Iterator<Item = Id>, place: fn(Id) -> Place) {
        let mut seen = Vec::new();
        for id in ids {
            if seen.contains(&id) {
                self.add(place(id), Problem::DuplicateId);
            }
            seen.push(id);
        }
    }
}

const SMALLEST: f64 = 1e-6;
const ANY_AREA: f64 = 1e6;

fn check_zone(project: &Project, zone: &Zone, findings: &mut Findings) {
    let at = Place::Zone(zone.id);
    findings.range(at, "floor_area", zone.floor_area_m2, 1.0, ANY_AREA);
    findings.range(at, "air_volume", zone.air_volume_m3, 1.0, 1e7);
    findings.range(at, "storeys", f64::from(zone.storeys), 1.0, 200.0);
    findings.range(at, "supply_air", zone.supply_air_l_s, 0.0, 1e6);
    findings.range(at, "exhaust_air", zone.exhaust_air_l_s, 0.0, 1e6);
    for limit in [zone.max_heating_w, zone.max_cooling_w]
        .into_iter()
        .flatten()
    {
        findings.range(at, "max_power", limit, 0.0, 1e9);
    }
    for part in &zone.parts {
        findings.range(at, "area", part.area_m2, SMALLEST, ANY_AREA);
        findings.range(at, "height", part.height_m, -50.0, 1000.0);
        match part.exposure {
            Exposure::Ground { perimeter_m } => {
                findings.range(at, "perimeter", perimeter_m, SMALLEST, 1e5);
            }
            Exposure::Unheated { reduction } => {
                findings.range(at, "reduction", reduction, 0.0, 1.0);
            }
            Exposure::Outdoor(_) | Exposure::Internal => {}
        }
        if project.construction(part.construction).is_none() {
            findings.add(at, Problem::Missing("construction"));
        }
    }
    for window in &zone.windows {
        findings.range(at, "area", window.area_m2, SMALLEST, ANY_AREA);
        findings.range(at, "height", window.height_m, -50.0, 1000.0);
        findings.range(at, "horizon", window.horizon_deg, 0.0, 89.0);
        if project.window_type(window.window_type).is_none() {
            findings.add(at, Problem::Missing("window_type"));
        }
    }
    for bridge in &zone.thermal_bridges {
        findings.range(at, "psi", bridge.psi_w_mk, -2.0, 10.0);
        findings.range(at, "length", bridge.length_m, 0.0, 1e6);
    }
    let cases = zone
        .schedule
        .iter()
        .map(|r| r.operating_case)
        .chain([zone.operating_case]);
    if cases
        .into_iter()
        .any(|id| project.operating_case(id).is_none())
    {
        findings.add(at, Problem::Missing("operating_case"));
    }
    if zone.schedule.iter().any(|r| {
        !(1..=365).contains(&r.first_day) || !(1..=365).contains(&r.last_day) || r.to_hour > 24
    }) {
        findings.add(at, Problem::OutOfRange("schedule"));
    }
    if zone
        .air_handling_unit
        .is_some_and(|id| project.air_handling_unit(id).is_none())
    {
        findings.add(at, Problem::Missing("air_handling_unit"));
    }
}

fn check_library(project: &Project, findings: &mut Findings) {
    for construction in &project.constructions {
        let at = Place::Construction(construction.id);
        if construction.layers.is_empty() {
            findings.add(at, Problem::NoLayers);
        }
        for layer in &construction.layers {
            findings.range(at, "thickness", layer.thickness_m, SMALLEST, 20.0);
            findings.range(
                at,
                "conductivity",
                layer.material.conductivity_w_mk,
                1e-3,
                500.0,
            );
            findings.range(at, "density", layer.material.density_kg_m3, 0.0, 25_000.0);
            findings.range(
                at,
                "specific_heat",
                layer.material.specific_heat_j_kgk,
                0.0,
                10_000.0,
            );
        }
        findings.range(at, "extra_u", construction.extra_u_w_m2k, 0.0, 5.0);
        findings.range(at, "absorptance", construction.solar_absorptance, 0.0, 1.0);
        findings.range(at, "leakage", construction.leakage_50pa_l_sm2, 0.0, 100.0);
    }
    for window in &project.window_types {
        let at = Place::WindowType(window.id);
        findings.range(at, "u_value", window.u_w_m2k, 0.1, 7.0);
        findings.range(at, "solar_factor", window.solar_factor, 0.0, 1.0);
        findings.range(at, "glazed_share", window.glazed_share, 0.0, 1.0);
        findings.range(at, "leakage", window.leakage_50pa_l_sm2, 0.0, 100.0);
        if let Some(shading) = window.shading {
            findings.range(at, "transmitted_share", shading.transmitted_share, 0.0, 1.0);
        }
    }
    for case in &project.operating_cases {
        let at = Place::OperatingCase(case.id);
        findings.range(at, "heat_to", case.heat_to_c, -30.0, 40.0);
        if let Some(cool_to_c) = case.cool_to_c {
            findings.range(at, "cool_to", cool_to_c, 0.0, 60.0);
            if cool_to_c < case.heat_to_c {
                findings.add(at, Problem::HeatsAboveCooling);
            }
        }
        if let Some(air_out_above_c) = case.air_out_above_c {
            findings.range(at, "air_out_above", air_out_above_c, 0.0, 60.0);
            if air_out_above_c < case.heat_to_c {
                findings.add(at, Problem::HeatsAboveAiring);
            }
        }
        for (field, value) in [
            ("activity_electricity", case.activity_electricity_w_m2),
            ("building_electricity", case.building_electricity_w_m2),
            ("people", case.people_w_m2),
            ("hot_water", case.hot_water_w_m2),
        ] {
            findings.range(at, field, value, 0.0, 10_000.0);
        }
        findings.range(at, "ventilation_share", case.ventilation_share, 0.0, 1.0);
    }
    for unit in &project.air_handling_units {
        let at = Place::AirHandlingUnit(unit.id);
        findings.range(
            at,
            "heat_recovery",
            unit.heat_recovery.unwrap_or(0.0),
            0.0,
            1.0,
        );
        findings.range(at, "supply_fan", unit.supply_fan_kw_per_m3_s, 0.0, 20.0);
        findings.range(at, "exhaust_fan", unit.exhaust_fan_kw_per_m3_s, 0.0, 20.0);
        if let (Some(heat), Some(cool)) = (unit.heat_supply_to_c, unit.cool_supply_to_c)
            && cool < heat
        {
            findings.add(at, Problem::HeatsAboveCooling);
        }
    }
}

fn check_plant(project: &Project, findings: &mut Findings) {
    let plant = &project.plant;
    let at = Place::Plant;
    findings.range(at, "boiler_efficiency", plant.boiler.efficiency, 0.05, 1.2);
    findings.range(at, "circulation_loss", plant.circulation_loss_w, 0.0, 1e7);
    findings.range(
        at,
        "useful_share",
        plant.circulation_loss_useful_share,
        0.0,
        1.0,
    );
    findings.range(
        at,
        "auxiliary_electricity",
        plant.auxiliary_electricity_w,
        0.0,
        1e7,
    );
    findings.range(at, "supply_temperature", plant.supply_c_coldest, 15.0, 95.0);
    findings.range(at, "supply_temperature", plant.supply_c_warmest, 15.0, 95.0);
    findings.range(at, "hot_water_temperature", plant.hot_water_c, 30.0, 95.0);
    if let Some(pump) = &plant.heat_pump {
        findings.range(at, "heat_pump_power", pump.rated_heat_w, 1.0, 1e8);
        findings.range(at, "heat_pump_cop", pump.rated_cop, 1.0, 15.0);
        if let HeatSource::ExhaustAir { coldest_c } = pump.source {
            findings.range(at, "coldest_exhaust", coldest_c, -20.0, 20.0);
        }
    }
    if let Some(collector) = plant.solar_collector {
        findings.range(at, "collector_area", collector.area_m2, 0.0, ANY_AREA);
        findings.range(
            at,
            "collector_efficiency",
            collector.zero_loss_efficiency,
            0.0,
            1.0,
        );
        findings.range(at, "collector_loss", collector.loss_w_m2k, 0.0, 50.0);
        findings.range(at, "tank", collector.tank_l, 1.0, 1e8);
    }
    if let Some(cells) = plant.solar_cells {
        findings.range(at, "cell_power", cells.peak_power_w, 0.0, 1e9);
        findings.range(at, "performance_ratio", cells.performance_ratio, 0.0, 1.0);
    }
}

/// Everything that stops the project from being calculated. Empty when it is ready.
pub fn validate(project: &Project) -> Vec<Finding> {
    let mut findings = Findings::default();
    if project.zones.is_empty() {
        findings.add(Place::Project, Problem::NoZones);
    }
    findings.unique(project.zones.iter().map(|z| z.id), Place::Zone);
    findings.unique(
        project.constructions.iter().map(|c| c.id),
        Place::Construction,
    );
    findings.unique(project.window_types.iter().map(|w| w.id), Place::WindowType);
    findings.unique(
        project.operating_cases.iter().map(|c| c.id),
        Place::OperatingCase,
    );
    findings.unique(
        project.air_handling_units.iter().map(|a| a.id),
        Place::AirHandlingUnit,
    );
    findings.range(Place::Site, "wind_share", project.site.wind_share, 0.0, 2.0);
    findings.range(
        Place::Site,
        "ground_reflectance",
        project.site.ground_reflectance,
        0.0,
        1.0,
    );
    findings.range(
        Place::Site,
        "ground_conductivity",
        project.site.ground_conductivity_w_mk,
        0.1,
        10.0,
    );
    check_library(project, &mut findings);
    for zone in &project.zones {
        check_zone(project, zone, &mut findings);
    }
    check_plant(project, &mut findings);
    findings.0
}
