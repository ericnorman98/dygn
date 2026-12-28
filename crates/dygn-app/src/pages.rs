//! What each input page asks for.

use std::rc::Rc;

use dygn_core::climate::LIBRARY;
use dygn_core::compliance::municipalities;
use dygn_core::conduction::u_value;
use dygn_core::library;
use dygn_core::model::{
    AirHandlingUnit, Boiler, Category, ClimateChoice, Construction, CoolingSource, EnergyCarrier,
    Exposure, HeatPump, HeatSource, Id, Layer, Material, OperatingCase, Part, Project,
    ScheduleRule, Shading, SolarCells, SolarCollector, ThermalBridge, Window, WindowType, Zone,
};
use dygn_core::simulate::inner_surface_m2k_w;
use dygn_core::solar::Orientation;
use gpui_kit::SharedString;

use crate::fields::Options;
use crate::form::{Builder, Cell, Edit, Row};
use crate::format::number;
use crate::nav::{List, Page};
use crate::text::{self, tr};

const OUTER_SURFACE_M2K_W: f64 = 0.04;
const PERCENT: f64 = 100.0;
const MILLIMETRES: f64 = 1000.0;
const KILOWATTS: f64 = 0.001;

fn construction(p: &mut Project, id: Id) -> Option<&mut Construction> {
    p.constructions.iter_mut().find(|x| x.id == id)
}
fn window_type(p: &mut Project, id: Id) -> Option<&mut WindowType> {
    p.window_types.iter_mut().find(|x| x.id == id)
}
fn case(p: &mut Project, id: Id) -> Option<&mut OperatingCase> {
    p.operating_cases.iter_mut().find(|x| x.id == id)
}
fn unit(p: &mut Project, id: Id) -> Option<&mut AirHandlingUnit> {
    p.air_handling_units.iter_mut().find(|x| x.id == id)
}
fn zone(p: &mut Project, id: Id) -> Option<&mut Zone> {
    p.zones.iter_mut().find(|x| x.id == id)
}

fn edit(change: impl Fn(&mut Project) + 'static) -> Edit {
    Rc::new(change)
}

/// Lets a closure that finds a row be used by the closures that find the row's fields.
fn finder<T, F>(find: F) -> F
where
    F: for<'x> Fn(&'x mut Project) -> Option<&'x mut T> + Copy,
{
    find
}

fn same_kind<T>(a: &T, b: &T) -> bool {
    std::mem::discriminant(a) == std::mem::discriminant(b)
}

fn plain<T: PartialEq>(values: Vec<(SharedString, T)>) -> Options<T> {
    Options {
        values,
        same: |a, b| a == b,
        rebuilds: false,
    }
}

/// The items of a list, to refer to one of them.
fn references(b: &Builder, list: List) -> Vec<(SharedString, Id)> {
    let items = list.items(b.session.read(b.cx).project());
    items.into_iter().map(|(id, name)| (name, id)).collect()
}

/// Fills `b` with the page. Lists and results have views of their own.
pub fn build(page: Page, b: &mut Builder) {
    match page {
        Page::Project => project(b),
        Page::Plant => plant(b),
        Page::Item(List::Constructions, id) => construction_page(b, id),
        Page::Item(List::WindowTypes, id) => window_type_page(b, id),
        Page::Item(List::OperatingCases, id) => case_page(b, id),
        Page::Item(List::AirHandlingUnits, id) => unit_page(b, id),
        Page::Item(List::Zones, id) => zone_page(b, id),
        Page::List(_) | Page::Balance | Page::Flows | Page::Hours | Page::Rules => {}
    }
}

fn project(b: &mut Builder) {
    let cells = vec![
        b.text("project_name", |p| Some(&mut p.info.name)),
        b.text("property", |p| Some(&mut p.info.property)),
        b.text("project_number", |p| Some(&mut p.info.number)),
        b.text("engineer", |p| Some(&mut p.info.engineer)),
        b.text("company", |p| Some(&mut p.info.company)),
        b.text("notes", |p| Some(&mut p.info.notes)),
    ];
    b.fields_with_hint("project", cells);

    let mut climates: Vec<(SharedString, ClimateChoice)> = LIBRARY
        .iter()
        .map(|place| {
            (
                place.name.into(),
                ClimateChoice::Library(place.id.to_owned()),
            )
        })
        .collect();
    if let file @ ClimateChoice::File(path) = &b.session.read(b.cx).project().site.climate {
        let name = std::path::Path::new(path)
            .file_name()
            .unwrap_or(path.as_ref());
        climates.push((name.to_string_lossy().into_owned().into(), file.clone()));
    }
    let places = Options {
        // The weather town follows, and its field has to show that.
        rebuilds: true,
        ..plain(
            municipalities()
                .map(|(name, _)| (name.into(), name.to_owned()))
                .collect(),
        )
    };
    let cells = vec![
        b.choice("municipality", places, |p| Some(&mut p.site.municipality)),
        b.choice("climate", plain(climates), |p| Some(&mut p.site.climate)),
        b.number("wind_share", "%", PERCENT, |p| Some(&mut p.site.wind_share)),
        b.number("ground_reflectance", "%", PERCENT, |p| {
            Some(&mut p.site.ground_reflectance)
        }),
        b.number("ground_conductivity", "W/mK", 1.0, |p| {
            Some(&mut p.site.ground_conductivity_w_mk)
        }),
    ];
    b.fields_with_hint("site", cells);
}

