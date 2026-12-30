//! The words on screen, from `locales/`.

use std::io;
use std::path::Path;

use dygn_core::climate::{ClimateError, Reading};
use dygn_core::compliance::{Compliance, ComplianceError, CoolingEstimate, Level};
use dygn_core::doubts::{Doubt, Side};
use dygn_core::file::FileError;
use dygn_core::model::{
    Category, EnergyCarrier, FreeCoolingSource, HeatSource, HumidifierHeat, Id, Project, Zone,
};
use dygn_core::simulate::SimulationError;
use dygn_core::validate::{Finding, Place, Problem};
use dygn_smhi::SmhiError;
use gpui_kit::SharedString;
use rust_i18n::t;

use crate::detail;
use crate::format::{editable, number};
use crate::nav::Target;

pub fn tr(key: &str) -> SharedString {
    debug_assert!(
        crate::_rust_i18n_try_translate("sv", key).is_some(),
        "no text for {key}"
    );
    t!(key).into_owned().into()
}

pub fn category(category: Category) -> SharedString {
    tr(match category {
        Category::SmallHouse => "category.small_house",
        Category::Apartments => "category.apartments",
        Category::Office => "category.office",
        Category::Education => "category.education",
        Category::Hospital => "category.hospital",
        Category::LodgingRestaurant => "category.lodging",
        Category::Sports => "category.sports",
        Category::RetailCulture => "category.retail",
        Category::Other => "category.other",
        Category::NotCounted => "category.not_counted",
    })
}

pub const CATEGORIES: [Category; 10] = [
    Category::SmallHouse,
    Category::Apartments,
    Category::Office,
    Category::Education,
    Category::Hospital,
    Category::LodgingRestaurant,
    Category::Sports,
    Category::RetailCulture,
    Category::Other,
    Category::NotCounted,
];

pub fn carrier(carrier: EnergyCarrier) -> SharedString {
    tr(match carrier {
        EnergyCarrier::Electricity => "carrier.electricity",
        EnergyCarrier::DistrictHeating => "carrier.district_heating",
        EnergyCarrier::DistrictCooling => "carrier.district_cooling",
        EnergyCarrier::RenewableFuel => "carrier.renewable_fuel",
        EnergyCarrier::FossilFuel => "carrier.fossil_fuel",
    })
}

pub fn heat_source(source: HeatSource) -> SharedString {
    tr(match source {
        HeatSource::Ground { .. } => "source.ground",
        HeatSource::OutdoorAir => "source.outdoor_air",
        HeatSource::ExhaustAir { .. } => "source.exhaust_air",
    })
}

pub fn free_cooling_source(source: FreeCoolingSource) -> SharedString {
    tr(match source {
        FreeCoolingSource::OutdoorAir => "source.outdoor_air",
        FreeCoolingSource::Boreholes => "source.boreholes",
    })
}

pub fn humidifier_heat(heat: HumidifierHeat) -> SharedString {
    tr(match heat {
        HumidifierHeat::Electricity => "choice.steam",
        HumidifierHeat::HeatingSystem => "choice.evaporation",
    })
}

pub const LEVELS: [Level; 3] = [
    Level::NewNearlyZeroEnergy,
    Level::NewZeroEmission,
    Level::Existing,
];

pub fn level(level: Level) -> SharedString {
    tr(match level {
        Level::NewNearlyZeroEnergy => "level.nearly_zero",
        Level::NewZeroEmission => "level.zero_emission",
        Level::Existing => "level.existing",
    })
}

