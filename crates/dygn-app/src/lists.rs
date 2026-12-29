//! The pages that list what a project has of one kind, and add, copy and remove.

use dygn_core::library;
use dygn_core::model::{Construction, Exposure, Id, OperatingCase, Project, Shade, Zone};
use dygn_core::resolve::with_areas;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, Subscription, Window, div, px,
};
use rust_i18n::t;

use crate::detail;
use crate::fields::label;
use crate::form::tell_removed;
use crate::format::number;
use crate::nav::{List, Page, Target, ZonePart};
use crate::pages::wall_u_value;
use crate::session::Session;
use crate::text::tr;
use crate::theme::palette;

pub struct ListView {
    session: Entity<Session>,
    list: List,
    _changes: Subscription,
}

fn next_id(list: List, project: &Project) -> Id {
    list.items(project)
        .iter()
        .map(|(id, _)| id + 1)
        .max()
        .unwrap_or(1)
}

/// What refers to an item, and where that is.
pub fn users(list: List, project: &Project, id: Id) -> Vec<(SharedString, Target)> {
    let mut users = Vec::new();
    for zone in &project.zones {
        let general = Page::Item(List::Zones, zone.id);
        let mut add = |uses: bool, target: Target, thing: Option<&str>| {
            if uses {
                let name = thing.map_or_else(
                    || zone.name.clone(),
                    |thing| format!("{} – {thing}", zone.name),
                );
                users.push((name.into(), target));
            }
        };
        let part = |part| Target::from(Page::ZonePart(part, zone.id));
        let row = |part, table, index| Target::row(Page::ZonePart(part, zone.id), table, index);
        match list {
            List::Constructions => {
                for (i, x) in zone.parts.iter().enumerate() {
                    let uses = x.construction == id;
                    add(uses, row(ZonePart::Surfaces, "parts", i), Some(&x.name));
                }
            }
            List::WindowTypes => {
                for (i, x) in zone.windows.iter().enumerate() {
                    let uses = x.window_type == id;
                    add(uses, row(ZonePart::Windows, "windows", i), Some(&x.name));
                }
            }
            List::Shades => {
                for (i, x) in zone.windows.iter().enumerate() {
                    let uses = x.shade == Some(id);
                    add(uses, row(ZonePart::Windows, "windows", i), Some(&x.name));
                }
            }
            List::Details => {
                for (i, x) in zone.thermal_bridges.iter().enumerate() {
                    let uses = x.detail == Some(id);
                    add(
                        uses,
                        row(ZonePart::ThermalBridges, "thermal_bridges", i),
                        Some(&x.name),
                    );
                }
            }
            List::OperatingCases => {
                let general = Target::field(general, "operating_case");
                add(zone.operating_case == id, general, None);
                let mut times = zone.schedule.iter();
                let uses = times.any(|rule| rule.operating_case == id);
                let name = tr("section.schedule");
                add(uses, part(ZonePart::Operation), Some(&name));
            }
            List::AirHandlingUnits => {
                let uses = zone.air_handling_unit == Some(id);
                let page = Page::ZonePart(ZonePart::Ventilation, zone.id);
                add(uses, Target::field(page, "air_handling_unit"), None);
            }
            List::Zones => {
                let exposure = Exposure::Zone { id };
                for (i, x) in zone.parts.iter().enumerate() {
                    let uses = x.exposure == exposure;
                    add(uses, row(ZonePart::Surfaces, "parts", i), Some(&x.name));
                }
                let uses = zone.air_from.iter().any(|air| air.zone == id);
                let name = tr("section.air_from");
                add(uses, part(ZonePart::Ventilation), Some(&name));
            }
        }
    }
    users
}