pub fn wall_u_value(construction: &Construction) -> f64 {
    let inner = inner_surface_m2k_w(90.0);
    u_value(&construction.slabs(), OUTER_SURFACE_M2K_W, inner) + construction.extra_u_w_m2k
}

fn construction_page(b: &mut Builder, id: Id) {
    let cells = vec![
        b.text("name", move |p| Some(&mut construction(p, id)?.name)),
        b.computed("u_value", move |p| {
            p.construction(id).map_or_else(String::new, |c| {
                format!("{} W/m²K", number(wall_u_value(c), 3))
            })
        }),
        b.computed("total_thickness", move |p| {
            let total_m: f64 = p
                .construction(id)
                .iter()
                .flat_map(|c| &c.layers)
                .map(|l| l.thickness_m)
                .sum();
            format!("{} mm", number(total_m * MILLIMETRES, 0))
        }),
        b.number("extra_u", "W/m²K", 1.0, move |p| {
            Some(&mut construction(p, id)?.extra_u_w_m2k)
        }),
        b.number("absorptance", "%", PERCENT, move |p| {
            Some(&mut construction(p, id)?.solar_absorptance)
        }),
        b.number("leakage", "l/s m²", 1.0, move |p| {
            Some(&mut construction(p, id)?.leakage_50pa_l_sm2)
        }),
    ];
    b.fields("construction", cells);

    let layers = b
        .session
        .read(b.cx)
        .project()
        .construction(id)
        .map_or(Vec::new(), |c| c.layers.clone());
    let columns = [
        ("material", 3.0),
        ("thickness", 1.3),
        ("conductivity", 1.4),
        ("density", 1.4),
        ("specific_heat", 1.4),
        ("resistance", 1.2),
    ];
    let add = edit(move |p| {
        if let (Some(c), Some(material)) =
            (construction(p, id), library::materials().into_iter().next())
        {
            c.layers.push(Layer {
                material,
                thickness_m: 0.1,
            });
        }
    });
    b.table("layers", &columns, layers.len(), true, add, |b, i| {
        let layer = finder(move |p| construction(p, id)?.layers.get_mut(i));
        let mut materials = library::materials();
        // A material that isn't in the library, from another project, stays available.
        if !materials.iter().any(|m| m.name == layers[i].material.name) {
            materials.push(layers[i].material.clone());
        }
        let materials = Options {
            values: materials
                .into_iter()
                .map(|m| (m.name.clone().into(), m))
                .collect(),
            same: |a: &Material, b: &Material| a.name == b.name,
            rebuilds: true,
        };
        Row {
            cells: vec![
                b.choice("material", materials, move |p| {
                    Some(&mut layer(p)?.material)
                }),
                b.number("thickness", "mm", MILLIMETRES, move |p| {
                    Some(&mut layer(p)?.thickness_m)
                }),
                b.number("conductivity", "", 1.0, move |p| {
                    Some(&mut layer(p)?.material.conductivity_w_mk)
                }),
                b.number("density", "", 1.0, move |p| {
                    Some(&mut layer(p)?.material.density_kg_m3)
                }),
                b.number("specific_heat", "", 1.0, move |p| {
                    Some(&mut layer(p)?.material.specific_heat_j_kgk)
                }),
                b.computed("resistance", move |p| {
                    p.construction(id)
                        .and_then(|c| c.layers.get(i))
                        .map_or_else(String::new, |l| number(l.slab().resistance_m2k_w(), 2))
                }),
            ],
            up: (i > 0).then(|| {
                edit(move |p| {
                    if let Some(c) = construction(p, id).filter(|c| i < c.layers.len()) {
                        c.layers.swap(i - 1, i);
                    }
                })
            }),
            remove: remover(move |p| Some(&mut construction(p, id)?.layers), i),
        }
    });
}

/// Removes one row from a table.
fn remover<T: 'static>(
    rows: impl for<'x> Fn(&'x mut Project) -> Option<&'x mut Vec<T>> + 'static,
    index: usize,
) -> Edit {
    edit(move |p| {
        if let Some(rows) = rows(p).filter(|rows| index < rows.len()) {
            rows.remove(index);
        }
    })
}