/// How a value in a finding is written in its field: the factor from the unit of the model, and
/// the unit on screen.
fn shown_in(field: &str) -> (f64, &'static str) {
    match field {
        "absorptance"
        | "battery_efficiency"
        | "boiler_efficiency"
        | "collector_efficiency"
        | "glazed_share"
        | "ground_reflectance"
        | "heat_recovery"
        | "boost_share"
        | "hot_water_deduction"
        | "lowest_humidity"
        | "moisture_recovery"
        | "outdoor_air_deduction"
        | "performance_ratio"
        | "recirculated"
        | "reduction"
        | "solar_factor"
        | "transmitted_share"
        | "circulation_useful"
        | "ventilation_share"
        | "wind_share" => (100.0, "%"),
        "azimuth" | "from_direction" | "horizon" | "obstacle_height" | "tilt" | "to_direction" => {
            (1.0, "°")
        }
        "activity_met" => (1.0, "met"),
        "lightest_clothing" | "warmest_clothing" => (1.0, "clo"),
        "air_speed" => (1.0, "m/s"),
        "energy_price" | "sold_electricity_price" => (1.0, "kr/kWh"),
        "power_price" => (1.0, "kr/kW"),
        "fixed_price" => (1.0, "kr"),
        "above_indoor"
        | "air_out_above"
        | "boost_from"
        | "boost_to"
        | "chiller_outdoor"
        | "chiller_water"
        | "coil_surface"
        | "coldest_exhaust"
        | "cool_supply_to"
        | "cool_to"
        | "cooler_surface"
        | "heat_supply_to"
        | "heat_to"
        | "hot_water_temperature"
        | "rated_source"
        | "rated_supply"
        | "source_limit"
        | "supply_coldest"
        | "supply_warmest"
        | "undisturbed"
        | "warmest_source" => (1.0, "°C"),
        "area" | "floor_area" | "net_area" => (1.0, "m²"),
        "air_volume" => (1.0, "m³"),
        "borehole_depth" | "borehole_spacing" | "height" | "height_m" | "left_depth"
        | "left_distance" | "length" | "opening_height" | "opening_width" | "overhang_depth"
        | "overhang_distance" | "overhang_past" | "perimeter" | "right_depth"
        | "right_distance" | "width_m" => (1.0, "m"),
        "borehole_resistance" => (1.0, "mK/W"),
        "block_height" | "depth" | "from_bottom" | "from_front" | "from_left" | "thickness"
        | "width" => (1000.0, "mm"),
        "surface_resistance" => (1.0, "m²K/W"),
        "supply_air" | "exhaust_air" | "air_from" => (1.0, "l/s"),
        "leakage" => (1.0, "l/s m²"),
        "moisture" => (1.0, "g/h m²"),
        "battery_power" | "free_cooling_power" | "max_cooling" | "max_heating" | "peak_power"
        | "rated_heat" => (0.001, "kW"),
        "battery_capacity" => (0.001, "kWh"),
        "auxiliary_electricity" | "circulation_loss" => (1.0, "W"),
        "above_irradiance"
        | "activity_electricity"
        | "building_electricity"
        | "heated"
        | "hot_water"
        | "people" => (1.0, "W/m²"),
        "conductivity" | "ground_conductivity" | "psi" | "rock_conductivity" => (1.0, "W/mK"),
        "collector_loss" | "extra_u" | "u_value" => (1.0, "W/m²K"),
        "density" => (1.0, "kg/m³"),
        "specific_heat" => (1.0, "J/kgK"),
        "supply_fan" | "exhaust_fan" => (1.0, "kW/(m³/s)"),
        "tank" => (1.0, "l"),
        // Coefficients of performance and numbers of storeys, boreholes and years have no unit.
        // What is deducted from a detail can be of several kinds.
        _ => (1.0, ""),
    }
}

fn limits(field: &str, min: f64, max: f64) -> String {
    /// A lower limit this small only keeps zero out.
    const ABOVE_ZERO: f64 = 1e-5;
    let (factor, unit) = shown_in(field);
    let plain = |value: f64| {
        let value = value * factor;
        if value.abs() < 1000.0 {
            editable(value).replace('-', "\u{2212}")
        } else {
            number(value, 0)
        }
    };
    let max = plain(max);
    let text = if min > 0.0 && min < ABOVE_ZERO {
        t!("problem.above_zero", max = max)
    } else {
        t!("problem.between", min = plain(min), max = max)
    };
    format!("{text} {unit}").trim_end().to_owned()
}

