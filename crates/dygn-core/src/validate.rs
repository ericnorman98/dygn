//! Checks a project before it is calculated. Past this point the engine relies on its values.

use crate::climate::{Climate, Reading, Weather};
use crate::compliance::{COLDEST_COUNTED_C, ComplianceError, Envelope, typical_use};
use crate::model::{CoolingSource, EnergyCarrier, Exposure, HeatSource, Id, Level, Project, Zone};
use crate::simulate::SimulationError;
use crate::solar::Orientation;
use crate::{HOURS_PER_YEAR, MONTH_DAYS};

/// EPW dates can come from different reference years, but they must form one local calendar.
pub(crate) fn epw_calendar(rows: usize) -> Option<impl Iterator<Item = (usize, usize, usize)>> {
    let mut months = MONTH_DAYS;
    if rows == HOURS_PER_YEAR + 24 {
        months[1] = 29;
    } else if rows != HOURS_PER_YEAR {
        return None;
    }
    Some(months.into_iter().enumerate().flat_map(|(month, days)| {
        (1..=days).flat_map(move |day| (1..=24).map(move |hour| (month + 1, day, hour)))
    }))
}

/// Hourly files use either 0 or 60 for the end of the hour, consistently within a file.
pub(crate) fn epw_timestamp(
    [month, day, hour, minute]: [f64; 4],
    expected: (usize, usize, usize),
    end_minute: &mut Option<f64>,
) -> Result<(), String> {
    let (m, d, h) = expected;
    if [month, day, hour] != [m as f64, d as f64, h as f64] {
        return Err(format!(
            "expected month {m}, day {d}, hour {h} in hourly data"
        ));
    }
    if !matches!(minute, 0.0 | 60.0) || minute != *end_minute.get_or_insert(minute) {
        return Err("inconsistent or invalid end minute in hourly data".to_owned());
    }
    Ok(())
}

/// EPW data dictionary. Numeric missing codes (99.9, 999, 9999) are not observations.
/// Check the raw row before averaging radiation, and also cover direct callers of simulate.
pub(crate) fn weather(hour: &Weather) -> Result<(), Reading> {
    const RADIATION_W_M2: std::ops::Range<f64> = 0.0..9999.0;
    let checks = [
        (
            Reading::Temperature,
            (-70.0..=70.0).contains(&hour.temperature_c),
        ),
        (
            Reading::WindSpeed,
            (0.0..=40.0).contains(&hour.wind_speed_m_s),
        ),
        (
            Reading::WindDirection,
            (0.0..=360.0).contains(&hour.wind_direction_deg),
        ),
        (
            Reading::GlobalRadiation,
            RADIATION_W_M2.contains(&hour.global_horizontal_w_m2),
        ),
        (
            Reading::DirectRadiation,
            RADIATION_W_M2.contains(&hour.direct_normal_w_m2),
        ),
    ];
    match checks.into_iter().find(|(_, is_possible)| !is_possible) {
        Some((reading, _)) => Err(reading),
        None => Ok(()),
    }
}

/// No country keeps its clocks further than this from the sun.
const LARGEST_SOLAR_OFFSET_H: f64 = 3.5;

pub(crate) fn climate_site(climate: &Climate) -> Result<(), &'static str> {
    if !(-90.0..=90.0).contains(&climate.latitude_deg)
        || !(-180.0..=180.0).contains(&climate.longitude_deg)
        || !(-12.0..=14.0).contains(&climate.utc_offset_h)
    {
        return Err("invalid location or UTC offset");
    }
    // The sun would stand in the wrong place: a minus sign is missing, or the zone is another's.
    let ahead_h = climate.utc_offset_h - climate.longitude_deg / 15.0;
    let ahead_h = (ahead_h + 12.0).rem_euclid(24.0) - 12.0;
    if ahead_h.abs() > LARGEST_SOLAR_OFFSET_H {
        return Err("the UTC offset doesn't belong to the longitude");
    }
    Ok(())
}