fn window_type_page(b: &mut Builder, id: Id) {
    let cells = vec![
        b.text("name", move |p| Some(&mut window_type(p, id)?.name)),
        b.number("u_value", "W/m²K", 1.0, move |p| {
            Some(&mut window_type(p, id)?.u_w_m2k)
        }),
        b.number("solar_factor", "%", PERCENT, move |p| {
            Some(&mut window_type(p, id)?.solar_factor)
        }),
        b.number("glazed_share", "%", PERCENT, move |p| {
            Some(&mut window_type(p, id)?.glazed_share)
        }),
        b.number("leakage", "l/s m²", 1.0, move |p| {
            Some(&mut window_type(p, id)?.leakage_50pa_l_sm2)
        }),
    ];
    b.fields_with_hint("window_type", cells);

    let blind = Shading {
        transmitted_share: 0.35,
        above_irradiance_w_m2: 200.0,
        above_indoor_c: 23.0,
    };
    let shading = finder(move |p| window_type(p, id)?.shading.as_mut());
    let mut cells = vec![b.optional("shading", blind, move |p| {
        Some(&mut window_type(p, id)?.shading)
    })];
    if b.session
        .read(b.cx)
        .project()
        .window_type(id)
        .is_some_and(|w| w.shading.is_some())
    {
        cells.extend([
            b.number("transmitted_share", "%", PERCENT, move |p| {
                Some(&mut shading(p)?.transmitted_share)
            }),
            b.number("above_irradiance", "W/m²", 1.0, move |p| {
                Some(&mut shading(p)?.above_irradiance_w_m2)
            }),
            b.number("above_indoor", "°C", 1.0, move |p| {
                Some(&mut shading(p)?.above_indoor_c)
            }),
        ]);
    }
    b.fields_with_hint("shading", cells);
}

fn case_page(b: &mut Builder, id: Id) {
    let mut cells = vec![
        b.text("name", move |p| Some(&mut case(p, id)?.name)),
        b.number("heat_to", "°C", 1.0, move |p| {
            Some(&mut case(p, id)?.heat_to_c)
        }),
        b.optional("cools", 25.0, move |p| Some(&mut case(p, id)?.cool_to_c)),
    ];
    if b.session
        .read(b.cx)
        .project()
        .operating_case(id)
        .is_some_and(|c| c.cool_to_c.is_some())
    {
        cells.push(b.number("cool_to", "°C", 1.0, move |p| {
            case(p, id)?.cool_to_c.as_mut()
        }));
    }
    cells.push(b.optional("airs", 24.0, move |p| {
        Some(&mut case(p, id)?.air_out_above_c)
    }));
    if b.session
        .read(b.cx)
        .project()
        .operating_case(id)
        .is_some_and(|c| c.air_out_above_c.is_some())
    {
        cells.push(b.number("air_out_above", "°C", 1.0, move |p| {
            case(p, id)?.air_out_above_c.as_mut()
        }));
    }
    cells.push(b.number("ventilation_share", "%", PERCENT, move |p| {
        Some(&mut case(p, id)?.ventilation_share)
    }));
    b.fields_with_hint("operating_case", cells);
    let cells = vec![
        b.number("people", "W/m²", 1.0, move |p| {
            Some(&mut case(p, id)?.people_w_m2)
        }),
        b.number("activity_electricity", "W/m²", 1.0, move |p| {
            Some(&mut case(p, id)?.activity_electricity_w_m2)
        }),
        b.number("building_electricity", "W/m²", 1.0, move |p| {
            Some(&mut case(p, id)?.building_electricity_w_m2)
        }),
        b.number("hot_water", "W/m²", 1.0, move |p| {
            Some(&mut case(p, id)?.hot_water_w_m2)
        }),
    ];
    b.fields_with_hint("gains", cells);
}