pub fn problem(problem: &Problem) -> SharedString {
    let field = |name: &str| tr(&format!("field.{name}"));
    match problem {
        Problem::OutOfRange {
            field: name,
            min,
            max,
        } => t!(
            "problem.out_of_range",
            field = field(name),
            limits = limits(name, *min, *max)
        ),
        Problem::Missing(name) => t!("problem.missing", field = field(name)),
        Problem::NoZones => t!("problem.no_zones"),
        Problem::NoEnvelope => t!("problem.no_envelope"),
        Problem::NonPositiveLoss => t!("problem.non_positive_loss"),
        Problem::NoCoolingSource => t!("problem.no_cooling_source"),
        Problem::ImpossibleDates => t!("problem.impossible_dates"),
        Problem::ImpossibleHours => t!("problem.impossible_hours"),
        Problem::WeekdayOutsideDates => t!("problem.weekday_outside_dates"),
        Problem::InvalidRating => t!("problem.invalid_rating"),
        Problem::ImpossibleCop => t!("problem.impossible_cop"),
        Problem::ReversedSupplyCurve => t!("problem.reversed_supply_curve"),
        Problem::NoLayers => t!("problem.no_layers"),
        Problem::DuplicateId => t!("problem.duplicate_id"),
        Problem::ReversedBoost => t!("problem.reversed_boost"),
        Problem::WindowNotOutdoors => t!("problem.window_not_outdoors"),
        Problem::ObstacleWithoutWidth => t!("problem.obstacle_without_width"),
        Problem::ToItself => t!("problem.to_itself"),
        Problem::HeatsAboveAiring => t!("problem.heats_above_airing"),
        Problem::HeatsAboveCooling => t!("problem.heats_above_cooling"),
        Problem::CoolerTooWarm => t!("problem.cooler_too_warm"),
        Problem::ReversedClothing => t!("problem.reversed_clothing"),
        Problem::PricedTwice => t!("problem.priced_twice"),
    }
    .into_owned()
    .into()
}

/// What is wrong, beginning with the row it is in.
pub fn finding(finding: &Finding) -> SharedString {
    let problem = problem(&finding.problem);
    let Some(row) = &finding.row else {
        return problem;
    };
    let row = if row.name.trim().is_empty() {
        let table = tr(&format!("section.{}", row.table));
        t!("problem.row_in", table = table, number = row.index + 1).into_owned()
    } else {
        row.name.clone()
    };
    format!("{row}: {problem}").into()
}

/// What a field is called, with its row when it is in a table.
pub fn field(at: &Target) -> SharedString {
    let key = at.field.as_deref().unwrap_or_default();
    let mut names = key.splitn(3, '-');
    let row = |row: &str| row.parse().ok().map(|index: usize| index + 1);
    match (names.next(), names.next().and_then(row), names.next()) {
        (Some(table), Some(number), Some(column)) => {
            let table = tr(&format!("section.{table}"));
            let row = t!("problem.row_in", table = table, number = number);
            format!("{row}, {}", tr(&format!("field.{column}"))).into()
        }
        _ => tr(&format!("field.{key}")),
    }
}

pub fn place(project: &Project, place: Place) -> SharedString {
    let named = |name: Option<&str>| match name.map(str::trim) {
        None | Some("") => tr("problem.unnamed"),
        Some(name) => name.to_owned().into(),
    };
    match place {
        Place::Site | Place::Project => tr("nav.project"),
        Place::Plant => tr("nav.plant"),
        Place::Construction(id) => named(project.construction(id).map(|c| c.name.as_str())),
        Place::WindowType(id) => named(project.window_type(id).map(|w| w.name.as_str())),
        Place::Shade(id) => named(project.shade(id).map(|s| s.name.as_str())),
        Place::Detail(id) => named(project.detail(id).map(|d| d.name.as_str())),
        Place::OperatingCase(id) => named(project.operating_case(id).map(|c| c.name.as_str())),
        Place::AirHandlingUnit(id) => named(project.air_handling_unit(id).map(|a| a.name.as_str())),
        Place::Zone(id) => named(
            project
                .zones
                .iter()
                .find(|z| z.id == id)
                .map(|z| z.name.as_str()),
        ),
    }
}

/// The name of something in a zone.
fn name_in(project: &Project, zone: Id, name: impl Fn(&Zone) -> Option<&String>) -> SharedString {
    let mut zones = project.zones.iter();
    let zone = zones.find(|z| z.id == zone);
    match zone.and_then(name).map(|name| name.trim()) {
        None | Some("") => tr("problem.unnamed"),
        Some(name) => name.to_owned().into(),
    }
}

