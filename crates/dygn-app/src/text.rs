//! The words on screen, from `locales/`.

use std::io;
use std::path::Path;

use dygn_core::climate::ClimateError;
use dygn_core::compliance::{Compliance, ComplianceError, Level};
use dygn_core::file::FileError;
use dygn_core::model::{Category, EnergyCarrier};
use dygn_core::validate::{Finding, Place, Problem};
use gpui_kit::SharedString;
use rust_i18n::t;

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
    })
}

pub const CATEGORIES: [Category; 9] = [
    Category::SmallHouse,
    Category::Apartments,
    Category::Office,
    Category::Education,
    Category::Hospital,
    Category::LodgingRestaurant,
    Category::Sports,
    Category::RetailCulture,
    Category::Other,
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

pub fn finding(finding: &Finding) -> SharedString {
    let field = |name: &str| tr(&format!("field.{name}"));
    match finding.problem {
        Problem::OutOfRange(name) => t!("problem.out_of_range", field = field(name)),
        Problem::Missing(name) => t!("problem.missing", field = field(name)),
        Problem::NoZones => t!("problem.no_zones"),
        Problem::NoEnvelope => t!("problem.no_envelope"),
        Problem::NonPositiveLoss => t!("problem.non_positive_loss"),
        Problem::NoCoolingSource => t!("problem.no_cooling_source"),
        Problem::InvalidSchedule => t!("problem.invalid_schedule"),
        Problem::InvalidRating => t!("problem.invalid_rating"),
        Problem::ImpossibleCop => t!("problem.impossible_cop"),
        Problem::NoLayers => t!("problem.no_layers"),
        Problem::DuplicateId => t!("problem.duplicate_id"),
        Problem::HeatsAboveAiring => t!("problem.heats_above_airing"),
        Problem::HeatsAboveCooling => t!("problem.heats_above_cooling"),
    }
    .into_owned()
    .into()
}

pub fn place(project: &dygn_core::model::Project, place: Place) -> SharedString {
    let named = |name: Option<&str>| name.unwrap_or_default().to_owned().into();
    match place {
        Place::Site | Place::Project => tr("nav.project"),
        Place::Plant => tr("nav.plant"),
        Place::Construction(id) => named(project.construction(id).map(|c| c.name.as_str())),
        Place::WindowType(id) => named(project.window_type(id).map(|w| w.name.as_str())),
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

pub fn io_error(key: &str, path: &Path, error: &io::Error) -> SharedString {
    let cause = match error.kind() {
        io::ErrorKind::NotFound => tr("error.not_found"),
        io::ErrorKind::PermissionDenied => tr("error.permission_denied"),
        io::ErrorKind::IsADirectory => tr("error.is_directory"),
        io::ErrorKind::ReadOnlyFilesystem => tr("error.read_only"),
        io::ErrorKind::StorageFull => tr("error.storage_full"),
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
        ClimateError::WrongLength(hours) => t!("error.climate_length", hours = hours),
    }
    .into_owned()
    .into()
}

pub fn compliance_error(error: &ComplianceError) -> SharedString {
    match error {
        ComplianceError::NoLevel => tr("error.no_level"),
        ComplianceError::UnknownMunicipality(name) => t!("error.unknown_municipality", name = name)
            .into_owned()
            .into(),
        ComplianceError::ForeignClimate => tr("error.foreign_climate"),
        ComplianceError::BelowMinimumArea => tr("error.below_minimum_area"),
        ComplianceError::NoAirFlow(zone) => {
            t!("error.no_air_flow", zone = zone).into_owned().into()
        }
        ComplianceError::ExcessBuildingGains(zone) => {
            t!("error.excess_building_gains", zone = zone)
                .into_owned()
                .into()
        }
        ComplianceError::CoolingEstimate {
            zone,
            limit_c,
            hours,
        } => t!(
            "error.cooling_estimate",
            zone = zone,
            limit = crate::format::number(*limit_c, 0),
            hours = crate::format::number(*hours as f64, 0)
        )
        .into_owned()
        .into(),
        ComplianceError::Simulation(_) => tr("error.rule_simulation"),
    }
}

pub fn compliance_help(error: &ComplianceError) -> SharedString {
    let message = compliance_error(error);
    let action = match error {
        ComplianceError::NoLevel => tr("error.select_level"),
        ComplianceError::UnknownMunicipality(_) => tr("error.select_municipality"),
        ComplianceError::ForeignClimate => tr("error.select_place"),
        ComplianceError::CoolingEstimate { .. } => tr("error.select_cooling"),
        ComplianceError::NoAirFlow(_) => tr("error.enter_air_flow"),
        _ => return message,
    };
    format!("{message} {action}").into()
}

/// The temperature and the place that Boverket gives it for.
pub fn design_temperature(rules: &Compliance) -> String {
    format!(
        "{} °C ({})",
        crate::format::number(rules.design_temperature_c, 1),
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

    fn has(key: &str) -> bool {
        crate::_rust_i18n_try_translate("sv", key).is_some()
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
        let is_word = |text: &String| {
            text.len() > 2 && text.chars().all(|c| c.is_ascii_lowercase() || c == '_')
        };
        let mut missing: Vec<String> = literals(&app.join("../dygn-core/src/validate.rs"))
            .into_iter()
            .filter(|text| is_word(text) && !has(&format!("field.{text}")))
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
