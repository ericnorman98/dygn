//! Checks a project before it is calculated. Past this point the engine relies on its values.

use crate::climate::{Climate, Reading, Weather};
use crate::compliance::{COLDEST_COUNTED_C, ComplianceError, Envelope, typical_use};
use crate::model::{
    Boreholes, CoolingSource, Detail, EnergyCarrier, Exposure, Fill, FreeCoolingSource, HeatPump,
    HeatSource, Id, Level, Material, Measured, Prices, Project, Shade, Zone,
};
use crate::resolve::{with_all_areas, with_areas};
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
        (
            Reading::Humidity,
            hour.relative_humidity
                .is_none_or(|share| (0.0..=1.1).contains(&share)),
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
pub(crate) fn for_simulation(checked: &Project, climate: &Climate) -> Result<(), SimulationError> {
    project(checked)?;
    if climate.hours.len() != HOURS_PER_YEAR {
        return Err(SimulationError::IncompleteClimate(climate.hours.len()));
    }
    climate_site(climate).map_err(SimulationError::InvalidClimate)?;
    for (hour, observation) in climate.hours.iter().enumerate() {
        weather(observation)
            .map_err(|reading| SimulationError::InvalidWeather { hour, reading })?;
    }
    if checked.needs_humidity() && !climate.knows_humidity() {
        return Err(SimulationError::UnknownHumidity);
    }
    Ok(())
}

fn without(findings: Vec<Finding>) -> Result<(), SimulationError> {
    if findings.is_empty() {
        Ok(())
    } else {
        Err(SimulationError::InvalidProject(findings))
    }
}

pub(crate) fn project(project: &Project) -> Result<(), SimulationError> {
    without(validate(project))
}

/// Checks a project again when the thermal bridges of its details are known.
pub(crate) fn losses(project: &Project) -> Result<(), SimulationError> {
    let mut findings = Findings::default();
    check_envelope(project, &mut findings);
    without(findings.found)
}

/// Where a problem is, so that the interface can take the user there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Site,
    Construction(Id),
    WindowType(Id),
    Shade(Id),
    OperatingCase(Id),
    AirHandlingUnit(Id),
    Detail(Id),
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
    /// The named reference points to something that doesn't exist, or nothing has been entered yet.
    Missing(&'static str),
    NoZones,
    NoEnvelope,
    NonPositiveLoss,
    NoCoolingSource,
    /// A time with a date that doesn't exist.
    ImpossibleDates,
    /// A time that ends before it starts, or after midnight.
    ImpossibleHours,
    /// None of the chosen weekdays is between the dates.
    WeekdayOutsideDates,
    InvalidRating,
    ImpossibleCop,
    /// The radiators would get colder water in colder weather.
    ReversedSupplyCurve,
    NoLayers,
    DuplicateId,
    /// The flow would rise in a cooler room.
    ReversedBoost,
    /// A window sits in something that isn't an outer wall or a roof.
    WindowNotOutdoors,
    /// It begins and ends in the same direction.
    ObstacleWithoutWidth,
    /// A wall or an air flow between a zone and itself.
    ToItself,
    HeatsAboveCooling,
    HeatsAboveAiring,
    /// Air can't be cooled below the temperature of the surface that cools it.
    CoolerTooWarm,
    ReversedClothing,
    /// The same energy carrier has two prices.
    PricedTwice,
}

/// A row in one of the tables of a place: a layer, a surface, a window or a time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// Several tables of a place can have a field with the same name.
    pub table: &'static str,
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
    fn rows<T>(
        &mut self,
        table: &'static str,
        rows: &[T],
        name: fn(&T) -> &str,
        mut check: impl FnMut(&mut Self, &T),
    ) {
        for (index, row) in rows.iter().enumerate() {
            self.row(table, index, name(row), |findings| check(findings, row));
        }
    }

    fn row(
        &mut self,
        table: &'static str,
        index: usize,
        name: &str,
        check: impl FnOnce(&mut Self),
    ) {
        self.row = Some(Row {
            table,
            index,
            name: name.to_owned(),
        });
        check(self);
        self.row = None;
    }

    /// `NaN` is never within a range, so it is reported too.
    fn range(&mut self, place: Place, field: &'static str, value: f64, min: f64, max: f64) {
        if !(min..=max).contains(&value) {
            self.add(place, Problem::OutOfRange { field, min, max });
        }
    }

    /// A size that a new row or zone starts without. Zero is then no value but a missing one.
    fn size(&mut self, place: Place, field: &'static str, value: f64, min: f64, max: f64) {
        if value == 0.0 {
            self.add(place, Problem::Missing(field));
        } else {
            self.range(place, field, value, min, max);
        }
    }

    fn conductivity(&mut self, place: Place, material: &Material) {
        let value = material.conductivity_w_mk;
        self.range(place, "conductivity", value, 1e-3, 500.0);
    }

    fn orientation(&mut self, place: Place, orientation: Orientation) {
        self.range(place, "azimuth", orientation.azimuth_deg, 0.0, 360.0);
        self.range(place, "tilt", orientation.tilt_deg, 0.0, 180.0);
    }

    /// A zone that `zone` shares a wall or air with.
    fn other_zone(&mut self, project: &Project, zone: &Zone, id: Id) {
        let at = Place::Zone(zone.id);
        if id == zone.id {
            self.add(at, Problem::ToItself);
        } else if project.zone_index(id).is_none() {
            self.add(at, Problem::Missing("zone"));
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
/// Also for the opening that is shaded, such as a glazed front.
const LARGEST_SHADE_M: f64 = 1000.0;
/// Water at this temperature hardly cools anything, and the coldest typical use is 23 °C.
const WARMEST_COOLER_C: f64 = 20.0;

/// The areas as they were typed in or measured, and then the parts without their windows.
fn check_areas(zone: &Zone, findings: &mut Findings) {
    let at = Place::Zone(zone.id);
    let before = findings.found.len();
    findings.rows(
        "measures",
        &zone.measures,
        |_| "",
        |findings, measure| {
            findings.range(at, "count", measure.count, -1e4, 1e4);
            findings.size(at, "width_m", measure.width_m, SMALLEST, 1e4);
            findings.size(at, "height_m", measure.height_m, SMALLEST, 1e4);
            let is_there = match measure.of {
                Measured::Floor => true,
                Measured::Part(index) => index < zone.parts.len(),
                Measured::Window(index) => index < zone.windows.len(),
            };
            if !is_there {
                findings.add(at, Problem::Missing("measured"));
            }
        },
    );
    findings.rows(
        "windows",
        &zone.windows,
        |window| &window.name,
        |findings, window| match window.sits_in.map(|part| zone.parts.get(part)) {
            Some(None) => findings.add(at, Problem::Missing("sits_in")),
            Some(Some(part)) if !matches!(part.exposure, Exposure::Outdoor(_)) => {
                findings.add(at, Problem::WindowNotOutdoors);
            }
            Some(Some(_)) | None => {}
        },
    );
    if findings.found.len() > before {
        return;
    }
    let mut whole = zone.clone();
    for window in &mut whole.windows {
        window.sits_in = None;
    }
    let whole = with_areas(&whole);
    findings.size(at, "floor_area", whole.floor_area_m2, 1.0, ANY_AREA);
    findings.rows(
        "windows",
        &whole.windows,
        |window| &window.name,
        |findings, window| findings.size(at, "area", window.area_m2, SMALLEST, ANY_AREA),
    );
    findings.rows(
        "parts",
        &whole.parts,
        |part| &part.name,
        |findings, part| findings.size(at, "area", part.area_m2, SMALLEST, ANY_AREA),
    );
    if findings.found.len() > before {
        return;
    }
    findings.rows(
        "parts",
        &with_areas(zone).parts,
        |part| &part.name,
        // Nothing is left of a wall that is all glass.
        |findings, part| findings.range(at, "net_area", part.area_m2, 0.0, ANY_AREA),
    );
}

fn check_zone(project: &Project, zone: &Zone, findings: &mut Findings) {
    let at = Place::Zone(zone.id);
    check_areas(zone, findings);
    findings.size(at, "air_volume", zone.air_volume_m3, 1.0, 1e7);
    findings.range(at, "storeys", f64::from(zone.storeys), 1.0, 200.0);
    findings.range(at, "supply_air", zone.supply_air_l_s, 0.0, 1e6);
    findings.range(at, "exhaust_air", zone.exhaust_air_l_s, 0.0, 1e6);
    for (field, limit) in [
        ("max_heating", zone.max_heating_w),
        ("max_cooling", zone.max_cooling_w),
    ] {
        findings.range(at, field, limit.unwrap_or(0.0), 0.0, 1e9);
    }
    if let Some(surface_c) = zone.cooler_surface_c {
        findings.range(at, "cooler_surface", surface_c, 0.0, WARMEST_COOLER_C);
    }
    if let Some(humidifier) = zone.humidifier {
        let lowest = humidifier.lowest_relative_humidity;
        findings.range(at, "lowest_humidity", lowest, 0.05, 0.7);
    }
    findings.rows(
        "parts",
        &zone.parts,
        |part| &part.name,
        |findings, part| {
            findings.range(at, "height", part.height_m, -50.0, 1000.0);
            match part.exposure {
                Exposure::Ground { perimeter_m } => {
                    findings.size(at, "perimeter", perimeter_m, SMALLEST, 1e5);
                }
                Exposure::Unheated { reduction } => {
                    findings.range(at, "reduction", reduction, 0.0, 1.0);
                }
                Exposure::Outdoor(orientation) => findings.orientation(at, orientation),
                Exposure::Internal => {}
                Exposure::Zone { id } => findings.other_zone(project, zone, id),
            }
            if project.construction(part.construction).is_none() {
                findings.add(at, Problem::Missing("construction"));
            }
        },
    );
    findings.rows(
        "windows",
        &zone.windows,
        |window| &window.name,
        |findings, window| {
            findings.orientation(at, window.orientation);
            findings.range(at, "height", window.height_m, -50.0, 1000.0);
            findings.range(at, "horizon", window.horizon_deg, 0.0, 89.0);
            if project.window_type(window.window_type).is_none() {
                findings.add(at, Problem::Missing("window_type"));
            }
            if window.shade.is_some_and(|id| project.shade(id).is_none()) {
                findings.add(at, Problem::Missing("shade"));
            }
        },
    );
    findings.rows(
        "thermal_bridges",
        &zone.thermal_bridges,
        |bridge| &bridge.name,
        |findings, bridge| {
            match bridge.detail {
                None => findings.range(at, "psi", bridge.psi_w_mk, -2.0, 10.0),
                Some(id) if project.detail(id).is_none() => {
                    findings.add(at, Problem::Missing("detail"));
                }
                Some(_) => {}
            }
            findings.size(at, "length", bridge.length_m, 0.0, 1e6);
        },
    );
    for (index, air) in zone.air_from.iter().enumerate() {
        let from = project
            .zone_index(air.zone)
            .map(|from| &project.zones[from]);
        let name = from.map_or("", |from| &from.name);
        findings.row("air_from", index, name, |findings| {
            findings.range(at, "air_from", air.flow_l_s, 0.0, 1e5);
            findings.other_zone(project, zone, air.zone);
        });
    }
    if let Some(boost) = zone.boost {
        findings.range(at, "boost_share", boost.largest_share, 1.0, 10.0);
        findings.range(at, "boost_from", boost.from_c, 5.0, 60.0);
        findings.range(at, "boost_to", boost.to_c, 5.0, 60.0);
        if boost.from_c >= boost.to_c {
            findings.add(at, Problem::ReversedBoost);
        }
    }
    // Unused templates (e.g. the office case in the house library) do not need a plant.
    for id in zone.case_ids() {
        match project.operating_case(id) {
            None => findings.add(at, Problem::Missing("operating_case")),
            Some(case) if case.cool_to_c.is_some() && project.plant.cooling.is_none() => {
                findings.add(Place::Plant, Problem::NoCoolingSource);
            }
            Some(case)
                if zone
                    .cooler_surface_c
                    .is_some_and(|surface_c| case.cool_to_c.is_some_and(|to| to <= surface_c)) =>
            {
                findings.add(at, Problem::CoolerTooWarm);
            }
            Some(_) => {}
        }
    }
    findings.rows(
        "schedule",
        &zone.schedule,
        |_| "",
        |findings, r| {
            let days = 1..=365;
            let problem = if !days.contains(&r.first_day) || !days.contains(&r.last_day) {
                Some(Problem::ImpossibleDates)
            } else if r.from_hour >= r.to_hour || r.to_hour > 24 {
                Some(Problem::ImpossibleHours)
            } else if !(0..365).any(|day| r.applies(day, usize::from(day % 7), r.from_hour)) {
                Some(Problem::WeekdayOutsideDates)
            } else {
                None
            };
            if let Some(problem) = problem {
                findings.add(at, problem);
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
            "layers",
            &construction.layers,
            |layer| &layer.material.name,
            |findings, layer| {
                findings.size(at, "thickness", layer.thickness_m, SMALLEST, 20.0);
                findings.conductivity(at, &layer.material);
                findings.range(at, "density", layer.material.density_kg_m3, 0.0, 25_000.0);
                findings.range(
                    at,
                    "specific_heat",
                    layer.material.specific_heat_j_kgk,
                    0.0,
                    10_000.0,
                );
                if let Some(heated_w_m2) = layer.heated_w_m2 {
                    findings.range(at, "heated", heated_w_m2, 1.0, 500.0);
                }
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
    for shade in &project.shades {
        check_shade(shade, findings);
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
            ("moisture", case.moisture_g_h_m2),
        ] {
            findings.range(at, field, value, 0.0, 10_000.0);
        }
        findings.range(at, "ventilation_share", case.ventilation_share, 0.0, 1.0);
        // What SS-EN ISO 7730 holds for.
        if let Some(activity) = case.activity {
            findings.range(at, "activity_met", activity.activity_met, 0.8, 4.0);
            findings.range(at, "lightest_clothing", activity.lightest_clo, 0.0, 2.0);
            findings.range(at, "warmest_clothing", activity.warmest_clo, 0.0, 2.0);
            findings.range(at, "air_speed", activity.air_speed_m_s, 0.0, 1.0);
            if activity.lightest_clo > activity.warmest_clo {
                findings.add(at, Problem::ReversedClothing);
            }
        }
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
        findings.range(at, "recirculated", unit.recirculated_share, 0.0, 0.95);
        findings.range(at, "supply_fan", unit.supply_fan_kw_per_m3_s, 0.0, 20.0);
        findings.range(at, "exhaust_fan", unit.exhaust_fan_kw_per_m3_s, 0.0, 20.0);
        findings.range(at, "coldest_exhaust", unit.coldest_exhaust_c, -70.0, 95.0);
        if let Some(heat) = unit.heat_supply_to_c {
            findings.range(at, "heat_supply_to", heat, -70.0, 95.0);
        }
        if let Some(cool) = unit.cool_supply_to_c {
            findings.range(at, "cool_supply_to", cool, -70.0, 95.0);
        }
        findings.range(at, "moisture_recovery", unit.moisture_recovery, 0.0, 0.95);
        if let Some(surface_c) = unit.condensing_c() {
            findings.range(at, "coil_surface", surface_c, 0.0, WARMEST_COOLER_C);
            if unit.cool_supply_to_c.is_some_and(|to| to <= surface_c) {
                findings.add(at, Problem::CoolerTooWarm);
            }
        }
        if let (Some(heat), Some(cool)) = (unit.heat_supply_to_c, unit.cool_supply_to_c)
            && cool < heat
        {
            findings.add(at, Problem::HeatsAboveCooling);
        }
    }
}

fn check_prices(prices: &Prices, findings: &mut Findings) {
    let at = Place::Project;
    let sold = prices.sold_electricity_kr_kwh;
    findings.range(at, "sold_electricity_price", sold, 0.0, 100.0);
    let mut priced = Vec::new();
    findings.rows(
        "prices",
        &prices.carriers,
        |_| "",
        |findings, price| {
            findings.range(at, "energy_price", price.energy_kr_kwh, 0.0, 100.0);
            findings.range(at, "power_price", price.power_kr_kw_month, 0.0, 1e4);
            findings.range(at, "fixed_price", price.fixed_kr_year, 0.0, 1e9);
            if priced.contains(&price.carrier) {
                findings.add(at, Problem::PricedTwice);
            }
            priced.push(price.carrier);
        },
    );
}

fn check_plant(project: &Project, findings: &mut Findings) {
    let plant = &project.plant;
    let at = Place::Plant;
    if plant.boiler.carrier == EnergyCarrier::DistrictCooling {
        findings.add(at, Problem::Missing("boiler_carrier"));
    }
    if let Some(CoolingSource::Chiller { cop, rated }) = plant.cooling {
        findings.range(at, "chiller_cop", cop, 0.1, 30.0);
        if let Some(rated) = rated {
            findings.range(at, "chiller_outdoor", rated.outdoor_c, 10.0, 60.0);
            findings.range(at, "chiller_water", rated.water_c, -20.0, 25.0);
            if rated.water_c >= rated.outdoor_c {
                findings.add(at, Problem::InvalidRating);
            }
        }
    }
    if let Some(cooling) = plant.free_cooling {
        findings.range(at, "free_cooling_power", cooling.max_power_w, 0.0, 1e8);
        findings.range(at, "warmest_source", cooling.warmest_source_c, -20.0, 30.0);
        findings.range(at, "free_cooling_cop", cooling.cop, 1.0, 1000.0);
        if cooling.source == FreeCoolingSource::Boreholes && plant.boreholes.is_none() {
            findings.add(at, Problem::Missing("boreholes"));
        }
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
        "circulation_useful",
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
    findings.range(at, "supply_coldest", plant.supply_c_coldest, 15.0, 95.0);
    findings.range(at, "supply_warmest", plant.supply_c_warmest, 15.0, 95.0);
    if plant.supply_c_warmest > plant.supply_c_coldest {
        findings.add(at, Problem::ReversedSupplyCurve);
    }
    findings.range(at, "hot_water_temperature", plant.hot_water_c, 30.0, 95.0);
    findings.rows(
        "heat_pumps",
        &plant.heat_pumps,
        |_| "",
        |findings, pump| check_heat_pump(pump, findings),
    );
    if let Some(boreholes) = &plant.boreholes {
        check_boreholes(boreholes, findings);
    }
    if let Some(collector) = plant.solar_collector {
        findings.orientation(at, collector.orientation);
        findings.range(at, "area", collector.area_m2, 0.0, ANY_AREA);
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
    findings.rows(
        "solar_cells",
        &plant.solar_cells,
        |_| "",
        |findings, cells| {
            findings.orientation(at, cells.orientation);
            findings.range(at, "peak_power", cells.peak_power_w, 0.0, 1e9);
            findings.range(at, "performance_ratio", cells.performance_ratio, 0.0, 1.0);
        },
    );
    if let Some(battery) = plant.battery {
        findings.range(at, "battery_capacity", battery.capacity_wh, 0.0, 1e9);
        findings.range(at, "battery_power", battery.max_power_w, 0.0, 1e9);
        findings.range(at, "battery_efficiency", battery.efficiency, 0.5, 1.0);
    }
}

fn check_heat_pump(pump: &HeatPump, findings: &mut Findings) {
    let at = Place::Plant;
    findings.size(at, "rated_heat", pump.rated_heat_w, 1.0, 1e8);
    findings.range(at, "rated_cop", pump.rated_cop, 1.0, 15.0);
    findings.range(at, "rated_source", pump.rated_source_c, -70.0, 95.0);
    findings.range(at, "rated_supply", pump.rated_supply_c, 0.0, 95.0);
    if pump.rated_source_c >= pump.rated_supply_c {
        findings.add(at, Problem::InvalidRating);
    } else if pump.rated_cop > crate::systems::carnot(pump.rated_source_c, pump.rated_supply_c) {
        findings.add(at, Problem::ImpossibleCop);
    }
    match pump.source {
        HeatSource::Ground { brine_c } => findings.range(at, "source_limit", brine_c, -70.0, 95.0),
        HeatSource::ExhaustAir { coldest_c } => {
            findings.range(at, "source_limit", coldest_c, -20.0, 20.0);
        }
        HeatSource::OutdoorAir => {}
    }
}

fn check_shade(shade: &Shade, findings: &mut Findings) {
    let at = Place::Shade(shade.id);
    if shade.sticks_out() {
        let (width_m, height_m) = (shade.opening_width_m, shade.opening_height_m);
        findings.size(at, "opening_width", width_m, SMALLEST, LARGEST_SHADE_M);
        findings.size(at, "opening_height", height_m, SMALLEST, LARGEST_SHADE_M);
    }
    if let Some(overhang) = shade.overhang {
        let (depth_m, distance_m) = (overhang.depth_m, overhang.distance_m);
        let past_sides_m = overhang.past_sides_m;
        findings.size(at, "overhang_depth", depth_m, SMALLEST, LARGEST_SHADE_M);
        findings.range(at, "overhang_distance", distance_m, 0.0, LARGEST_SHADE_M);
        findings.range(at, "overhang_past", past_sides_m, 0.0, LARGEST_SHADE_M);
    }
    for (screen, depth, distance) in [
        (shade.left, "left_depth", "left_distance"),
        (shade.right, "right_depth", "right_distance"),
    ] {
        if let Some(screen) = screen {
            findings.size(at, depth, screen.depth_m, SMALLEST, LARGEST_SHADE_M);
            findings.range(at, distance, screen.distance_m, 0.0, LARGEST_SHADE_M);
        }
    }
    findings.rows(
        "obstacles",
        &shade.obstacles,
        |obstacle| &obstacle.name,
        |findings, obstacle| {
            findings.range(at, "from_direction", obstacle.from_deg, 0.0, 360.0);
            findings.range(at, "to_direction", obstacle.to_deg, 0.0, 360.0);
            findings.size(at, "obstacle_height", obstacle.height_deg, SMALLEST, 89.0);
            // North has two numbers, and 0 to 360 is all round.
            let is_only_north = obstacle.from_deg == 360.0 && obstacle.to_deg == 0.0;
            if obstacle.from_deg == obstacle.to_deg || is_only_north {
                findings.add(at, Problem::ObstacleWithoutWidth);
            }
        },
    );
}

fn check_boreholes(boreholes: &Boreholes, findings: &mut Findings) {
    let at = Place::Plant;
    for (field, value, min, max) in [
        ("borehole_rows", f64::from(boreholes.rows), 1.0, 50.0),
        ("boreholes_per_row", f64::from(boreholes.per_row), 1.0, 50.0),
        ("borehole_spacing", boreholes.spacing_m, 2.0, 200.0),
        ("borehole_depth", boreholes.depth_m, 10.0, 1000.0),
        ("undisturbed", boreholes.undisturbed_c, -5.0, 30.0),
        ("rock_conductivity", boreholes.conductivity_w_mk, 0.5, 8.0),
        ("borehole_resistance", boreholes.resistance_mk_w, 0.01, 0.5),
        // The model takes the year before to be the same.
        ("years_in_use", f64::from(boreholes.years_in_use), 2.0, 50.0),
    ] {
        findings.range(at, field, value, min, max);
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
    findings.unique(project.shades.iter().map(|s| s.id), Place::Shade);
    findings.unique(
        project.operating_cases.iter().map(|c| c.id),
        Place::OperatingCase,
    );
    findings.unique(
        project.air_handling_units.iter().map(|a| a.id),
        Place::AirHandlingUnit,
    );
    findings.unique(project.details.iter().map(|d| d.id), Place::Detail);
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
    for detail in &project.details {
        check_detail(detail, &mut findings);
    }
    for zone in &project.zones {
        check_zone(project, zone, &mut findings);
    }
    check_plant(project, &mut findings);
    if let Some(prices) = &project.prices {
        check_prices(prices, &mut findings);
    }
    for (field, share) in [
        (
            "outdoor_air_deduction",
            project.deductions.outdoor_air_share,
        ),
        ("hot_water_deduction", project.deductions.hot_water_share),
    ] {
        findings.range(Place::Plant, field, share, 0.0, 0.9);
    }
    // Only form U-values after validating layers, areas and references.
    if findings.found.is_empty() {
        // The thermal bridges of details aren't known yet. See `losses`.
        let mut known = with_all_areas(project);
        for zone in &mut known.zones {
            zone.thermal_bridges.retain(|b| b.detail.is_none());
        }
        check_envelope(&known, &mut findings);
    }
    findings.found
}

/// An internal zone can have no external surfaces, or only border on space as warm as itself. The
/// building as a whole must have an envelope that loses heat.
fn check_envelope(project: &Project, findings: &mut Findings) {
    for zone in &project.zones {
        let envelope = Envelope::of(project, std::slice::from_ref(zone));
        // A wall towards another zone is only entered in one of them.
        let borders = |other: &Zone| {
            let mut parts = other.parts.iter();
            parts.any(|part| part.exposure == Exposure::Zone { id: zone.id })
        };
        let is_bordered = project.zones.iter().any(borders);
        if zone.parts.is_empty() && zone.windows.is_empty() && !is_bordered {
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

/// Drawings are of a wall or a floor, not of a whole building.
const LARGEST_DETAIL_M: f64 = 100.0;
/// Thinner than any foil that matters.
const THINNEST_BLOCK_M: f64 = 1e-5;

fn check_detail(detail: &Detail, findings: &mut Findings) {
    let at = Place::Detail(detail.id);
    findings.rows(
        "blocks",
        &detail.blocks,
        |block| match &block.fill {
            Fill::Solid(material) => &material.name,
            Fill::Indoors { .. } | Fill::Outdoors { .. } => "",
        },
        |findings, block| {
            let mut ranges = vec![
                ("from_left", block.x_m, "width", block.width_m),
                ("from_bottom", block.y_m, "block_height", block.height_m),
            ];
            if detail.is_point {
                ranges.push(("from_front", block.z_m, "depth", block.depth_m));
            }
            for (from, from_m, size, size_m) in ranges {
                findings.range(at, from, from_m, -LARGEST_DETAIL_M, LARGEST_DETAIL_M);
                findings.range(at, size, size_m, THINNEST_BLOCK_M, LARGEST_DETAIL_M);
            }
            match &block.fill {
                Fill::Solid(material) => {
                    findings.conductivity(at, material);
                }
                Fill::Indoors { surface_m2k_w } | Fill::Outdoors { surface_m2k_w } => {
                    findings.range(at, "surface_resistance", *surface_m2k_w, 0.0, 1.0);
                }
            }
        },
    );
    findings.rows(
        "detail_deductions",
        &detail.deductions,
        |deduction| &deduction.name,
        |findings, deduction| {
            findings.range(at, "deducted_value", deduction.value, -10.0, 100.0);
            findings.range(at, "deducted_size", deduction.size, 0.0, 1e4);
        },
    );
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
        let warmest_c = project
            .cases_of(zone)
            .map(|case| case.heat_to_c)
            .fold(f64::NEG_INFINITY, f64::max);
        if warmest_c <= COLDEST_COUNTED_C {
            return Err(ComplianceError::TooColdToCount(zone.name.clone()));
        }
        let Some(use_) = typical_use(zone.category) else {
            continue;
        };
        any_counted = true;
        // A hall can get all of its air from other rooms, but some fan has to move that air.
        let is_aired = |zone: &Zone| zone.supply_air_l_s > 0.0 || zone.exhaust_air_l_s > 0.0;
        let mut counted = project
            .zones
            .iter()
            .filter(|z| typical_use(z.category).is_some());
        let has_air_from_zones = zone.air_from.iter().any(|air| air.flow_l_s > 0.0);
        if !is_aired(zone) && !(has_air_from_zones && counted.any(is_aired)) {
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
    use crate::climate::Climate;
    use crate::library::example_house;
    use crate::model::{
        Activity, AirFrom, CoolingSource, EnergyCarrier, Measure, Obstacle, Overhang, Part, Price,
        ScheduleRule, SideScreen,
    };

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
                row: Some(Row {
                    table: "windows",
                    index: 2,
                    name
                }),
                problem: Problem::OutOfRange {
                    field: "area",
                    min: SMALLEST,
                    max: ANY_AREA,
                },
            }]
        );
    }

    #[test]
    fn a_shade_needs_its_sizes_and_directions() {
        let found = |change: &dyn Fn(&mut Shade)| {
            let mut project = example_house();
            let obstacle = Obstacle {
                name: String::new(),
                from_deg: 300.0,
                to_deg: 60.0,
                height_deg: 20.0,
            };
            let screen = Some(SideScreen {
                depth_m: 0.5,
                distance_m: 0.0,
            });
            let mut shade = Shade {
                id: 1,
                name: String::new(),
                opening_width_m: 1.2,
                opening_height_m: 1.4,
                overhang: Some(Overhang {
                    depth_m: 1.0,
                    distance_m: 0.0,
                    past_sides_m: 0.0,
                }),
                left: screen,
                right: screen,
                obstacles: vec![obstacle],
            };
            change(&mut shade);
            project.shades.push(shade);
            project.zones[0].windows[0].shade = Some(1);
            let found = validate(&project).into_iter();
            found.map(|finding| finding.problem).collect::<Vec<_>>()
        };
        let too_far = |field| Problem::OutOfRange {
            field,
            min: 0.0,
            max: LARGEST_SHADE_M,
        };
        assert_eq!(found(&|_| {}), []);
        assert_eq!(
            found(&|shade| {
                (shade.opening_width_m, shade.opening_height_m) = (0.0, 0.0);
                shade.overhang.as_mut().unwrap().depth_m = 0.0;
                shade.left.as_mut().unwrap().depth_m = 0.0;
                shade.right.as_mut().unwrap().depth_m = 0.0;
                shade.obstacles[0].height_deg = 0.0;
            }),
            [
                "opening_width",
                "opening_height",
                "overhang_depth",
                "left_depth",
                "right_depth",
                "obstacle_height"
            ]
            .map(Problem::Missing)
        );
        assert_eq!(
            found(&|shade| {
                let overhang = shade.overhang.as_mut().unwrap();
                (overhang.distance_m, overhang.past_sides_m) = (-1.0, -1.0);
                shade.left.as_mut().unwrap().distance_m = -1.0;
                shade.right.as_mut().unwrap().distance_m = -1.0;
            }),
            [
                "overhang_distance",
                "overhang_past",
                "left_distance",
                "right_distance"
            ]
            .map(too_far)
        );
        let directions = found(&|shade| {
            (shade.obstacles[0].from_deg, shade.obstacles[0].to_deg) = (-1.0, 361.0);
        });
        assert_eq!(directions.len(), 2);
        assert_eq!(
            found(&|shade| shade.obstacles[0].to_deg = 300.0),
            [Problem::ObstacleWithoutWidth]
        );
        let sector = |from_deg, to_deg| {
            found(&move |shade| {
                (shade.obstacles[0].from_deg, shade.obstacles[0].to_deg) = (from_deg, to_deg);
            })
        };
        assert_eq!(sector(360.0, 0.0), [Problem::ObstacleWithoutWidth]);
        assert_eq!(sector(0.0, 360.0), []);
        // The size of the opening only matters for what sticks out around it.
        assert_eq!(
            found(&|shade| {
                shade.opening_width_m = 0.0;
                (shade.overhang, shade.left, shade.right) = (None, None, None);
            }),
            []
        );
        assert_eq!(found(&|shade| shade.id = 2), [Problem::Missing("shade")]);
    }

    #[test]
    fn a_size_of_zero_has_not_been_entered_yet() {
        let mut project = example_house();
        let zone = &mut project.zones[0];
        zone.parts[1].area_m2 = 0.0;
        zone.windows[2].area_m2 = 0.0;
        let missing = validate(&project).into_iter().map(|finding| {
            let row = finding.row.unwrap();
            (row.table, row.index, finding.problem)
        });
        let area = || Problem::Missing("area");
        assert_eq!(
            missing.collect::<Vec<_>>(),
            [("windows", 2, area()), ("parts", 1, area())]
        );
        type Change = fn(&mut Zone);
        let changes: [(Change, &str); 4] = [
            (|zone| zone.floor_area_m2 = 0.0, "floor_area"),
            (|zone| zone.air_volume_m3 = 0.0, "air_volume"),
            (
                |zone| zone.parts[5].exposure = Exposure::Ground { perimeter_m: 0.0 },
                "perimeter",
            ),
            (
                |zone| {
                    zone.measures.push(Measure {
                        of: Measured::Floor,
                        count: 1.0,
                        width_m: 0.0,
                        height_m: 5.0,
                    });
                },
                "width_m",
            ),
        ];
        for (change, field) in changes {
            let mut project = example_house();
            change(&mut project.zones[0]);
            let found = validate(&project);
            assert_eq!(found[0].problem, Problem::Missing(field));
        }
    }

    #[test]
    fn a_window_can_only_sit_in_what_faces_the_outdoors() {
        let mut project = example_house();
        let zone = &mut project.zones[0];
        let ground = |part: &Part| matches!(part.exposure, Exposure::Ground { .. });
        zone.windows[0].sits_in = zone.parts.iter().position(ground);
        let [finding] = &validate(&project)[..] else {
            panic!("one finding");
        };
        assert_eq!(finding.problem, Problem::WindowNotOutdoors);
        assert_eq!(finding.row.as_ref().unwrap().index, 0);
    }

    #[test]
    fn a_wall_can_be_all_glass_but_no_more() {
        let mut project = example_house();
        let zone = &mut project.zones[0];
        let outdoor = |part: &Part| matches!(part.exposure, Exposure::Outdoor(_));
        let wall = zone.parts.iter().position(outdoor).unwrap();
        // In floating point, 0.3 - 0.1 - 0.2 is a hair below nothing.
        zone.parts[wall].area_m2 = 0.3;
        for (window, area_m2) in zone.windows.iter_mut().zip([0.1, 0.2]) {
            window.area_m2 = area_m2;
            window.sits_in = Some(wall);
        }
        assert_eq!(validate(&project), []);
        let climate = Climate::from_library("goteborg").unwrap();
        let results = crate::results::calculate(&project, &climate).unwrap();
        assert!(results.year.space_heating.is_finite());
        project.zones[0].parts[wall].area_m2 = 0.29;
        assert!(is_out_of_range(&project, Place::Zone(1), "net_area"));
    }

    #[test]
    fn a_fault_in_led_air_names_the_zone_it_comes_from() {
        let mut project = example_house();
        let mut other = project.zones[0].clone();
        other.id = 2;
        other.name = "Hall".to_owned();
        project.zones.push(other);
        project.zones[0].air_from = vec![AirFrom {
            zone: 2,
            flow_l_s: -5.0,
        }];
        let found = validate(&project);
        let row = found[0].row.as_ref().unwrap();
        assert_eq!((row.index, row.name.as_str()), (0, "Hall"));
        assert!(is_out_of_range(&project, Place::Zone(1), "air_from"));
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
            project.plant.cooling = Some(CoolingSource::Chiller { cop, rated: None });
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
        let hours = Problem::ImpossibleHours;
        for (from_hour, to_hour, enabled, expected) in [
            (22, 6, true, &hours),
            (9, 9, true, &hours),
            (24, 24, true, &hours),
            (0, 25, true, &hours),
            (0, 24, false, &Problem::WeekdayOutsideDates),
        ] {
            project.zones[0].schedule = vec![ScheduleRule {
                operating_case: 3,
                first_day: 355,
                last_day: 10,
                weekdays: [enabled; 7],
                from_hour,
                to_hour,
            }];
            let problem = &validate(&project)[0].problem;
            assert_eq!(problem, expected, "{from_hour}..{to_hour}");
        }
        for (first_day, last_day) in [(0, 10), (366, 10), (355, 0), (355, 366)] {
            let rule = &mut project.zones[0].schedule[0];
            (rule.first_day, rule.last_day) = (first_day, last_day);
            assert_eq!(validate(&project)[0].problem, Problem::ImpossibleDates);
        }
        let rule = &mut project.zones[0].schedule[0];
        (rule.first_day, rule.last_day) = (355, 10);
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
            assert_eq!(validate(&project)[0].problem, Problem::WeekdayOutsideDates);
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
        project.plant.heat_pumps[0].rated_source_c = f64::NAN;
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
        project.plant.heat_pumps.clear();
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
        let pump = &mut project.plant.heat_pumps[0];
        pump.rated_source_c = 0.0;
        pump.rated_supply_c = 55.0;
        // The ideal cycle between these temperatures has a COP just below 6.
        pump.rated_cop = 8.0;
        assert!(!validate(&project).is_empty());
        project.plant.heat_pumps[0].rated_cop = 3.0;
        assert!(validate(&project).is_empty());
    }

    #[test]
    fn a_detail_is_checked_where_it_is_drawn() {
        let mut project = example_house();
        project.details.push(crate::library::detail());
        assert_eq!(validate(&project), []);
        let at = Place::Detail(1);
        let is_wrong = |change: fn(&mut Detail), name: &str| {
            let mut project = project.clone();
            change(&mut project.details[0]);
            is_out_of_range(&project, at, name)
        };
        assert!(is_wrong(|d| d.blocks[1].width_m = 0.0, "width"));
        assert!(is_wrong(|d| d.blocks[1].y_m = f64::NAN, "from_bottom"));
        assert!(is_wrong(
            |d| d.blocks[0].fill = Fill::Outdoors {
                surface_m2k_w: -0.1
            },
            "surface_resistance"
        ));
        // The depth only counts where it is used.
        assert!(!is_wrong(|d| d.blocks[1].depth_m = 0.0, "depth"));
        let point = |d: &mut Detail| {
            d.is_point = true;
            d.blocks[1].depth_m = 0.0;
        };
        assert!(is_wrong(point, "depth"));
    }

    #[test]
    fn a_thermal_bridge_refers_to_a_detail_that_exists() {
        let mut project = example_house();
        project.details.push(crate::library::detail());
        let bridge = &mut project.zones[0].thermal_bridges[0];
        bridge.detail = Some(1);
        // What was entered before isn't used, so it can't be wrong either.
        bridge.psi_w_mk = 99.0;
        assert_eq!(validate(&project), []);
        project.details.clear();
        let missing = validate(&project);
        assert_eq!(missing[0].problem, Problem::Missing("detail"));
    }

    #[test]
    fn windows_must_leave_something_of_the_wall_they_sit_in() {
        let mut project = example_house();
        let zone = &mut project.zones[0];
        zone.windows[0].sits_in = Some(0);
        assert_eq!(validate(&project), []);
        let zone = &mut project.zones[0];
        zone.measures.push(Measure {
            of: Measured::Window(0),
            count: 3.0,
            width_m: 10.0,
            height_m: 3.0,
        });
        let found = validate(&project);
        let row = found[0].row.as_ref().unwrap();
        assert_eq!((found.len(), row.index), (1, 0));
        assert!(is_out_of_range(&project, Place::Zone(1), "net_area"));
        project.zones[0].measures[0].count = -1.0;
        assert!(is_out_of_range(&project, Place::Zone(1), "area"));
        project.zones[0].measures[0].width_m = f64::NAN;
        assert!(is_out_of_range(&project, Place::Zone(1), "width_m"));
    }

    #[test]
    fn measurements_and_windows_refer_to_rows_that_exist() {
        let mut project = example_house();
        let is_missing = |project: &Project, name| {
            validate(project)
                .iter()
                .any(|finding| finding.problem == Problem::Missing(name))
        };
        let count = project.zones[0].parts.len();
        project.zones[0].windows[0].sits_in = Some(count);
        assert!(is_missing(&project, "sits_in"));
        project.zones[0].windows[0].sits_in = None;
        project.zones[0].measures.push(Measure {
            of: Measured::Part(count),
            count: 1.0,
            width_m: 1.0,
            height_m: 1.0,
        });
        assert!(is_missing(&project, "measured"));
        // Rows that are removed take their measurements along, and the others keep theirs.
        let zone = &mut project.zones[0];
        zone.measures[0].of = Measured::Part(2);
        zone.windows[0].sits_in = Some(2);
        zone.windows[1].sits_in = Some(1);
        zone.remove_part(1);
        assert_eq!(zone.measures[0].of, Measured::Part(1));
        assert_eq!(zone.windows[0].sits_in, Some(1));
        assert_eq!(zone.windows[1].sits_in, None);
        zone.measures[0].of = Measured::Window(1);
        zone.remove_window(0);
        assert_eq!(zone.measures[0].of, Measured::Window(0));
        zone.remove_window(0);
        assert_eq!(zone.measures, []);
    }

    #[test]
    fn people_and_prices_are_checked() {
        let mut project = example_house();
        project.operating_cases[0].activity = Some(Activity {
            activity_met: 1.2,
            lightest_clo: 0.5,
            warmest_clo: 1.0,
            air_speed_m_s: 0.1,
        });
        let price = Price {
            carrier: EnergyCarrier::Electricity,
            energy_kr_kwh: 1.5,
            power_kr_kw_month: 50.0,
            fixed_kr_year: 2000.0,
        };
        project.prices = Some(Prices {
            carriers: vec![price],
            sold_electricity_kr_kwh: 0.5,
        });
        assert_eq!(validate(&project), []);
        let activity = project.operating_cases[0].activity.as_mut().unwrap();
        activity.warmest_clo = 0.4;
        assert_eq!(validate(&project)[0].problem, Problem::ReversedClothing);
        let activity = project.operating_cases[0].activity.as_mut().unwrap();
        (activity.warmest_clo, activity.activity_met) = (1.0, 5.0);
        let at = Place::OperatingCase(project.operating_cases[0].id);
        assert!(is_out_of_range(&project, at, "activity_met"));
        project.operating_cases[0].activity = None;
        let prices = project.prices.as_mut().unwrap();
        prices.carriers.push(price);
        assert_eq!(validate(&project)[0].problem, Problem::PricedTwice);
        let prices = project.prices.as_mut().unwrap();
        prices.carriers.truncate(1);
        prices.carriers[0].energy_kr_kwh = f64::NAN;
        assert!(is_out_of_range(&project, Place::Project, "energy_price"));
    }
}