/// Where to look, when something is doubtful, and why.
pub fn doubt(project: &Project, doubt: &Doubt) -> (Place, SharedString) {
    let first_zone = project
        .zones
        .first()
        .map_or(Place::Project, |z| Place::Zone(z.id));
    let (at, text) = match doubt {
        Doubt::RoomHeight { zone, height_m } => (
            Place::Zone(*zone),
            t!("doubt.room_height", height = number(*height_m, 1)),
        ),
        Doubt::Without(Side::Wall) => (first_zone, t!("doubt.no_wall")),
        Doubt::Without(Side::Roof) => (first_zone, t!("doubt.no_roof")),
        Doubt::Without(Side::Floor) => (first_zone, t!("doubt.no_floor")),
        Doubt::MostlyWindows { window_m2, wall_m2 } => (
            first_zone,
            t!(
                "doubt.mostly_windows",
                window = number(*window_m2, 0),
                wall = number(*wall_m2, 0)
            ),
        ),
        Doubt::UnevenAir {
            supply_l_s,
            exhaust_l_s,
        } => (
            first_zone,
            t!(
                "doubt.uneven_air",
                supply = number(*supply_l_s, 0),
                exhaust = number(*exhaust_l_s, 0)
            ),
        ),
        Doubt::TooHot { zone, warmest_c } => (
            Place::Zone(*zone),
            t!("doubt.too_hot", warmest = number(*warmest_c, 0)),
        ),
        Doubt::PartitionTwice { zone, other } => (
            Place::Zone(*zone),
            t!(
                "doubt.partition_twice",
                other = place(project, Place::Zone(*other))
            ),
        ),
        Doubt::ColdBoreholes { coldest_c } => (
            Place::Plant,
            t!("doubt.cold_boreholes", coldest = number(*coldest_c, 1)),
        ),
        Doubt::HotFloor { construction } => {
            (Place::Construction(*construction), t!("doubt.hot_floor"))
        }
        Doubt::HeatedFloorNeverAlone { zone } => {
            (Place::Zone(*zone), t!("doubt.heated_floor_never_alone"))
        }
        Doubt::WindowFacesElsewhere { zone, window } => (
            Place::Zone(*zone),
            t!(
                "doubt.window_faces_elsewhere",
                window = name_in(project, *zone, |z| Some(&z.windows.get(*window)?.name))
            ),
        ),
        Doubt::EmptyShade { shade } => (Place::Shade(*shade), t!("doubt.empty_shade")),
        Doubt::ShadeForLargerWindow { zone, window } => (
            Place::Zone(*zone),
            t!(
                "doubt.shade_for_larger_window",
                window = name_in(project, *zone, |z| Some(&z.windows.get(*window)?.name))
            ),
        ),
        Doubt::EmptyBridge { zone, bridge } => (
            Place::Zone(*zone),
            t!(
                "doubt.empty_bridge",
                bridge = name_in(project, *zone, |z| Some(
                    &z.thermal_bridges.get(*bridge)?.name
                ))
            ),
        ),
        Doubt::NoPrice => (Place::Project, t!("doubt.no_price")),
        Doubt::LivedInLikeAHome { zone } => (Place::Zone(*zone), t!("doubt.lived_in_like_a_home")),
        Doubt::BoostWhileHeating { zone } => (Place::Zone(*zone), t!("doubt.boost_while_heating")),
        Doubt::DryCooling(at) => (*at, t!("doubt.dry_cooling")),
        Doubt::NoMoisture => (first_zone, t!("doubt.no_moisture")),
        Doubt::WeatherFromElsewhere { nearest } => (
            Place::Site,
            t!("doubt.weather_from_elsewhere", nearest = nearest),
        ),
    };
    (at, text.into_owned().into())
}