fn unit_page(b: &mut Builder, id: Id) {
    let current = b
        .session
        .read(b.cx)
        .project()
        .air_handling_unit(id)
        .cloned();
    let Some(current) = current else { return };
    let cells = vec![
        b.text("name", move |p| Some(&mut unit(p, id)?.name)),
        b.number("supply_fan", "kW/(m³/s)", 1.0, move |p| {
            Some(&mut unit(p, id)?.supply_fan_kw_per_m3_s)
        }),
        b.number("exhaust_fan", "kW/(m³/s)", 1.0, move |p| {
            Some(&mut unit(p, id)?.exhaust_fan_kw_per_m3_s)
        }),
        b.computed("specific_fan_power", move |p| {
            p.air_handling_unit(id).map_or_else(String::new, |u| {
                let total = u.supply_fan_kw_per_m3_s + u.exhaust_fan_kw_per_m3_s;
                format!("{} kW/(m³/s)", number(total, 2))
            })
        }),
    ];
    b.fields("air_handling_unit", cells);
    let mut cells = vec![b.optional("recovers", 0.8, move |p| {
        Some(&mut unit(p, id)?.heat_recovery)
    })];
    if current.heat_recovery.is_some() {
        cells.push(b.number("heat_recovery", "%", PERCENT, move |p| {
            unit(p, id)?.heat_recovery.as_mut()
        }));
        cells.push(b.number("coldest_exhaust", "°C", 1.0, move |p| {
            Some(&mut unit(p, id)?.coldest_exhaust_c)
        }));
    }
    b.fields_with_hint("heat_recovery", cells);
    let mut cells = vec![b.optional("heats_supply", 18.0, move |p| {
        Some(&mut unit(p, id)?.heat_supply_to_c)
    })];
    if current.heat_supply_to_c.is_some() {
        cells.push(b.number("heat_supply_to", "°C", 1.0, move |p| {
            unit(p, id)?.heat_supply_to_c.as_mut()
        }));
    }
    cells.push(b.optional("cools_supply", 17.0, move |p| {
        Some(&mut unit(p, id)?.cool_supply_to_c)
    }));
    if current.cool_supply_to_c.is_some() {
        cells.push(b.number("cool_supply_to", "°C", 1.0, move |p| {
            unit(p, id)?.cool_supply_to_c.as_mut()
        }));
    }
    b.fields("coils", cells);
}

const SOUTH_WALL: Orientation = Orientation {
    azimuth_deg: 180.0,
    tilt_deg: 90.0,
};

fn zone_page(b: &mut Builder, id: Id) {
    let current = b
        .session
        .read(b.cx)
        .project()
        .zones
        .iter()
        .find(|z| z.id == id)
        .cloned();
    let Some(current) = current else { return };
    let categories: Vec<(SharedString, Category)> =
        text::CATEGORIES.map(|c| (text::category(c), c)).into();
    let cells = vec![
        b.text("name", move |p| Some(&mut zone(p, id)?.name)),
        b.choice("category", plain(categories), move |p| {
            Some(&mut zone(p, id)?.category)
        }),
        b.number("floor_area", "m²", 1.0, move |p| {
            Some(&mut zone(p, id)?.floor_area_m2)
        }),
        b.number("air_volume", "m³", 1.0, move |p| {
            Some(&mut zone(p, id)?.air_volume_m3)
        }),
        b.number("storeys", "", 1.0, move |p| Some(&mut zone(p, id)?.storeys)),
    ];
    b.fields_with_hint("zone", cells);

    let units: Vec<(SharedString, Option<Id>)> = std::iter::once((tr("choice.no_unit"), None))
        .chain(
            references(b, List::AirHandlingUnits)
                .into_iter()
                .map(|(name, id)| (name, Some(id))),
        )
        .collect();
    let cells = vec![
        b.choice("air_handling_unit", plain(units), move |p| {
            Some(&mut zone(p, id)?.air_handling_unit)
        }),
        b.number("supply_air", "l/s", 1.0, move |p| {
            Some(&mut zone(p, id)?.supply_air_l_s)
        }),
        b.number("exhaust_air", "l/s", 1.0, move |p| {
            Some(&mut zone(p, id)?.exhaust_air_l_s)
        }),
        b.computed("specific_air", move |p| {
            p.zones
                .iter()
                .find(|z| z.id == id)
                .filter(|z| z.floor_area_m2 > 0.0)
                .map_or_else(String::new, |z| {
                    let flow_l_s = z.supply_air_l_s.max(z.exhaust_air_l_s);
                    format!("{} l/s m²", number(flow_l_s / z.floor_area_m2, 2))
                })
        }),
        b.number("max_heating", "kW", KILOWATTS, move |p| {
            Some(&mut zone(p, id)?.max_heating_w)
        }),
        b.number("max_cooling", "kW", KILOWATTS, move |p| {
            Some(&mut zone(p, id)?.max_cooling_w)
        }),
    ];
    b.fields_with_hint("zone_systems", cells);

    parts(b, id, &current);
    windows(b, id, current.windows.len());
    thermal_bridges(b, id, current.thermal_bridges.len());
    schedule(b, id, current.schedule.len());
}

