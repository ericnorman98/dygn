//! The places in the program, as shown in the navigation.

use dygn_core::doubts::Doubt;
use dygn_core::model::{Exposure, Id, Project};
use dygn_core::validate::{Finding, Place, Problem};
use gpui_kit::SharedString;
use gpui_kit::component::tree::TreeItem;

use crate::text::tr;

/// The lists in a project that the user adds to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum List {
    Constructions,
    WindowTypes,
    Details,
    OperatingCases,
    AirHandlingUnits,
    Zones,
}

/// What a zone has besides its general page. Each one is a page of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZonePart {
    Surfaces,
    Windows,
    ThermalBridges,
    Ventilation,
    Operation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Project,
    List(List),
    /// For a zone, its general page.
    Item(List, Id),
    ZonePart(ZonePart, Id),
    Plant,
    Balance,
    Losses,
    Flows,
    Hours,
    Rules,
}

/// Where to go: a page, and the field on it to go on in. A field in a table is called
/// `table-row-field`, and `table-row` is the first field of a row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub page: Page,
    pub field: Option<SharedString>,
}

impl From<Page> for Target {
    fn from(page: Page) -> Self {
        Self { page, field: None }
    }
}

impl Target {
    pub fn field(page: Page, field: impl Into<SharedString>) -> Self {
        Self {
            page,
            field: Some(field.into()),
        }
    }

    pub fn row(page: Page, table: &str, index: usize) -> Self {
        Self::field(page, format!("{table}-{index}"))
    }

    /// Where the user puts something right.
    pub fn of(finding: &Finding) -> Self {
        let field = match finding.problem {
            Problem::OutOfRange { field, .. } | Problem::Missing(field) => Some(field),
            _ => None,
        };
        let page = match (finding.place, &finding.row) {
            (Place::Zone(id), Some(row)) => ZonePart::with_table(row.table)
                .map_or(Page::Item(List::Zones, id), |part| Page::ZonePart(part, id)),
            (Place::Zone(id), None) => ZonePart::with_problem(&finding.problem)
                .map_or(Page::Item(List::Zones, id), |part| Page::ZonePart(part, id)),
            (place, _) => Page::of(place),
        };
        match (&finding.row, field) {
            (Some(row), Some(field)) => {
                Self::field(page, format!("{}-{}-{field}", row.table, row.index))
            }
            (Some(row), None) => Self::row(page, row.table, row.index),
            (None, Some(field)) => Self::field(page, field),
            (None, None) => page.into(),
        }
    }

    /// Where the user looks at something doubtful. `place` is where it is in the project.
    pub fn of_doubt(doubt: &Doubt, place: Place) -> Self {
        let Place::Zone(id) = place else {
            return Page::of(place).into();
        };
        let general = Page::Item(List::Zones, id);
        let part = |part| Page::ZonePart(part, id);
        match doubt {
            Doubt::RoomHeight { .. } => Self::field(general, "air_volume"),
            Doubt::LivedInLikeAHome { .. } => Self::field(general, "operating_case"),
            Doubt::Without(_) | Doubt::MostlyWindows { .. } | Doubt::PartitionTwice { .. } => {
                part(ZonePart::Surfaces).into()
            }
            Doubt::WindowFacesElsewhere { window, .. } => {
                let field = format!("windows-{window}-azimuth");
                Self::field(part(ZonePart::Windows), field)
            }
            Doubt::EmptyBridge { bridge, .. } => {
                let field = format!("thermal_bridges-{bridge}-length");
                Self::field(part(ZonePart::ThermalBridges), field)
            }
            Doubt::UnevenAir { .. } => Self::field(part(ZonePart::Ventilation), "supply_air"),
            Doubt::BoostWhileHeating { .. } => {
                Self::field(part(ZonePart::Ventilation), "boost_from")
            }
            Doubt::HeatedFloorNeverAlone { .. } => {
                Self::field(part(ZonePart::Ventilation), "max_heating")
            }
            Doubt::DryCooling(_) => part(ZonePart::Ventilation).into(),
            _ => general.into(),
        }
    }
}

impl ZonePart {
    pub const ALL: [Self; 5] = [
        Self::Surfaces,
        Self::Windows,
        Self::ThermalBridges,
        Self::Ventilation,
        Self::Operation,
    ];