pub fn io_error(key: &str, path: &Path, error: &io::Error) -> SharedString {
    let cause = match error.kind() {
        io::ErrorKind::NotFound => tr("error.not_found"),
        io::ErrorKind::PermissionDenied => tr("error.permission_denied"),
        io::ErrorKind::IsADirectory => tr("error.is_directory"),
        io::ErrorKind::ReadOnlyFilesystem => tr("error.read_only"),
        io::ErrorKind::StorageFull => tr("error.storage_full"),
        io::ErrorKind::FileTooLarge | io::ErrorKind::InvalidData => tr("error.not_a_project"),
        _ => error.to_string().into(),
    };
    t!(key, path = path.display(), cause = cause)
        .into_owned()
        .into()
}

pub fn file_error(error: &FileError, io_key: &str) -> SharedString {
    match error {
        FileError::Io { path, source } => io_error(io_key, path, source),
        FileError::NotAProject(_) => tr("error.not_a_project"),
        FileError::TooNew(_) => tr("error.too_new"),
    }
}

pub fn climate_error(error: &ClimateError) -> SharedString {
    match error {
        ClimateError::UnknownPlace(id) => t!("error.unknown_place", id = id),
        ClimateError::Malformed { line, .. } => t!("error.malformed_climate", line = line),
        ClimateError::BadReading { line, reading } => {
            let reading = tr(match reading {
                Reading::Temperature => "reading.temperature",
                Reading::WindSpeed => "reading.wind_speed",
                Reading::WindDirection => "reading.wind_direction",
                Reading::GlobalRadiation => "reading.global_radiation",
                Reading::DirectRadiation => "reading.direct_radiation",
                Reading::Humidity => "reading.humidity",
            });
            t!("error.bad_reading", line = line, reading = reading)
        }
        ClimateError::WrongLength(hours) => t!("error.climate_length", hours = hours),
    }
    .into_owned()
    .into()
}

pub fn simulation_error(error: &SimulationError) -> SharedString {
    match error {
        SimulationError::UnknownHumidity => tr("error.unknown_humidity"),
        SimulationError::Unsolved(name, why) => detail::error(name, Some(*why)),
        SimulationError::MissingDeduction(name) => detail::error(name, None),
        // The thermal bridge of a detail can be so negative that no heat is lost.
        SimulationError::InvalidProject(findings) if !findings.is_empty() => finding(&findings[0]),
        _ => tr("error.simulation"),
    }
}

/// Why the weather of a year couldn't be fetched.
pub fn weather_error(error: &SmhiError, year: i32) -> SharedString {
    match error {
        SmhiError::Request { .. } => t!("error.no_answer"),
        SmhiError::Unreadable { .. } => t!("error.strange_answer"),
        SmhiError::NotMeasured(_) => t!("error.not_measured", year = year),
        SmhiError::NoRadiation(_) => t!("error.no_radiation", year = year),
    }
    .into_owned()
    .into()
}

pub fn compliance_error(error: &ComplianceError) -> SharedString {
    match error {
        ComplianceError::NoLevel => t!("error.no_level"),
        ComplianceError::UnknownMunicipality(name) => {
            t!("error.unknown_municipality", name = name)
        }
        ComplianceError::ForeignClimate => t!("error.foreign_climate"),
        ComplianceError::ActualYear(year) => t!("error.actual_year", year = year),
        ComplianceError::BelowMinimumArea => t!("error.below_minimum_area"),
        ComplianceError::NothingCounted => t!("error.nothing_counted"),
        ComplianceError::TooColdToCount(zone) => t!("error.too_cold_to_count", zone = zone),
        ComplianceError::NoAirFlow(zone) => t!("error.no_air_flow", zone = zone),
        ComplianceError::ExcessBuildingGains(zone) => {
            t!("error.excess_building_gains", zone = zone)
        }
        ComplianceError::Simulation(_) => t!("error.rule_simulation"),
    }
    .into_owned()
    .into()
}

pub fn compliance_help(error: &ComplianceError) -> SharedString {
    let message = compliance_error(error);
    let action = match error {
        ComplianceError::NoLevel => tr("error.select_level"),
        ComplianceError::UnknownMunicipality(_) => tr("error.select_municipality"),
        ComplianceError::ForeignClimate | ComplianceError::ActualYear(_) => {
            tr("error.select_place")
        }
        ComplianceError::NoAirFlow(_) => tr("error.enter_air_flow"),
        _ => return message,
    };
    format!("{message} {action}").into()
}