fn parts(b: &mut Builder, id: Id, current: &Zone) {
    let columns = [
        ("name", 2.2),
        ("construction", 3.0),
        ("exposure", 1.9),
        ("area", 1.2),
        ("exposure_detail", 1.3),
        ("tilt", 1.0),
        ("height", 1.1),
    ];
    let first = references(b, List::Constructions)
        .first()
        .map_or(0, |(_, id)| *id);
    let add = edit(move |p| {
        if let Some(zone) = zone(p, id) {
            zone.parts.push(Part {
                name: tr("new.part").into(),
                construction: first,
                area_m2: 10.0,
                exposure: Exposure::Outdoor(SOUTH_WALL),
                height_m: 1.5,
            });
        }
    });
    b.table("parts", &columns, current.parts.len(), true, add, |b, i| {
        let part = finder(move |p| zone(p, id)?.parts.get_mut(i));
        let exposures = Options {
            values: vec![
                (tr("exposure.outdoor"), Exposure::Outdoor(SOUTH_WALL)),
                (
                    tr("exposure.ground"),
                    Exposure::Ground { perimeter_m: 40.0 },
                ),
                (
                    tr("exposure.unheated"),
                    Exposure::Unheated { reduction: 0.5 },
                ),
                (tr("exposure.internal"), Exposure::Internal),
            ],
            same: same_kind,
            rebuilds: true,
        };
        let constructions = plain(references(b, List::Constructions));
        let mut cells = vec![
            b.text("name", move |p| Some(&mut part(p)?.name)),
            b.choice("construction", constructions, move |p| {
                Some(&mut part(p)?.construction)
            }),
            b.choice("exposure", exposures, move |p| Some(&mut part(p)?.exposure)),
            b.number("area", "m²", 1.0, move |p| Some(&mut part(p)?.area_m2)),
        ];
        let orientation = finder(move |p| match &mut part(p)?.exposure {
            Exposure::Outdoor(orientation) => Some(orientation),
            _ => None,
        });
        cells.extend(match current.parts[i].exposure {
            Exposure::Outdoor(_) => [
                b.number("azimuth", "°", 1.0, move |p| {
                    Some(&mut orientation(p)?.azimuth_deg)
                }),
                b.number("tilt", "°", 1.0, move |p| {
                    Some(&mut orientation(p)?.tilt_deg)
                }),
            ],
            Exposure::Ground { .. } => [
                b.number("perimeter", "m", 1.0, move |p| {
                    match &mut part(p)?.exposure {
                        Exposure::Ground { perimeter_m } => Some(perimeter_m),
                        _ => None,
                    }
                }),
                Cell::Empty,
            ],
            Exposure::Unheated { .. } => [
                b.number("reduction", "%", PERCENT, move |p| {
                    match &mut part(p)?.exposure {
                        Exposure::Unheated { reduction } => Some(reduction),
                        _ => None,
                    }
                }),
                Cell::Empty,
            ],
            Exposure::Internal => [Cell::Empty, Cell::Empty],
        });
        cells.push(b.number("height", "m", 1.0, move |p| Some(&mut part(p)?.height_m)));
        Row {
            cells,
            up: None,
            remove: remover(move |p| Some(&mut zone(p, id)?.parts), i),
        }
    });
}

fn windows(b: &mut Builder, id: Id, count: usize) {
    let columns = [
        ("name", 2.2),
        ("window_type", 3.0),
        ("area", 1.2),
        ("azimuth", 1.1),
        ("tilt", 1.0),
        ("height", 1.1),
        ("horizon", 1.1),
    ];
    let first = references(b, List::WindowTypes)
        .first()
        .map_or(0, |(_, id)| *id);
    let add = edit(move |p| {
        if let Some(zone) = zone(p, id) {
            zone.windows.push(Window {
                name: tr("new.window").into(),
                window_type: first,
                area_m2: 2.0,
                orientation: SOUTH_WALL,
                height_m: 1.5,
                horizon_deg: 10.0,
            });
        }
    });
    b.table("windows", &columns, count, true, add, |b, i| {
        let window = finder(move |p| zone(p, id)?.windows.get_mut(i));
        let types = plain(references(b, List::WindowTypes));
        Row {
            cells: vec![
                b.text("name", move |p| Some(&mut window(p)?.name)),
                b.choice("window_type", types, move |p| {
                    Some(&mut window(p)?.window_type)
                }),
                b.number("area", "m²", 1.0, move |p| Some(&mut window(p)?.area_m2)),
                b.number("azimuth", "°", 1.0, move |p| {
                    Some(&mut window(p)?.orientation.azimuth_deg)
                }),
                b.number("tilt", "°", 1.0, move |p| {
                    Some(&mut window(p)?.orientation.tilt_deg)
                }),
                b.number("height", "m", 1.0, move |p| Some(&mut window(p)?.height_m)),
                b.number("horizon", "°", 1.0, move |p| {
                    Some(&mut window(p)?.horizon_deg)
                }),
            ],
            up: None,
            remove: remover(move |p| Some(&mut zone(p, id)?.windows), i),
        }
    });
}

