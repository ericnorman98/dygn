//! The pages that list what a project has of one kind, and add, copy and remove.

use dygn_core::library;
use dygn_core::model::{Exposure, Id, OperatingCase, Project, Zone};
use dygn_core::resolve::with_areas;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, Window, div, px,
};

use crate::detail;
use crate::fields::label;
use crate::format::number;
use crate::nav::{List, Page};
use crate::pages::wall_u_value;
use crate::session::Session;
use crate::text::tr;
use crate::theme::palette;

pub struct ListView {
    session: Entity<Session>,
    list: List,
    _changes: Subscription,
}

/// Asks the window to show another page.
pub struct Open(pub Page);

impl EventEmitter<Open> for ListView {}

fn next_id(list: List, project: &Project) -> Id {
    list.items(project)
        .iter()
        .map(|(id, _)| id + 1)
        .max()
        .unwrap_or(1)
}

/// Whether something in the project refers to the item. Then it can't be removed.
pub fn is_used(list: List, project: &Project, id: Id) -> bool {
    let mut zones = project.zones.iter();
    match list {
        List::Constructions => zones.any(|z| z.parts.iter().any(|p| p.construction == id)),
        List::WindowTypes => zones.any(|z| z.windows.iter().any(|w| w.window_type == id)),
        List::Details => zones.any(|z| z.thermal_bridges.iter().any(|b| b.detail == Some(id))),
        List::OperatingCases => zones.any(|z| z.case_ids().any(|used| used == id)),
        List::AirHandlingUnits => zones.any(|z| z.air_handling_unit == Some(id)),
        List::Zones => {
            let borders = |z: &Zone| {
                z.air_from.iter().any(|air| air.zone == id)
                    || z.parts
                        .iter()
                        .any(|part| part.exposure == Exposure::Zone { id })
            };
            // A building has at least one zone.
            project.zones.len() == 1 || zones.any(borders)
        }
    }
}

macro_rules! copy_item {
    ($items:expr, $id:expr, $new_id:expr) => {
        if let Some(mut copy) = $items.iter().find(|x| x.id == $id).cloned() {
            copy.id = $new_id;
            copy.name = format!("{} ({})", copy.name, tr("new.copy"));
            $items.push(copy);
        }
    };
}

fn copy(list: List, project: &mut Project, id: Id, new_id: Id) {
    match list {
        List::Constructions => copy_item!(project.constructions, id, new_id),
        List::WindowTypes => copy_item!(project.window_types, id, new_id),
        List::Details => copy_item!(project.details, id, new_id),
        List::OperatingCases => copy_item!(project.operating_cases, id, new_id),
        List::AirHandlingUnits => copy_item!(project.air_handling_units, id, new_id),
        List::Zones => copy_item!(project.zones, id, new_id),
    }
}

macro_rules! add_item {
    ($items:expr, $template:expr, $new_id:expr, $name:literal) => {
        if let Some(mut item) = $template.into_iter().next() {
            item.id = $new_id;
            item.name = tr($name).into();
            $items.push(item);
        }
    };
}

fn add(list: List, project: &mut Project, id: Id) {
    match list {
        List::Constructions => {
            add_item!(
                project.constructions,
                library::constructions(),
                id,
                "new.construction"
            );
        }
        List::WindowTypes => {
            add_item!(
                project.window_types,
                library::window_types(),
                id,
                "new.window_type"
            );
        }
        List::Details => {
            add_item!(project.details, [library::detail()], id, "new.detail");
        }
        List::OperatingCases => {
            add_item!(
                project.operating_cases,
                library::operating_cases(),
                id,
                "new.operating_case"
            );
        }
        List::AirHandlingUnits => {
            let units = library::air_handling_units();
            add_item!(
                project.air_handling_units,
                units,
                id,
                "new.air_handling_unit"
            );
        }
        List::Zones => {
            // A new zone starts empty, but with the references of one that works.
            let empty = project.zones.first().map(|zone| Zone {
                parts: Vec::new(),
                windows: Vec::new(),
                thermal_bridges: Vec::new(),
                schedule: Vec::new(),
                supply_air_l_s: 0.0,
                exhaust_air_l_s: 0.0,
                air_from: Vec::new(),
                measures: Vec::new(),
                floor_area_m2: 100.0,
                air_volume_m3: 250.0,
                ..zone.clone()
            });
            add_item!(project.zones, empty, id, "new.zone");
        }
    }
}

fn remove(list: List, project: &mut Project, id: Id) {
    match list {
        List::Constructions => project.constructions.retain(|x| x.id != id),
        List::WindowTypes => project.window_types.retain(|x| x.id != id),
        List::Details => project.details.retain(|x| x.id != id),
        List::OperatingCases => project.operating_cases.retain(|x| x.id != id),
        List::AirHandlingUnits => project.air_handling_units.retain(|x| x.id != id),
        List::Zones => project.zones.retain(|x| x.id != id),
    }
}

fn case_summary(case: &OperatingCase) -> String {
    let heated = format!("{} °C", number(case.heat_to_c, 0));
    case.cool_to_c.map_or(heated.clone(), |cool_to_c| {
        format!("{heated} – {} °C", number(cool_to_c, 0))
    })
}