    fn key(self) -> &'static str {
        match self {
            Self::Surfaces => "surfaces",
            Self::Windows => "windows",
            Self::ThermalBridges => "thermal_bridges",
            Self::Ventilation => "ventilation",
            Self::Operation => "operation",
        }
    }

    fn with_table(table: &str) -> Option<Self> {
        Some(match table {
            "parts" | "measures" => Self::Surfaces,
            "windows" => Self::Windows,
            "thermal_bridges" => Self::ThermalBridges,
            "air_from" => Self::Ventilation,
            "schedule" => Self::Operation,
            _ => return None,
        })
    }

    fn with_problem(problem: &Problem) -> Option<Self> {
        match problem {
            Problem::NoEnvelope | Problem::NonPositiveLoss => Some(Self::Surfaces),
            Problem::ReversedBoost | Problem::CoolerTooWarm => Some(Self::Ventilation),
            Problem::OutOfRange { field, .. } | Problem::Missing(field) => {
                let general = [
                    "name",
                    "category",
                    "floor_area",
                    "air_volume",
                    "storeys",
                    "operating_case",
                ];
                (!general.contains(field)).then_some(Self::Ventilation)
            }
            _ => None,
        }
    }

    /// How many rows the page has, where that says something.
    pub fn count(self, project: &Project, id: Id) -> Option<usize> {
        let zone = project.zones.iter().find(|zone| zone.id == id)?;
        match self {
            Self::Surfaces => Some(zone.parts.len()),
            Self::Windows => Some(zone.windows.len()),
            Self::ThermalBridges => Some(zone.thermal_bridges.len()),
            Self::Operation => Some(zone.schedule.len()),
            Self::Ventilation => None,
        }
    }

    pub fn title(self) -> SharedString {
        tr(&format!("zone_part.{}", self.key()))
    }
}

impl List {
    pub const ALL: [Self; 6] = [
        Self::Zones,
        Self::Constructions,
        Self::WindowTypes,
        Self::Details,
        Self::OperatingCases,
        Self::AirHandlingUnits,
    ];
    /// What the zones refer to. The same things can be used in several places.
    const LIBRARY: [Self; 5] = [
        Self::Constructions,
        Self::WindowTypes,
        Self::Details,
        Self::OperatingCases,
        Self::AirHandlingUnits,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Constructions => "constructions",
            Self::WindowTypes => "window_types",
            Self::Details => "details",
            Self::OperatingCases => "operating_cases",
            Self::AirHandlingUnits => "air_handling",
            Self::Zones => "zones",
        }
    }

    pub fn title(self) -> SharedString {
        tr(&format!("nav.{}", self.key()))
    }

    pub fn items(self, project: &Project) -> Vec<(Id, SharedString)> {
        fn pairs<'a>(list: impl Iterator<Item = (Id, &'a String)>) -> Vec<(Id, SharedString)> {
            list.map(|(id, name)| (id, name.clone().into())).collect()
        }
        match self {
            Self::Constructions => pairs(project.constructions.iter().map(|x| (x.id, &x.name))),
            Self::WindowTypes => pairs(project.window_types.iter().map(|x| (x.id, &x.name))),
            Self::Details => pairs(project.details.iter().map(|x| (x.id, &x.name))),
            Self::OperatingCases => pairs(project.operating_cases.iter().map(|x| (x.id, &x.name))),
            Self::AirHandlingUnits => {
                pairs(project.air_handling_units.iter().map(|x| (x.id, &x.name)))
            }
            Self::Zones => pairs(project.zones.iter().map(|x| (x.id, &x.name))),
        }
    }
}

impl Page {
    pub const RESULTS: [Self; 5] = [
        Self::Balance,
        Self::Losses,
        Self::Flows,
        Self::Hours,
        Self::Rules,
    ];

    pub fn id(self) -> SharedString {
        match self {
            Self::Project => "project".into(),
            Self::List(list) => list.key().into(),
            Self::Item(list, id) => format!("{}-{id}", list.key()).into(),
            Self::ZonePart(part, id) => format!("zones-{id}-{}", part.key()).into(),
            Self::Plant => "plant".into(),
            Self::Balance => "balance".into(),
            Self::Losses => "losses".into(),
            Self::Flows => "flows".into(),
            Self::Hours => "hours".into(),
            Self::Rules => "rules".into(),
        }
    }