fn thermal_bridges(b: &mut Builder, id: Id, count: usize) {
    let add = edit(move |p| {
        if let Some(zone) = zone(p, id) {
            let name = tr("new.thermal_bridge").into();
            zone.thermal_bridges.push(ThermalBridge {
                name,
                psi_w_mk: 0.05,
                length_m: 10.0,
            });
        }
    });
    let columns = [("name", 3.0), ("psi", 1.2), ("length", 1.2), ("loss", 1.2)];
    b.table("thermal_bridges", &columns, count, false, add, |b, i| {
        let bridge = finder(move |p| zone(p, id)?.thermal_bridges.get_mut(i));
        Row {
            cells: vec![
                b.text("name", move |p| Some(&mut bridge(p)?.name)),
                b.number("psi", "W/mK", 1.0, move |p| Some(&mut bridge(p)?.psi_w_mk)),
                b.number("length", "m", 1.0, move |p| Some(&mut bridge(p)?.length_m)),
                b.computed("loss", move |p| {
                    p.zones
                        .iter()
                        .find(|z| z.id == id)
                        .and_then(|z| z.thermal_bridges.get(i))
                        .map_or_else(String::new, |x| number(x.psi_w_mk * x.length_m, 2))
                }),
            ],
            up: None,
            remove: remover(move |p| Some(&mut zone(p, id)?.thermal_bridges), i),
        }
    });
}

fn weekday_choices() -> Vec<(SharedString, [bool; 7])> {
    let single = |day: usize| {
        let mut days = [false; 7];
        days[day] = true;
        days
    };
    let mut choices = vec![
        (tr("weekdays.all"), [true; 7]),
        (
            tr("weekdays.workdays"),
            [true, true, true, true, true, false, false],
        ),
        (
            tr("weekdays.weekend"),
            [false, false, false, false, false, true, true],
        ),
    ];
    choices.extend((0..7).map(|day| (tr(&format!("weekdays.day_{}", day + 1)), single(day))));
    choices
}

pub fn weekdays(days: [bool; 7]) -> String {
    let choices = weekday_choices();
    let title = |wanted: [bool; 7]| {
        let mut choices = choices.iter();
        choices
            .find(|(_, days)| *days == wanted)
            .map(|(title, _)| title.to_string())
    };
    title(days).unwrap_or_else(|| {
        let single = (0..7).filter(|day| days[*day]);
        let names = single.filter_map(|day| title(std::array::from_fn(|other| other == day)));
        names.collect::<Vec<_>>().join(", ")
    })
}

fn schedule(b: &mut Builder, id: Id, count: usize) {
    let cases = references(b, List::OperatingCases);
    let last = cases.last().map_or(0, |(_, id)| *id);
    let cells = vec![b.choice("operating_case", plain(cases), move |p| {
        Some(&mut zone(p, id)?.operating_case)
    })];
    b.fields("operation", cells);
    let add = edit(move |p| {
        if let Some(zone) = zone(p, id) {
            zone.schedule.push(ScheduleRule {
                operating_case: last,
                first_day: 1,
                last_day: 365,
                weekdays: [true, true, true, true, true, false, false],
                from_hour: 8,
                to_hour: 17,
            });
        }
    });
    let columns = [
        ("operating_case", 2.6),
        ("first_day", 1.0),
        ("last_day", 1.0),
        ("weekdays", 1.8),
        ("from_hour", 1.0),
        ("to_hour", 1.0),
    ];
    b.table("schedule", &columns, count, true, add, |b, i| {
        let rule = finder(move |p| zone(p, id)?.schedule.get_mut(i));
        let cases = plain(references(b, List::OperatingCases));
        Row {
            cells: vec![
                b.choice("operating_case", cases, move |p| {
                    Some(&mut rule(p)?.operating_case)
                }),
                b.day("first_day", move |p| Some(&mut rule(p)?.first_day)),
                b.day("last_day", move |p| Some(&mut rule(p)?.last_day)),
                b.choice("weekdays", plain(weekday_choices()), move |p| {
                    Some(&mut rule(p)?.weekdays)
                }),
                b.hour("from_hour", move |p| Some(&mut rule(p)?.from_hour)),
                b.hour("to_hour", move |p| Some(&mut rule(p)?.to_hour)),
            ],
            up: None,
            remove: remover(move |p| Some(&mut zone(p, id)?.schedule), i),
        }
    });
}