/// Whether the item can't be removed, since something refers to it or a building needs it.
pub fn is_used(list: List, project: &Project, id: Id) -> bool {
    let is_only_zone = list == List::Zones && project.zones.len() == 1;
    is_only_zone || !users(list, project, id).is_empty()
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
        List::Shades => copy_item!(project.shades, id, new_id),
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
            // One layer to go on from. A whole wall would have to be taken apart first.
            let one_layer = library::constructions().into_iter().next();
            let one_layer = one_layer.map(|wall| Construction {
                layers: wall.layers.into_iter().take(1).collect(),
                ..wall
            });
            add_item!(project.constructions, one_layer, id, "new.construction");
        }
        List::WindowTypes => {
            add_item!(
                project.window_types,
                library::window_types(),
                id,
                "new.window_type"
            );
        }
        List::Shades => {
            add_item!(project.shades, [Shade::default()], id, "new.shade");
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
                floor_area_m2: 0.0,
                air_volume_m3: 0.0,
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
        List::Shades => project.shades.retain(|x| x.id != id),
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

fn shade_summary(shade: &Shade) -> String {
    let overhang = shade.overhang.map(|overhang| {
        if overhang.depth_m == 0.0 {
            return tr("list.overhang_unmeasured").into();
        }
        let depth = number(overhang.depth_m, 2);
        t!("list.overhang", depth = depth).into_owned()
    });
    let has_screens = shade.left.is_some() || shade.right.is_some();
    let screens = has_screens.then(|| tr("list.screens").into());
    let count = shade.obstacles.len();
    let obstacles = (count > 0).then(|| t!("list.obstacles", count = count).into_owned());
    let all: Vec<String> = [overhang, screens, obstacles]
        .into_iter()
        .flatten()
        .collect();
    if all.is_empty() {
        tr("list.shades_nothing").into()
    } else {
        all.join(", ")
    }
}

/// The figure that tells the items of a list apart.
fn summary(list: List, project: &Project, id: Id) -> String {
    match list {
        List::Constructions => project
            .construction(id)
            .map(|c| format!("U {} W/m²K", number(wall_u_value(c), 3))),
        List::WindowTypes => project.window_type(id).map(|w| {
            let glass = format!(
                "U {} W/m²K, g {} %",
                number(w.u_w_m2k, 2),
                number(w.solar_factor * 100.0, 0)
            );
            match w.shading {
                Some(_) => format!("{glass}, {}", tr("list.shaded")),
                None => glass,
            }
        }),
        List::Shades => project.shade(id).map(shade_summary),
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

    /// Makes a new item and goes to its name.
    fn change_then_open(&self, change: impl FnOnce(&mut Project, Id), cx: &mut Context<Self>) {
        let list = self.list;
        let id = next_id(list, self.session.read(cx).project());
        let name = Target::field(Page::Item(list, id), "name");
        self.session.update(cx, |session, cx| {
            session.edit_then_go(name, |p| change(p, id), cx)
        });
    }
}

impl Render for ListView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let list = self.list;
        let project = self.session.read(cx).project().clone();
        let is_only = list.items(&project).len() == 1;
        let rows = list.items(&project).into_iter().map(|(id, name)| {
            let name = if name.trim().is_empty() {
                tr("problem.unnamed")
            } else {
                name
            };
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
            let users = users(list, &project, id);
            let used_in = users.first().map(|(first, _)| match users.len() {
                1 => first.clone(),
                count => t!("list.used_in_more", first = first, count = count - 1)
                    .into_owned()
                    .into(),
            });
            h_flex()
                .py_1()
                .gap_2()
                .border_b_1()
                .border_color(p.line)
                .child(
                    // A long name gives way to the buttons.
                    h_flex().flex_1().min_w(px(0.0)).overflow_hidden().child(
                        Button::new(SharedString::from(format!("open-{id}")))
                            .ghost()
                            .small()
                            .label(name.clone())
                            .tooltip(name.clone())
                            .on_click(cx.listener(move |view, _, _, cx| {
                                let page = Page::Item(list, id);
                                view.session
                                    .update(cx, |session, cx| session.go_to(page, cx));
                            })),
                    ),
                )
                .child(
                    v_flex()
                        .w(px(260.0))
                        .flex_shrink_0()
                        .child(label(summary(list, &project, id).into(), cx))
                        .children(used_in.map(|used_in| {
                            let used_in = t!("list.used_in", users = used_in).into_owned();
                            div().truncate().child(label(used_in.into(), cx))
                        })),
                )
                .child(button("copy", IconName::Copy).on_click(cx.listener(
                    move |view, _, _, cx| {
                        view.change_then_open(|p, new_id| copy(list, p, id, new_id), cx);
                    },
                )))
                .child({
                    let removed = name.clone();
                    button(
                        match (in_use, list) {
                            (true, List::Zones) if is_only => "remove_last_zone",
                            (true, _) => "remove_in_use",
                            (false, _) => "remove",
                        },
                        IconName::Close,
                    )
                    .disabled(in_use)
                    .on_click(cx.listener(
                        move |view, event: &gpui_kit::ClickEvent, window, cx| {
                            // The second click of two would hit the item below.
                            if event.click_count() > 1 {
                                return;
                            }
                            view.session.update(cx, |session, cx| {
                                let page = Page::List(list);
                                session.edit_then_go(page, |p| remove(list, p, id), cx);
                            });
                            tell_removed(&removed, window, cx);
                        },
                    ))
                })
        });
        let rows: Vec<_> = rows.collect();
        let hint = label(tr(&format!("list.hint_{}", list.key())), cx);
        // Who looks for thermal bridges finds this list first, and most of them are in the zones.
        let zone = project.zones.first().filter(|_| list == List::Details);
        let to_bridges = zone.map(|zone| {
            let page = Page::ZonePart(ZonePart::ThermalBridges, zone.id);
            Button::new("to-bridges")
                .link()
                .small()
                .label(tr("list.to_bridges"))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.session
                        .update(cx, |session, cx| session.go_to(page, cx));
                }))
        });
        let hint = h_flex()
            .flex_wrap()
            .gap_x_2()
            .pb_3()
            .child(hint)
            .children(to_bridges);
        let page = v_flex().w_full().max_w(px(820.0)).child(hint);
        page.children(rows).child(
            h_flex().pt_3().child(
                Button::new("add-item")
                    .small()
                    .outline()
                    .icon(IconName::Plus)
                    .label(tr(&format!("add.{}", list.key())))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.change_then_open(|p, new_id| add(list, p, new_id), cx);
                    })),
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use dygn_core::model::{AirFrom, Obstacle, Overhang, SideScreen};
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
                let missing = ["floor_area", "air_volume"].map(|field| Finding {
                    place: Place::Zone(id),
                    row: None,
                    problem: Problem::Missing(field),
                });
                assert_eq!(validate(&project), missing);
                let zone = &mut project.zones[1];
                (zone.floor_area_m2, zone.air_volume_m3) = (100.0, 250.0);
                zone.parts.push(before.zones[0].parts[0].clone());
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
    fn the_list_tells_what_shades() {
        let mut shade = Shade::default();
        assert_eq!(shade_summary(&shade), "Skuggar inget än");
        shade.overhang = Some(Overhang::default());
        assert_eq!(shade_summary(&shade), "utsprång");
        shade.overhang = Some(Overhang {
            depth_m: 1.2,
            ..Overhang::default()
        });
        shade.right = Some(SideScreen::default());
        shade.obstacles = vec![Obstacle::default(); 2];
        assert_eq!(
            shade_summary(&shade),
            "utsprång 1,20 m, skärm vid sidan, hinder: 2"
        );
    }

    #[test]
    fn a_shade_is_kept_while_a_window_uses_it() {
        let mut project = library::example_house();
        add(List::Shades, &mut project, 1);
        assert!(!is_used(List::Shades, &project, 1));
        project.zones[0].windows[2].shade = Some(1);
        let target = Target::row(Page::ZonePart(ZonePart::Windows, 1), "windows", 2);
        let users = users(List::Shades, &project, 1);
        assert_eq!(users.len(), 1);
        assert_eq!(users[0].1, target);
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