    pub fn title(self, project: &Project) -> SharedString {
        match self {
            Self::List(list) => list.title(),
            Self::Item(list, id) => list
                .items(project)
                .into_iter()
                .find(|(other, _)| *other == id)
                .map(|(_, name)| name)
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| tr("problem.unnamed")),
            Self::ZonePart(_, id) => Self::Item(List::Zones, id).title(project),
            Self::Project => tr("nav.project"),
            Self::Plant => tr("nav.plant"),
            Self::Balance => tr("nav.balance"),
            Self::Losses => tr("nav.losses"),
            Self::Flows => tr("nav.flows"),
            Self::Hours => tr("nav.hours"),
            Self::Rules => tr("nav.rules"),
        }
    }

    pub fn is_result(self) -> bool {
        Self::RESULTS.contains(&self)
    }

    /// Where the user goes to put a problem right.
    pub fn of(place: Place) -> Self {
        match place {
            Place::Site | Place::Project => Self::Project,
            Place::Plant => Self::Plant,
            Place::Construction(id) => Self::Item(List::Constructions, id),
            Place::WindowType(id) => Self::Item(List::WindowTypes, id),
            Place::Detail(id) => Self::Item(List::Details, id),
            Place::OperatingCase(id) => Self::Item(List::OperatingCases, id),
            Place::AirHandlingUnit(id) => Self::Item(List::AirHandlingUnits, id),
            Place::Zone(id) => Self::Item(List::Zones, id),
        }
    }

    /// The page that stands for this one in the navigation.
    pub fn in_navigation(self) -> Self {
        match self {
            Self::ZonePart(_, id) => Self::Item(List::Zones, id),
            page => page,
        }
    }

    /// The page itself, or the list that its item was in before it was removed.
    pub fn or_list(self, project: &Project) -> Self {
        match self.in_navigation() {
            Self::Item(list, id) if !list.items(project).iter().any(|(other, _)| *other == id) => {
                Self::List(list)
            }
            _ => self,
        }
    }
}

/// Something the user can look for.
pub struct Find {
    pub title: SharedString,
    /// Other words for it.
    pub words: SharedString,
    pub target: Target,
}

/// Everything that can be looked for: the pages, and what is on them under the names people use.
pub fn finds(project: &Project) -> Vec<Find> {
    let page = |page: Page| Find {
        title: page.title(project),
        words: SharedString::default(),
        target: page.into(),
    };
    let mut finds = vec![page(Page::Project), page(Page::Plant)];
    finds.extend(Page::RESULTS.map(page));
    for list in List::ALL {
        finds.push(page(Page::List(list)));
        let items = list.items(project).into_iter();
        finds.extend(items.map(|(id, _)| page(Page::Item(list, id))));
    }
    for zone in &project.zones {
        finds.extend(ZonePart::ALL.map(|part| Find {
            title: format!("{} – {}", zone.name, part.title()).into(),
            words: SharedString::default(),
            target: Page::ZonePart(part, zone.id).into(),
        }));
    }
    let topic = |(key, target): (&str, Target)| Find {
        title: tr(&format!("topic.{key}")),
        words: tr(&format!("topic_words.{key}")),
        target,
    };
    finds.extend(topics(project).into_iter().map(topic));
    finds
}

/// What engineers look for by name, and where it is.
fn topics(project: &Project) -> Vec<(&'static str, Target)> {
    let plant = |field: &'static str| Target::field(Page::Plant, field);
    let mut topics = vec![
        ("climate_file", Target::field(Page::Project, "climate")),
        ("costs", Page::Project.into()),
        ("heat_pumps", plant("heat_pumps-0")),
        ("boreholes", plant("borehole_rows")),
        ("cooling", plant("cooling_source")),
        ("free_cooling", plant("free_cooling_source")),
        ("solar_cells", plant("solar_cells-0")),
        ("solar_collector", plant("collector_efficiency")),
        ("battery", plant("battery_capacity")),
        ("hot_water", plant("hot_water_temperature")),
        ("deductions", plant("outdoor_air_deduction")),
        ("level", Page::Rules.into()),
        ("loads", Page::List(List::OperatingCases).into()),
        ("shading", Page::List(List::WindowTypes).into()),
        ("bridge_details", Page::List(List::Details).into()),
    ];
    if let Some(zone) = project.zones.first() {
        let part = |part, field: &'static str| Target::field(Page::ZonePart(part, zone.id), field);
        topics.extend([
            (
                "thermal_bridges",
                part(ZonePart::ThermalBridges, "thermal_bridges-0"),
            ),
            ("orientation", part(ZonePart::Windows, "windows-0-azimuth")),
            ("horizon", part(ZonePart::Windows, "windows-0-horizon")),
            ("ground", part(ZonePart::Surfaces, "parts-0-exposure")),
            ("measures", part(ZonePart::Surfaces, "measures-0")),
            ("airflow", part(ZonePart::Ventilation, "supply_air")),
            ("humidity", part(ZonePart::Ventilation, "lowest_humidity")),
            ("schedule", part(ZonePart::Operation, "schedule-0")),
        ]);
        let mut parts = zone.parts.iter();
        // The pipes are in the floor, and the floor is a part of the library.
        let floor = parts.find(|part| match part.exposure {
            Exposure::Ground { .. } => true,
            Exposure::Outdoor(orientation) => orientation.tilt_deg > 90.0,
            _ => false,
        });
        let floor = floor.map_or(Page::List(List::Constructions), |floor| {
            Page::Item(List::Constructions, floor.construction)
        });
        topics.push(("floor_heating", floor.into()));
    }
    topics
}