fn plant(b: &mut Builder) {
    let current = b.session.read(b.cx).project().plant.clone();
    heat_pump(b, current.heat_pump.as_ref());

    let carriers = [
        EnergyCarrier::Electricity,
        EnergyCarrier::DistrictHeating,
        EnergyCarrier::RenewableFuel,
        EnergyCarrier::FossilFuel,
    ];
    fn boiler(p: &mut Project) -> Option<&mut Boiler> {
        Some(&mut p.plant.boiler)
    }
    let cells = vec![
        b.choice(
            "boiler_carrier",
            plain(carriers.map(|c| (text::carrier(c), c)).into()),
            |p| Some(&mut boiler(p)?.carrier),
        ),
        b.number("boiler_efficiency", "%", PERCENT, |p| {
            Some(&mut boiler(p)?.efficiency)
        }),
        b.number("supply_coldest", "°C", 1.0, |p| {
            Some(&mut p.plant.supply_c_coldest)
        }),
        b.number("supply_warmest", "°C", 1.0, |p| {
            Some(&mut p.plant.supply_c_warmest)
        }),
        b.number("auxiliary_electricity", "W", 1.0, |p| {
            Some(&mut p.plant.auxiliary_electricity_w)
        }),
    ];
    b.fields_with_hint("heating", cells);
    let cells = vec![
        b.number("hot_water_temperature", "°C", 1.0, |p| {
            Some(&mut p.plant.hot_water_c)
        }),
        b.number("circulation_loss", "W", 1.0, |p| {
            Some(&mut p.plant.circulation_loss_w)
        }),
        b.number("circulation_useful", "%", PERCENT, |p| {
            Some(&mut p.plant.circulation_loss_useful_share)
        }),
    ];
    b.fields("hot_water", cells);

    let sources = Options {
        values: vec![
            (tr("choice.no_cooling"), None),
            (
                tr("choice.chiller"),
                Some(CoolingSource::Chiller { cop: 3.5 }),
            ),
            (
                tr("choice.district_cooling"),
                Some(CoolingSource::DistrictCooling),
            ),
        ],
        same: |a: &Option<CoolingSource>, b: &Option<CoolingSource>| match (a, b) {
            (Some(a), Some(b)) => same_kind(a, b),
            _ => a.is_none() && b.is_none(),
        },
        rebuilds: true,
    };
    let mut cells = vec![b.choice("cooling_source", sources, |p| Some(&mut p.plant.cooling))];
    if matches!(current.cooling, Some(CoolingSource::Chiller { .. })) {
        cells.push(
            b.number("chiller_cop", "", 1.0, |p| match &mut p.plant.cooling {
                Some(CoolingSource::Chiller { cop }) => Some(cop),
                _ => None,
            }),
        );
    }
    b.fields_with_hint("cooling", cells);
    solar(
        b,
        current.solar_collector.is_some(),
        current.solar_cells.is_some(),
    );
    let cells = vec![
        b.number("outdoor_air_deduction", "%", PERCENT, |p| {
            Some(&mut p.deductions.outdoor_air_share)
        }),
        b.number("hot_water_deduction", "%", PERCENT, |p| {
            Some(&mut p.deductions.hot_water_share)
        }),
        b.text("deduction_reason", |p| Some(&mut p.deductions.reason)),
    ];
    b.fields_with_hint("deductions", cells);
}

/// A heat pump of another kind has a data sheet of its own, so its rating point comes along.
fn rated_for(pump: &HeatPump, source: HeatSource) -> HeatPump {
    let (rated_source_c, rated_cop) = match source {
        HeatSource::Ground { .. } => (0.0, 4.5),
        HeatSource::OutdoorAir => (7.0, 4.5),
        HeatSource::ExhaustAir { .. } => (20.0, 4.0),
    };
    HeatPump {
        source,
        rated_source_c,
        rated_cop,
        rated_supply_c: 35.0,
        ..pump.clone()
    }
}