/// The figure that tells the items of a list apart.
fn summary(list: List, project: &Project, id: Id) -> String {
    match list {
        List::Constructions => project
            .construction(id)
            .map(|c| format!("U {} W/m²K", number(wall_u_value(c), 3))),
        List::WindowTypes => project.window_type(id).map(|w| {
            format!(
                "U {} W/m²K, g {} %",
                number(w.u_w_m2k, 2),
                number(w.solar_factor * 100.0, 0)
            )
        }),
        List::Details => detail::value(project, id).map(|value| match project.detail(id) {
            Some(detail) if detail.is_point => format!("χ {} W/K", number(value, 3)),
            _ => format!("Ψ {} W/mK", number(value, 3)),
        }),
        List::OperatingCases => project.operating_case(id).map(case_summary),
        List::AirHandlingUnits => project.air_handling_unit(id).map(|u| {
            let total = u.supply_fan_kw_per_m3_s + u.exhaust_fan_kw_per_m3_s;
            let fans = format!("SFP {} kW/(m³/s)", number(total, 2));
            u.heat_recovery.map_or(fans.clone(), |share| {
                format!(
                    "{} {} %, {fans}",
                    tr("list.recovery"),
                    number(share * 100.0, 0)
                )
            })
        }),
        List::Zones => project
            .zones
            .iter()
            .find(|z| z.id == id)
            .map(|z| format!("{} m²", number(with_areas(z).floor_area_m2, 0))),
    }
    .unwrap_or_default()
}

impl ListView {
    pub fn new(session: Entity<Session>, list: List, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| Self {
            _changes: cx.observe(&session, |_, _, cx| cx.notify()),
            session,
            list,
        })
    }

    fn change_then_open(&self, change: impl FnOnce(&mut Project, Id), cx: &mut Context<Self>) {
        let list = self.list;
        let id = next_id(list, self.session.read(cx).project());
        self.session
            .update(cx, |session, cx| session.edit_layout(|p| change(p, id), cx));
        cx.emit(Open(Page::Item(list, id)));
    }
}

impl Render for ListView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let list = self.list;
        let project = self.session.read(cx).project().clone();
        let is_only = list.items(&project).len() == 1;
        let rows = list.items(&project).into_iter().map(|(id, name)| {
            let button = |action: &str, icon: IconName| {
                let tip = tr(&format!("action.{action}"));
                Button::new(SharedString::from(format!("{action}-{id}")))
                    .ghost()
                    .small()
                    .icon(icon)
                    .accessibility_label(format!("{tip}: {name}"))
                    .tooltip(tip)
            };
            let in_use = is_used(list, &project, id);
            h_flex()
                .py_1()
                .gap_2()
                .border_b_1()
                .border_color(p.line)
                .child(
                    h_flex().flex_1().child(
                        Button::new(SharedString::from(format!("open-{id}")))
                            .ghost()
                            .small()
                            .label(name.clone())
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(Open(Page::Item(list, id)));
                            })),
                    ),
                )
                .child(
                    div()
                        .w(px(260.0))
                        .child(label(summary(list, &project, id).into(), cx)),
                )
                .child(button("copy", IconName::Copy).on_click(cx.listener(
                    move |view, _, _, cx| {
                        view.change_then_open(|p, new_id| copy(list, p, id, new_id), cx);
                    },
                )))
                .child(
                    button(
                        match (in_use, list) {
                            (true, List::Zones) if is_only => "remove_last_zone",
                            (true, _) => "remove_in_use",
                            (false, _) => "remove",
                        },
                        IconName::Close,
                    )
                    .disabled(in_use)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.session.update(cx, |session, cx| {
                            session.edit_layout(|p| remove(list, p, id), cx);
                        });
                    })),
                )
        });
        let rows: Vec<_> = rows.collect();
        v_flex().w_full().max_w(px(820.0)).children(rows).child(
            h_flex().pt_3().child(
                Button::new("add-item")
                    .small()
                    .outline()
                    .icon(IconName::Plus)
                    .label(tr("action.add"))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.change_then_open(|p, new_id| add(list, p, new_id), cx);
                    })),
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use dygn_core::model::AirFrom;
    use dygn_core::validate::{Finding, Place, Problem, validate};

    use super::*;

    #[test]
    fn new_items_and_copies_can_be_completed_and_removed_again() {
        for list in List::ALL {
            let mut project = library::example_house();
            let before = project.clone();
            let id = next_id(list, &project);
            add(list, &mut project, id);
            if list == List::Zones {
                // Starting with invented walls would make an unfinished zone look usable.
                assert_eq!(
                    validate(&project),
                    [Finding {
                        place: Place::Zone(id),
                        row: None,
                        problem: Problem::NoEnvelope
                    }]
                );
                project.zones[1]
                    .parts
                    .push(before.zones[0].parts[0].clone());
            }
            assert_eq!(validate(&project), [], "{list:?}");
            copy(list, &mut project, id, id + 1);
            assert_eq!(validate(&project), [], "{list:?}");
            assert_eq!(list.items(&project).len(), list.items(&before).len() + 2);
            assert!(!is_used(list, &project, id));
            remove(list, &mut project, id);
            remove(list, &mut project, id + 1);
            assert_eq!(project, before, "{list:?}");
        }
    }

    #[test]
    fn what_the_example_house_uses_is_kept() {
        let project = library::example_house();
        assert!(is_used(List::Constructions, &project, 1));
        assert!(is_used(List::OperatingCases, &project, 1));
        assert!(is_used(List::Zones, &project, 1), "the only zone");
        assert!(!is_used(List::Constructions, &project, 7));
    }

    #[test]
    fn a_zone_that_another_borders_on_is_kept() {
        let mut project = library::example_house();
        for id in [2, 3] {
            add(List::Zones, &mut project, id);
        }
        assert!(!is_used(List::Zones, &project, 2));
        project.zones[0].parts[0].exposure = Exposure::Zone { id: 2 };
        project.zones[1].air_from.push(AirFrom {
            zone: 3,
            flow_l_s: 10.0,
        });
        let used = [1, 2, 3].map(|id| is_used(List::Zones, &project, id));
        assert_eq!(used, [false, true, true]);
    }
}