/// The navigation, together with the page of every item in it. The headings have no page.
pub fn tree(project: &Project, open: &[List]) -> (Vec<TreeItem>, Vec<(SharedString, Page)>) {
    let mut pages = Vec::new();
    let mut leaf = |page: Page| {
        pages.push((page.id(), page));
        TreeItem::new(page.id(), page.title(project))
    };
    let mut branch = |list: List| {
        let items = list.items(project).into_iter();
        let children: Vec<_> = items.map(|(id, _)| leaf(Page::Item(list, id))).collect();
        leaf(Page::List(list))
            .children(children)
            .expanded(open.contains(&list))
    };
    let zones = branch(List::Zones);
    let library = List::LIBRARY.map(&mut branch);
    let heading = |key: &str| {
        TreeItem::new(format!("heading-{key}"), tr(&format!("nav.heading_{key}"))).disabled(true)
    };
    let mut items = vec![
        leaf(Page::Project),
        heading("building"),
        zones,
        leaf(Page::Plant),
    ];
    items.push(heading("library"));
    items.extend(library);
    items.push(heading("results"));
    items.extend(Page::RESULTS.map(leaf));
    (items, pages)
}

#[cfg(test)]
mod tests {
    use dygn_core::library::example_house;
    use dygn_core::validate::validate;

    use super::*;

    #[test]
    fn a_fault_leads_to_its_field() {
        let targets = |change: fn(&mut Project)| {
            let mut project = example_house();
            change(&mut project);
            validate(&project)
                .iter()
                .map(Target::of)
                .collect::<Vec<_>>()
        };
        let zone = |part| Page::ZonePart(part, 1);
        let field = |page, name: &'static str| vec![Target::field(page, name)];
        assert_eq!(
            targets(|p| p.zones[0].windows[2].area_m2 = 0.0),
            field(zone(ZonePart::Windows), "windows-2-area")
        );
        assert_eq!(
            targets(|p| p.zones[0].thermal_bridges[1].psi_w_mk = f64::NAN),
            field(zone(ZonePart::ThermalBridges), "thermal_bridges-1-psi")
        );
        assert_eq!(
            targets(|p| p.zones[0].floor_area_m2 = 0.0),
            field(Page::Item(List::Zones, 1), "floor_area")
        );
        assert_eq!(
            targets(|p| p.zones[0].supply_air_l_s = -1.0),
            field(zone(ZonePart::Ventilation), "supply_air")
        );
        assert_eq!(
            targets(|p| p.plant.hot_water_c = 0.0),
            field(Page::Plant, "hot_water_temperature")
        );
        assert_eq!(
            targets(|p| {
                p.zones[0].parts.clear();
                p.zones[0].windows.clear();
            }),
            [Target::from(zone(ZonePart::Surfaces))]
        );
    }

    #[test]
    fn a_page_of_something_removed_becomes_its_list() {
        let project = example_house();
        let part = |id| Page::ZonePart(ZonePart::Windows, id);
        assert_eq!(part(1).or_list(&project), part(1));
        assert_eq!(part(9).or_list(&project), Page::List(List::Zones));
        let missing = Page::Item(List::Constructions, 99);
        assert_eq!(missing.or_list(&project), Page::List(List::Constructions));
        assert_eq!(Page::Balance.or_list(&project), Page::Balance);
    }
}
