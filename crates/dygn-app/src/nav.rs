//! The places in the program, as shown in the navigation.

use dygn_core::model::{Id, Project};
use dygn_core::validate::Place;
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Project,
    List(List),
    Item(List, Id),
    Plant,
    Balance,
    Flows,
    Hours,
    Rules,
}

impl List {
    pub const ALL: [Self; 6] = [
        Self::Constructions,
        Self::WindowTypes,
        Self::Details,
        Self::OperatingCases,
        Self::AirHandlingUnits,
        Self::Zones,
    ];

    fn key(self) -> &'static str {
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
    pub const RESULTS: [Self; 4] = [Self::Balance, Self::Flows, Self::Hours, Self::Rules];

    pub fn id(self) -> SharedString {
        match self {
            Self::Project => "project".into(),
            Self::List(list) => list.key().into(),
            Self::Item(list, id) => format!("{}-{id}", list.key()).into(),
            Self::Plant => "plant".into(),
            Self::Balance => "balance".into(),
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
                .map_or_else(|| list.title(), |(_, name)| name),
            Self::Project => tr("nav.project"),
            Self::Plant => tr("nav.plant"),
            Self::Balance => tr("nav.balance"),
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

    pub fn exists(self, project: &Project) -> bool {
        match self {
            Self::Item(list, id) => list.items(project).iter().any(|(other, _)| *other == id),
            _ => true,
        }
    }
}

/// The navigation, together with the page of every item in it.
pub fn tree(project: &Project, open: &[List]) -> (Vec<TreeItem>, Vec<(SharedString, Page)>) {
    let mut pages = Vec::new();
    let mut leaf = |page: Page| {
        pages.push((page.id(), page));
        TreeItem::new(page.id(), page.title(project))
    };
    let mut items = vec![leaf(Page::Project)];
    for list in List::ALL {
        let children: Vec<TreeItem> = list
            .items(project)
            .into_iter()
            .map(|(id, _)| leaf(Page::Item(list, id)))
            .collect();
        items.push(
            leaf(Page::List(list))
                .children(children)
                .expanded(open.contains(&list)),
        );
    }
    items.push(leaf(Page::Plant));
    items.extend(Page::RESULTS.map(leaf));
    (items, pages)
}