/// Why there is no figure for the energy of a building that needs cooling but has none, and what
/// to do about it.
pub fn cooling_help(missing: &CoolingEstimate) -> SharedString {
    format!(
        "{} {}",
        cooling_estimate(missing),
        tr("error.choose_cooling")
    )
    .into()
}

/// Why there is no figure for the energy of a building that needs cooling but has none.
pub fn cooling_estimate(missing: &CoolingEstimate) -> SharedString {
    t!(
        "error.cooling_estimate",
        zone = missing.zone,
        limit = number(missing.limit_c, 0),
        hours = number(missing.hours as f64, 0)
    )
    .into_owned()
    .into()
}

pub fn verdict(is_met: Option<bool>) -> SharedString {
    tr(match is_met {
        Some(true) => "rule.met",
        Some(false) => "rule.not_met",
        None => "rule.no_limit",
    })
}

/// The temperature and the place that Boverket gives it for.
pub fn design_temperature(rules: &Compliance) -> String {
    format!(
        "{} °C ({})",
        number(rules.design_temperature_c, 1),
        rules.design_place
    )
}

pub fn fossil_combustion(rules: &Compliance) -> SharedString {
    tr(if rules.fossil_free {
        "rule.no"
    } else {
        "rule.yes"
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    use dygn_core::climate::Climate;
    use dygn_core::compliance::{Envelope, check};
    use dygn_core::model::{ClimateChoice, Project};
    use dygn_core::results::calculate;

    use super::{number, tr};

    fn has(key: &str) -> bool {
        crate::_rust_i18n_try_translate("sv", key).is_some()
    }

    /// The captions are written by hand, and the results change with the weather and the physics.
    #[test]
    fn the_film_and_the_website_tell_what_the_program_shows() {
        let mut project = dygn_core::library::example_house();
        let ClimateChoice::Library(place) = &project.site.climate else {
            panic!("the example has a place from the library");
        };
        let climate = Climate::from_library(place).unwrap();
        let bought_kwh_m2 = |project: &Project| {
            let results = calculate(project, &climate).unwrap();
            number(results.bought.total() / results.floor_area_m2, 1)
        };
        let u_w_m2k = |project: &Project| {
            let wall = &project.zones[0].parts[0];
            number(Envelope::part_u_w_m2k(project, wall).unwrap(), 3)
        };
        let (bought, u) = (bought_kwh_m2(&project), u_w_m2k(&project));
        project.constructions[0].layers[0].thickness_m = 0.2;
        let bought = format!("från {bought} till {} kWh/m²", bought_kwh_m2(&project));
        let u = format!("från {u} till {} W/m²K", u_w_m2k(&project));
        let rules = check(&project, &climate, project.level).unwrap();
        let energy = rules.energy_performance.unwrap();
        let limit = number(energy.limit.unwrap(), 1);
        let energy = format!(
            "nu {} kWh/m². Gränsvärdet är {limit} kWh",
            number(energy.value, 1)
        );
        let website = include_str!("../../../site/index.html");
        for (text, figures) in [
            (tr("film.u_value").as_ref(), &u),
            (tr("film.balance").as_ref(), &bought),
            (website, &bought),
            (tr("film.rules").as_ref(), &energy),
        ] {
            assert!(text.contains(figures.as_str()), "{figures}");
        }
    }

    #[test]
    fn file_errors_identify_the_operation_path_and_cause() {
        let path = Path::new("test.dygn");
        let error = std::io::ErrorKind::PermissionDenied.into();
        let read = super::io_error("error.read_file", path, &error);
        let write = super::io_error("error.write_file", path, &error);
        assert_ne!(read, write);
        for message in [read, write] {
            assert!(message.contains("test.dygn"));
            assert!(message.contains(super::tr("error.permission_denied").as_ref()));
        }
    }

    #[test]
    fn a_finding_says_which_row_and_what_is_allowed() {
        use dygn_core::validate::validate;

        let mut project = dygn_core::library::example_house();
        project.zones[0].windows[0].area_m2 = 0.0;
        project.zones[0].windows[0].name = " ".to_owned();
        project.constructions[0].layers[1].thickness_m = 30.0;
        project.air_handling_units[0].heat_recovery = Some(1.2);
        project.operating_cases[0].heat_to_c = 90.0;
        let shade = dygn_core::model::Shade {
            left: Some(dygn_core::model::SideScreen {
                depth_m: 0.5,
                distance_m: -1.0,
            }),
            obstacles: vec![dygn_core::model::Obstacle {
                name: "Grannhus".to_owned(),
                to_deg: 90.0,
                height_deg: 95.0,
                ..Default::default()
            }],
            ..Default::default()
        };
        project.shades = vec![shade];
        let texts: Vec<String> = validate(&project)
            .iter()
            .map(|finding| super::finding(finding).to_string())
            .collect();
        for expected in [
            "Fönster och dörrar, rad 1: Yta saknas.",
            "”Tjocklek” ska vara större än 0 och högst 20\u{a0}000 mm.",
            "”Temperaturverkningsgrad” ska vara mellan 0 och 100 %.",
            "”Från öppningen till vänstra skärmen” ska vara mellan 0 och 1\u{a0}000 m.",
            "Grannhus: ”Höjd som vinkel” ska vara större än 0 och högst 89 °.",
            "”Börvärde för värme” ska vara mellan \u{2212}30 och 40 °C.",
        ] {
            assert!(
                texts.iter().any(|text| text.ends_with(expected)),
                "{texts:#?}"
            );
        }
        project.zones[0].name.clear();
        assert_eq!(super::place(&project, super::Place::Zone(1)), "Utan namn");
    }

    /// Every string literal in a source file, up to its tests.
    fn literals(path: &Path) -> Vec<String> {
        let source = std::fs::read_to_string(path).unwrap();
        let production = source.split("#[cfg(test)]").next().unwrap();
        production
            .split('"')
            .skip(1)
            .step_by(2)
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn every_text_that_the_code_asks_for_exists() {
        let app = Path::new(env!("CARGO_MANIFEST_DIR"));
        let texts = std::fs::read_to_string(app.join("locales/sv.yml")).unwrap();
        let sections: BTreeSet<&str> = texts
            .lines()
            .filter_map(|line| line.strip_suffix(':'))
            .filter(|s| !s.starts_with(' '))
            .collect();
        let sources = std::fs::read_dir(app.join("src"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .chain([app.join("examples/film.rs")]);
        let mut missing = Vec::new();
        for path in sources {
            for text in literals(&path) {
                let is_key = text.split_once('.').is_some_and(|(section, rest)| {
                    sections.contains(section)
                        && !rest.is_empty()
                        && rest
                            .chars()
                            .all(|c| c.is_ascii_lowercase() || c == '_' || c.is_ascii_digit())
                        && !rest.ends_with('_')
                        && rest != "css"
                });
                if is_key && !has(&text) {
                    missing.push(text);
                }
            }
        }
        assert_eq!(missing, Vec::<String>::new());
    }

    /// The names of fields in findings and forms are put together, so they are looked up here.
    #[test]
    fn every_field_has_a_name() {
        let app = Path::new(env!("CARGO_MANIFEST_DIR"));
        let is_unit = |text: &String| ["met", "clo"].contains(&text.as_str());
        let is_table = |text: &str| has(&format!("add.{text}"));
        let is_word = |text: &String| {
            text.len() > 2
                && !is_unit(text)
                && text.chars().all(|c| c.is_ascii_lowercase() || c == '_')
        };
        let mut missing: Vec<String> = literals(&app.join("../dygn-core/src/validate.rs"))
            .into_iter()
            .filter(|text| is_word(text) && !is_table(text) && !has(&format!("field.{text}")))
            .collect();
        missing.extend(
            literals(&app.join("src/pages.rs"))
                .into_iter()
                .filter(|text| {
                    is_word(text)
                        && !["field", "section", "add"]
                            .iter()
                            .any(|kind| has(&format!("{kind}.{text}")))
                }),
        );
        assert_eq!(missing, Vec::<String>::new());
    }
}