/// Public callers can construct or edit the climate after reading a file.
pub(crate) fn for_simulation(project: &Project, climate: &Climate) -> Result<(), SimulationError> {
    let findings = validate(project);
    if !findings.is_empty() {
        return Err(SimulationError::InvalidProject(findings));
    }
    if climate.hours.len() != HOURS_PER_YEAR {
        return Err(SimulationError::IncompleteClimate(climate.hours.len()));
    }
    climate_site(climate).map_err(SimulationError::InvalidClimate)?;
    for (hour, observation) in climate.hours.iter().enumerate() {
        weather(observation)
            .map_err(|reading| SimulationError::InvalidWeather { hour, reading })?;
    }
    Ok(())
}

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

#[derive(Clone, Debug, PartialEq)]
pub enum Problem {
    /// The value of the named field is outside what is possible, in the unit of the model.
    OutOfRange {
        field: &'static str,
        min: f64,
        max: f64,
    },
    /// The named reference points to something that doesn't exist.
    Missing(&'static str),
    NoZones,
    NoEnvelope,
    NonPositiveLoss,
    NoCoolingSource,
    InvalidSchedule,
    InvalidRating,
    ImpossibleCop,
    /// The radiators would get colder water in colder weather.
    ReversedSupplyCurve,
    NoLayers,
    DuplicateId,
    HeatsAboveCooling,
    HeatsAboveAiring,
}

/// A row in one of the tables of a place: a layer, a surface, a window or a time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub index: usize,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub place: Place,
    pub row: Option<Row>,
    pub problem: Problem,
}

#[derive(Default)]
struct Findings {
    found: Vec<Finding>,
    /// The row that is being checked now.
    row: Option<Row>,
}

impl Findings {
    fn add(&mut self, place: Place, problem: Problem) {
        let finding = Finding {
            place,
            row: self.row.clone(),
            problem,
        };
        if !self.found.contains(&finding) {
            self.found.push(finding);
        }
    }

    /// Checks each row of a table, so that what is found says which row it is in.
    fn rows<T>(&mut self, rows: &[T], name: fn(&T) -> &str, mut check: impl FnMut(&mut Self, &T)) {
        for (index, row) in rows.iter().enumerate() {
            self.row = Some(Row {
                index,
                name: name(row).to_owned(),
            });
            check(self, row);
        }
        self.row = None;
    }

    /// `NaN` is never within a range, so it is reported too.
    fn range(&mut self, place: Place, field: &'static str, value: f64, min: f64, max: f64) {
        if !(min..=max).contains(&value) {
            self.add(place, Problem::OutOfRange { field, min, max });
        }
    }