fn heat_pump(b: &mut Builder, current: Option<&HeatPump>) {
    fn pump(p: &mut Project) -> Option<&mut HeatPump> {
        p.plant.heat_pump.as_mut()
    }
    let initial = HeatPump {
        source: HeatSource::Ground { brine_c: 0.0 },
        rated_heat_w: 6000.0,
        rated_cop: 4.5,
        rated_source_c: 0.0,
        rated_supply_c: 35.0,
        makes_hot_water: true,
    };
    let mut cells = vec![b.optional("has_heat_pump", initial, |p| Some(&mut p.plant.heat_pump))];
    if let Some(current) = current {
        let sources = [
            HeatSource::Ground { brine_c: 0.0 },
            HeatSource::OutdoorAir,
            HeatSource::ExhaustAir { coldest_c: 2.0 },
        ];
        let sources = Options {
            values: sources
                .map(|source| (text::heat_source(source), rated_for(current, source)))
                .into(),
            same: |a: &HeatPump, b: &HeatPump| same_kind(&a.source, &b.source),
            rebuilds: true,
        };
        cells.push(b.choice("heat_source", sources, pump));
        match current.source {
            HeatSource::Ground { .. } => {
                cells.push(
                    b.number("brine", "°C", 1.0, |p| match &mut pump(p)?.source {
                        HeatSource::Ground { brine_c } => Some(brine_c),
                        _ => None,
                    }),
                );
            }
            HeatSource::ExhaustAir { .. } => {
                cells.push(
                    b.number("coldest_air", "°C", 1.0, |p| match &mut pump(p)?.source {
                        HeatSource::ExhaustAir { coldest_c } => Some(coldest_c),
                        _ => None,
                    }),
                );
            }
            HeatSource::OutdoorAir => {}
        }
        let uses = vec![
            (tr("choice.heating_and_water"), true),
            (tr("choice.heating_only"), false),
        ];
        cells.extend([
            b.choice("heat_pump_use", plain(uses), |p| {
                Some(&mut pump(p)?.makes_hot_water)
            }),
            b.number("rated_heat", "kW", KILOWATTS, |p| {
                Some(&mut pump(p)?.rated_heat_w)
            }),
            b.number("rated_cop", "", 1.0, |p| Some(&mut pump(p)?.rated_cop)),
            b.number("rated_source", "°C", 1.0, |p| {
                Some(&mut pump(p)?.rated_source_c)
            }),
            b.number("rated_supply", "°C", 1.0, |p| {
                Some(&mut pump(p)?.rated_supply_c)
            }),
        ]);
    }
    b.fields_with_hint("heat_pump", cells);
}

fn solar(b: &mut Builder, has_collector: bool, has_cells: bool) {
    const ROOF: Orientation = Orientation {
        azimuth_deg: 180.0,
        tilt_deg: 30.0,
    };
    fn collector(p: &mut Project) -> Option<&mut SolarCollector> {
        p.plant.solar_collector.as_mut()
    }
    fn panels(p: &mut Project) -> Option<&mut SolarCells> {
        p.plant.solar_cells.as_mut()
    }
    let initial = SolarCollector {
        area_m2: 8.0,
        orientation: ROOF,
        zero_loss_efficiency: 0.78,
        loss_w_m2k: 3.8,
        tank_l: 500.0,
    };
    let mut cells = vec![b.optional("has_collector", initial, |p| {
        Some(&mut p.plant.solar_collector)
    })];
    if has_collector {
        cells.extend([
            b.number("area", "m²", 1.0, |p| Some(&mut collector(p)?.area_m2)),
            b.number("azimuth", "°", 1.0, |p| {
                Some(&mut collector(p)?.orientation.azimuth_deg)
            }),
            b.number("tilt", "°", 1.0, |p| {
                Some(&mut collector(p)?.orientation.tilt_deg)
            }),
            b.number("collector_efficiency", "%", PERCENT, |p| {
                Some(&mut collector(p)?.zero_loss_efficiency)
            }),
            b.number("collector_loss", "W/m²K", 1.0, |p| {
                Some(&mut collector(p)?.loss_w_m2k)
            }),
            b.number("tank", "l", 1.0, |p| Some(&mut collector(p)?.tank_l)),
        ]);
    }
    b.fields("solar_collector", cells);
    let initial = SolarCells {
        peak_power_w: 5000.0,
        orientation: ROOF,
        performance_ratio: 0.8,
    };
    let mut cells = vec![b.optional("has_cells", initial, |p| Some(&mut p.plant.solar_cells))];
    if has_cells {
        cells.extend([
            b.number("peak_power", "kW", KILOWATTS, |p| {
                Some(&mut panels(p)?.peak_power_w)
            }),
            b.number("cells_azimuth", "°", 1.0, |p| {
                Some(&mut panels(p)?.orientation.azimuth_deg)
            }),
            b.number("cells_tilt", "°", 1.0, |p| {
                Some(&mut panels(p)?.orientation.tilt_deg)
            }),
            b.number("performance_ratio", "%", PERCENT, |p| {
                Some(&mut panels(p)?.performance_ratio)
            }),
        ]);
    }
    b.fields("solar_cells", cells);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_heat_pump_of_another_kind_brings_a_rating_point_of_its_own() {
        let project = library::example_house();
        let pump = project.plant.heat_pump.clone().unwrap();
        for source in [
            HeatSource::Ground { brine_c: 0.0 },
            HeatSource::OutdoorAir,
            HeatSource::ExhaustAir { coldest_c: 2.0 },
        ] {
            let mut project = project.clone();
            project.plant.heat_pump = Some(rated_for(&pump, source));
            assert_eq!(dygn_core::validate::validate(&project), [], "{source:?}");
        }
    }

    #[test]
    fn weekdays_are_named_as_in_the_form() {
        assert_eq!(weekdays([true; 7]), "Alla dagar");
        let some = [true, false, false, false, false, true, false];
        assert_eq!(weekdays(some), "Måndag, Lördag");
    }
}