    fn orientation(&mut self, place: Place, orientation: Orientation) {
        self.range(place, "azimuth", orientation.azimuth_deg, 0.0, 360.0);
        self.range(place, "tilt", orientation.tilt_deg, 0.0, 180.0);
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
    findings.rows(
        &zone.parts,
        |part| &part.name,
        |findings, part| {
            findings.range(at, "area", part.area_m2, SMALLEST, ANY_AREA);
            findings.range(at, "height", part.height_m, -50.0, 1000.0);
            match part.exposure {
                Exposure::Ground { perimeter_m } => {
                    findings.range(at, "perimeter", perimeter_m, SMALLEST, 1e5);
                }
                Exposure::Unheated { reduction } => {
                    findings.range(at, "reduction", reduction, 0.0, 1.0);
                }
                Exposure::Outdoor(orientation) => findings.orientation(at, orientation),
                Exposure::Internal => {}
            }
            if project.construction(part.construction).is_none() {
                findings.add(at, Problem::Missing("construction"));
            }
        },
    );
    findings.rows(
        &zone.windows,
        |window| &window.name,
        |findings, window| {
            findings.orientation(at, window.orientation);
            findings.range(at, "area", window.area_m2, SMALLEST, ANY_AREA);
            findings.range(at, "height", window.height_m, -50.0, 1000.0);
            findings.range(at, "horizon", window.horizon_deg, 0.0, 89.0);
            if project.window_type(window.window_type).is_none() {
                findings.add(at, Problem::Missing("window_type"));
            }
        },
    );
    findings.rows(
        &zone.thermal_bridges,
        |bridge| &bridge.name,
        |findings, bridge| {
            findings.range(at, "psi", bridge.psi_w_mk, -2.0, 10.0);
            findings.range(at, "length", bridge.length_m, 0.0, 1e6);
        },
    );
    let cases = zone
        .schedule
        .iter()
        .map(|r| r.operating_case)
        .chain([zone.operating_case]);
    // Unused templates (e.g. the office case in the house library) do not need a plant.
    for id in cases {
        match project.operating_case(id) {
            None => findings.add(at, Problem::Missing("operating_case")),
            Some(case) if case.cool_to_c.is_some() && project.plant.cooling.is_none() => {
                findings.add(Place::Plant, Problem::NoCoolingSource);
            }
            Some(_) => {}
        }
    }
    findings.rows(
        &zone.schedule,
        |_| "",
        |findings, r| {
            if !(1..=365).contains(&r.first_day)
                || !(1..=365).contains(&r.last_day)
                || r.from_hour >= r.to_hour
                || r.to_hour > 24
                || !(0..365).any(|day| r.applies_in_typical_year(day, r.from_hour))
            {
                findings.add(at, Problem::InvalidSchedule);
            }
        },
    );
    if let Some(id) = zone.air_handling_unit {
        match project.air_handling_unit(id) {
            None => findings.add(at, Problem::Missing("air_handling_unit")),
            Some(unit)
                if unit.cool_supply_to_c.is_some()
                    && zone.supply_air_l_s > 0.0
                    && project.plant.cooling.is_none() =>
            {
                findings.add(Place::Plant, Problem::NoCoolingSource);
            }
            Some(_) => {}
        }
    }
}

fn check_library(project: &Project, findings: &mut Findings) {
    for construction in &project.constructions {
        let at = Place::Construction(construction.id);
        if construction.layers.is_empty() {
            findings.add(at, Problem::NoLayers);
        }
        findings.rows(
            &construction.layers,
            |layer| &layer.material.name,
            |findings, layer| {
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
            },
        );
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
            findings.range(
                at,
                "above_irradiance",
                shading.above_irradiance_w_m2,
                0.0,
                10_000.0,
            );
            findings.range(at, "above_indoor", shading.above_indoor_c, -70.0, 95.0);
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
        findings.range(at, "coldest_exhaust", unit.coldest_exhaust_c, -70.0, 95.0);
        if let Some(heat) = unit.heat_supply_to_c {
            findings.range(at, "heat_supply_to", heat, -70.0, 95.0);
        }
        if let Some(cool) = unit.cool_supply_to_c {
            findings.range(at, "cool_supply_to", cool, -70.0, 95.0);
        }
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
    if plant.boiler.carrier == EnergyCarrier::DistrictCooling {
        findings.add(at, Problem::Missing("boiler_carrier"));
    }
    if let Some(CoolingSource::Chiller { cop }) = plant.cooling {
        findings.range(at, "chiller_cop", cop, 0.1, 30.0);
    }
    let max_efficiency = match plant.boiler.carrier {
        // A condensing boiler can be rated against the lower heating value of the fuel.
        EnergyCarrier::FossilFuel | EnergyCarrier::RenewableFuel => 1.2,
        _ => 1.0,
    };
    findings.range(
        at,
        "boiler_efficiency",
        plant.boiler.efficiency,
        0.05,
        max_efficiency,
    );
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
    if plant.supply_c_warmest > plant.supply_c_coldest {
        findings.add(at, Problem::ReversedSupplyCurve);
    }
    findings.range(at, "hot_water_temperature", plant.hot_water_c, 30.0, 95.0);
    if let Some(pump) = &plant.heat_pump {
        findings.range(at, "heat_pump_power", pump.rated_heat_w, 1.0, 1e8);
        findings.range(at, "heat_pump_cop", pump.rated_cop, 1.0, 15.0);
        findings.range(at, "rated_source", pump.rated_source_c, -70.0, 95.0);
        findings.range(at, "rated_supply", pump.rated_supply_c, 0.0, 95.0);
        if pump.rated_source_c >= pump.rated_supply_c {
            findings.add(at, Problem::InvalidRating);
        } else if pump.rated_cop > crate::systems::carnot(pump.rated_source_c, pump.rated_supply_c)
        {
            findings.add(at, Problem::ImpossibleCop);
        }
        if let HeatSource::Ground { brine_c } = pump.source {
            findings.range(at, "brine", brine_c, -70.0, 95.0);
        }
        if let HeatSource::ExhaustAir { coldest_c } = pump.source {
            findings.range(at, "coldest_exhaust", coldest_c, -20.0, 20.0);
        }
    }
    if let Some(collector) = plant.solar_collector {
        findings.orientation(at, collector.orientation);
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
        findings.orientation(at, cells.orientation);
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
    for (field, share) in [
        (
            "outdoor_air_deduction",
            project.deductions.outdoor_air_share,
        ),
        ("hot_water_deduction", project.deductions.hot_water_share),
    ] {
        findings.range(Place::Plant, field, share, 0.0, 0.9);
    }
    // Only form U-values after validating layers, areas and references. An internal zone can
    // have no external surfaces, or only border on space as warm as itself. The building as a
    // whole must have an envelope that loses heat.
    if findings.found.is_empty() {
        for zone in &project.zones {
            let envelope = Envelope::of(project, std::slice::from_ref(zone));
            if zone.parts.is_empty() && zone.windows.is_empty() {
                findings.add(Place::Zone(zone.id), Problem::NoEnvelope);
            } else if envelope.loss_w_k < 0.0 {
                findings.add(Place::Zone(zone.id), Problem::NonPositiveLoss);
            }
        }
        let building = Envelope::of(project, &project.zones);
        if findings.found.is_empty() && building.loss_w_k <= 0.0 {
            let problem = if building.area_m2 > 0.0 {
                Problem::NonPositiveLoss
            } else {
                Problem::NoEnvelope
            };
            findings.add(Place::Zone(project.zones[0].id), problem);
        }
    }
    findings.found
}

/// Check the original references and schedules before a typical-use run can replace them.
/// These conditions do not prevent an operational energy calculation.
pub(crate) fn for_compliance(
    project: &Project,
    level: Option<Level>,
) -> Result<Level, ComplianceError> {
    let findings = validate(project);
    if !findings.is_empty() {
        return Err(SimulationError::InvalidProject(findings).into());
    }
    let level = level.ok_or(ComplianceError::NoLevel)?;
    // BFS 2026:9, chapter 1, section 3.
    if project.floor_area_m2() < 50.0 {
        return Err(ComplianceError::BelowMinimumArea);
    }
    let mut any_counted = false;
    for zone in &project.zones {
        let cases = std::iter::once(zone.operating_case)
            .chain(zone.schedule.iter().map(|rule| rule.operating_case));
        let warmest_c = cases
            .filter_map(|id| Some(project.operating_case(id)?.heat_to_c))
            .fold(f64::NEG_INFINITY, f64::max);
        if warmest_c <= COLDEST_COUNTED_C {
            return Err(ComplianceError::TooColdToCount(zone.name.clone()));
        }
        let Some(use_) = typical_use(zone.category) else {
            continue;
        };
        any_counted = true;
        if zone.supply_air_l_s == 0.0 && zone.exhaust_air_l_s == 0.0 {
            return Err(ComplianceError::NoAirFlow(zone.name.clone()));
        }
        if zone.mean_building_electricity_w_m2(project) > use_.internal_load_w_m2 + 1e-9 {
            return Err(ComplianceError::ExcessBuildingGains(zone.name.clone()));
        }
    }
    if !any_counted {
        return Err(ComplianceError::NothingCounted);
    }
    Ok(level)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::example_house;
    use crate::model::{CoolingSource, EnergyCarrier, ScheduleRule};

    fn is_out_of_range(project: &Project, at: Place, name: &str) -> bool {
        validate(project).iter().any(|finding| {
            finding.place == at
                && matches!(finding.problem, Problem::OutOfRange { field, .. } if field == name)
        })
    }

    #[test]
    fn a_finding_names_its_row_and_what_is_possible() {
        let mut project = example_house();
        project.zones[0].windows[2].area_m2 = -3.0;
        let name = project.zones[0].windows[2].name.clone();
        assert_eq!(
            validate(&project),
            [Finding {
                place: Place::Zone(1),
                row: Some(Row { index: 2, name }),
                problem: Problem::OutOfRange {
                    field: "area",
                    min: SMALLEST,
                    max: ANY_AREA,
                },
            }]
        );
    }

    #[test]
    fn radiators_must_not_get_colder_water_in_colder_weather() {
        let mut project = example_house();
        project.plant.supply_c_coldest = 25.0;
        project.plant.supply_c_warmest = 35.0;
        assert_eq!(validate(&project)[0].problem, Problem::ReversedSupplyCurve);
        project.plant.supply_c_warmest = 25.0;
        assert!(validate(&project).is_empty());
    }

    #[test]
    fn cooling_needs_a_source_only_when_used() {
        let mut project = example_house();
        // The unused office case has cooling. The house itself does not.
        assert!(validate(&project).is_empty());
        project.zones[0].schedule.push(ScheduleRule {
            operating_case: 2,
            first_day: 1,
            last_day: 365,
            weekdays: [true; 7],
            from_hour: 8,
            to_hour: 17,
        });
        assert!(!validate(&project).is_empty());
        project.plant.cooling = Some(CoolingSource::DistrictCooling);
        assert!(validate(&project).is_empty());
    }

    #[test]
    fn a_supply_cooling_coil_also_needs_a_source() {
        let mut project = example_house();
        project.air_handling_units[0].cool_supply_to_c = Some(18.0);
        assert!(!validate(&project).is_empty());
        project.zones[0].air_handling_unit = None;
        assert!(validate(&project).is_empty());
    }

    #[test]
    fn only_a_finite_positive_chiller_cop_can_be_used_as_a_divisor() {
        let mut project = example_house();
        for cop in [0.0, -1.0, 350.0, f64::NAN, f64::INFINITY] {
            project.plant.cooling = Some(CoolingSource::Chiller { cop });
            assert!(
                is_out_of_range(&project, Place::Plant, "chiller_cop"),
                "{cop}"
            );
        }
    }

    #[test]
    fn district_cooling_is_not_a_boiler_fuel() {
        let mut project = example_house();
        project.plant.boiler.carrier = EnergyCarrier::DistrictCooling;
        assert!(!validate(&project).is_empty());
    }

    #[test]
    fn inactive_and_backwards_schedule_intervals_are_reported() {
        let mut project = example_house();
        for (from_hour, to_hour, enabled) in
            [(22, 6, true), (9, 9, true), (24, 24, true), (0, 24, false)]
        {
            project.zones[0].schedule = vec![ScheduleRule {
                operating_case: 3,
                first_day: 355,
                last_day: 10,
                weekdays: [enabled; 7],
                from_hour,
                to_hour,
            }];
            assert!(!validate(&project).is_empty(), "{from_hour}..{to_hour}");
        }
        let rule = &mut project.zones[0].schedule[0];
        rule.weekdays = [true; 7];
        assert!(validate(&project).is_empty());
    }

    #[test]
    fn a_short_schedule_needs_a_weekday_that_occurs_between_its_dates() {
        let mut project = example_house();
        // The typical year starts and ends on Monday. Neither day is a Tuesday.
        for first_day in [1, 365] {
            project.zones[0].schedule = vec![ScheduleRule {
                operating_case: 3,
                first_day,
                last_day: 1,
                weekdays: [false, true, false, false, false, false, false],
                from_hour: 8,
                to_hour: 18,
            }];
            assert_eq!(validate(&project)[0].problem, Problem::InvalidSchedule);
            // Including 2 January gives the rule ten hours in either period.
            project.zones[0].schedule[0].last_day = 2;
            assert!(validate(&project).is_empty());
            let zone = &project.zones[0];
            assert_eq!(
                (0..HOURS_PER_YEAR)
                    .filter(|&h| zone.case_at(h) == 3)
                    .count(),
                10
            );
        }
    }

    #[test]
    fn each_invalid_orientation_and_control_is_located() {
        let mut project = example_house();
        project.zones[0].windows[0].orientation.tilt_deg = 181.0;
        project.window_types[1]
            .shading
            .as_mut()
            .unwrap()
            .above_irradiance_w_m2 = -1.0;
        project.plant.heat_pump.as_mut().unwrap().rated_source_c = f64::NAN;
        project.air_handling_units[0].heat_supply_to_c = Some(f64::INFINITY);
        for (place, field) in [
            (Place::Zone(1), "tilt"),
            (Place::WindowType(2), "above_irradiance"),
            (Place::Plant, "rated_source"),
            (Place::AirHandlingUnit(1), "heat_supply_to"),
        ] {
            assert!(is_out_of_range(&project, place, field), "{field}");
        }
    }

    #[test]
    fn a_missing_envelope_cannot_give_a_perfect_mean_u() {
        let mut project = example_house();
        let zone = &mut project.zones[0];
        zone.parts.retain(|p| p.exposure == Exposure::Internal);
        zone.windows.clear();
        zone.thermal_bridges.clear();
        assert!(!validate(&project).is_empty());
    }

    #[test]
    fn negative_bridges_are_possible_but_cannot_reverse_the_total_heat_loss() {
        let mut project = example_house();
        project.zones[0].thermal_bridges[0].psi_w_mk = -0.02;
        assert!(validate(&project).is_empty());
        let bridge = &mut project.zones[0].thermal_bridges[0];
        bridge.psi_w_mk = -1.0;
        bridge.length_m = 120.0;
        assert!(!validate(&project).is_empty());
    }

    #[test]
    fn an_inner_zone_may_border_only_on_space_as_warm_as_itself() {
        let mut project = example_house();
        let mut inner = project.zones[0].clone();
        inner.id = 2;
        inner.windows.clear();
        inner.thermal_bridges.clear();
        inner.parts.truncate(1);
        inner.parts[0].exposure = Exposure::Unheated { reduction: 0.0 };
        project.zones.push(inner);
        assert!(validate(&project).is_empty());
        // The building as a whole must still lose heat to somewhere.
        project.zones.remove(0);
        assert!(validate(&project).contains(&Finding {
            place: Place::Zone(2),
            row: None,
            problem: Problem::NonPositiveLoss,
        }));
    }

    #[test]
    fn direct_electric_and_district_heat_cannot_deliver_more_than_they_buy() {
        let mut project = example_house();
        project.plant.heat_pump = None;
        for carrier in [EnergyCarrier::Electricity, EnergyCarrier::DistrictHeating] {
            project.plant.boiler.carrier = carrier;
            project.plant.boiler.efficiency = 1.0;
            assert!(validate(&project).is_empty());
            project.plant.boiler.efficiency = 1.2;
            assert!(is_out_of_range(&project, Place::Plant, "boiler_efficiency"));
        }
    }

    #[test]
    fn a_heat_pump_cannot_outperform_its_ideal_cycle_at_the_rating_point() {
        let mut project = example_house();
        let pump = project.plant.heat_pump.as_mut().unwrap();
        pump.rated_source_c = 0.0;
        pump.rated_supply_c = 55.0;
        // The ideal cycle between these temperatures has a COP just below 6.
        pump.rated_cop = 8.0;
        assert!(!validate(&project).is_empty());
        project.plant.heat_pump.as_mut().unwrap().rated_cop = 3.0;
        assert!(validate(&project).is_empty());
    }
}
