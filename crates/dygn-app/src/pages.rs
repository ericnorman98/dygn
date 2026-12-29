//! What each input page asks for.

use std::rc::Rc;

use dygn_core::climate::LIBRARY;
use dygn_core::compliance::municipalities;
use dygn_core::conduction::u_value;
use dygn_core::library;
use dygn_core::model::{
    Activity, AirFrom, AirHandlingUnit, Battery, Boiler, Boost, Boreholes, Category, ChillerRating,
    ClimateChoice, Construction, CoolingSource, Deduction, Detail, EnergyCarrier, Exposure, Fill,
    FreeCooling, FreeCoolingSource, HeatPump, HeatSource, Humidifier, HumidifierHeat, Id, Layer,
    Material, Measure, Measured, Obstacle, OperatingCase, Overhang, Part, Plant, Price, Prices,
    Project, ScheduleRule, Shade, Shading, SideScreen, SolarCells, SolarCollector, ThermalBridge,
    Window, WindowType, Zone,
};
use dygn_core::resolve::with_areas;
use dygn_core::simulate::inner_surface_m2k_w;
use dygn_core::solar::Orientation;
use gpui_kit::SharedString;

use crate::app::{ChooseClimate, FetchYear};
use crate::detail::{DetailView, value};
use crate::fields::Options;
use crate::form::{Builder, Cell, Edit, Row};
use crate::format::number;
use crate::lists::users;
use crate::nav::{List, Page, ZonePart};
use crate::text::{self, tr};

const OUTER_SURFACE_M2K_W: f64 = 0.04;
const PERCENT: f64 = 100.0;
const MILLIMETRES: f64 = 1000.0;
const KILOWATTS: f64 = 0.001;
const CARRIERS: [EnergyCarrier; 5] = [
    EnergyCarrier::Electricity,
    EnergyCarrier::DistrictHeating,
    EnergyCarrier::DistrictCooling,
    EnergyCarrier::RenewableFuel,
    EnergyCarrier::FossilFuel,
];

fn construction(p: &mut Project, id: Id) -> Option<&mut Construction> {
    p.constructions.iter_mut().find(|x| x.id == id)
}
fn window_type(p: &mut Project, id: Id) -> Option<&mut WindowType> {
    p.window_types.iter_mut().find(|x| x.id == id)
}
fn shade(p: &mut Project, id: Id) -> Option<&mut Shade> {
    p.shades.iter_mut().find(|x| x.id == id)
}
fn detail(p: &mut Project, id: Id) -> Option<&mut Detail> {
    p.details.iter_mut().find(|x| x.id == id)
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
    Options::new(values, |a, b| a == b)
}

/// Things on the page itself, under names that can change while the page is shown.
fn on_this_page<T: PartialEq>(
    b: &Builder,
    read: impl Fn(&Project) -> Vec<(SharedString, T)> + 'static,
) -> Options<T> {
    let values = read(b.session.read(b.cx).project());
    let titles = move |p: &Project| read(p).into_iter().map(|(title, _)| title).collect();
    Options {
        titles: Some(Box::new(titles)),
        ..plain(values)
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
        Page::Item(List::Shades, id) => shade_page(b, id),
        Page::Item(List::Details, id) => detail_page(b, id),
        Page::Item(List::OperatingCases, id) => case_page(b, id),
        Page::Item(List::AirHandlingUnits, id) => unit_page(b, id),
        Page::Item(List::Zones, id) => zone_page(b, id),
        Page::ZonePart(part, id) => zone_part_page(b, part, id),
        Page::List(_) | Page::Balance | Page::Losses | Page::Flows | Page::Hours | Page::Rules => {}
    }
    if let Page::Item(list, id) = page
        && list != List::Zones
    {
        let used_in = users(list, b.session.read(b.cx).project(), id);
        b.links("used_in", used_in);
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
    b.actions(vec![
        (tr("menu.climate"), Box::new(ChooseClimate)),
        (tr("menu.fetch_year"), Box::new(FetchYear)),
    ]);
    prices(b);
}

fn prices(b: &mut Builder) {
    let mut cells = vec![b.optional("has_prices", Prices::default(), |p| Some(&mut p.prices))];
    let prices = b.session.read(b.cx).project().prices.clone();
    if prices.is_some() {
        cells.push(b.number("sold_electricity_price", "kr/kWh", 1.0, |p| {
            Some(&mut p.prices.as_mut()?.sold_electricity_kr_kwh)
        }));
    }
    b.fields_with_hint("costs", cells);
    let Some(prices) = prices else { return };
    let add = edit(|p| {
        let Some(prices) = &mut p.prices else { return };
        let is_priced = |carrier: &EnergyCarrier| {
            let mut priced = prices.carriers.iter();
            priced.any(|price| price.carrier == *carrier)
        };
        // Each carrier has one price. With all of them there, the row says so.
        let unpriced = CARRIERS.into_iter().find(|carrier| !is_priced(carrier));
        prices.carriers.push(Price {
            carrier: unpriced.unwrap_or(EnergyCarrier::Electricity),
            energy_kr_kwh: 0.0,
            power_kr_kw_month: 0.0,
            fixed_kr_year: 0.0,
        });
    });
    let columns = [
        ("priced_carrier", 2.4),
        ("energy_price", 1.4),
        ("power_price", 1.6),
        ("fixed_price", 1.4),
    ];
    let count = prices.carriers.len();
    b.table("prices", &columns, count, add, |b, i| {
        let price = finder(move |p| p.prices.as_mut()?.carriers.get_mut(i));
        let carriers = CARRIERS.map(|carrier| (text::carrier(carrier), carrier));
        Row {
            cells: vec![
                b.choice("priced_carrier", plain(carriers.into()), move |p| {
                    Some(&mut price(p)?.carrier)
                }),
                b.number("energy_price", "", 1.0, move |p| {
                    Some(&mut price(p)?.energy_kr_kwh)
                }),
                b.number("power_price", "", 1.0, move |p| {
                    Some(&mut price(p)?.power_kr_kw_month)
                }),
                b.number("fixed_price", "", 1.0, move |p| {
                    Some(&mut price(p)?.fixed_kr_year)
                }),
            ],
            up: None,
            copy: None,
            remove: remover(move |p| Some(&mut p.prices.as_mut()?.carriers), i),
        }
    });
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
    floor_heating(b, id);
    let is_heated = layers.iter().any(|layer| layer.heated_w_m2.is_some());
    let mut columns = vec![
        ("material", 2.6),
        ("thickness", 1.3),
        ("conductivity", 1.4),
        ("density", 1.4),
        ("specific_heat", 1.6),
    ];
    if is_heated {
        columns.push(("heated", 1.6));
    }
    columns.push(("resistance", 1.2));
    let add = edit(move |p| {
        if let (Some(c), Some(material)) =
            (construction(p, id), library::materials().into_iter().next())
        {
            c.layers.push(Layer {
                material,
                thickness_m: 0.0,
                heated_w_m2: None,
            });
        }
    });
    b.table("layers", &columns, layers.len(), add, |b, i| {
        let layer = finder(move |p| construction(p, id)?.layers.get_mut(i));
        let materials = materials_with(Some(&layers[i].material))
            .into_iter()
            .map(|m| (m.name.clone().into(), m))
            .collect();
        let materials = Options {
            rebuilds: true,
            ..Options::new(materials, |a: &Material, b| a.name == b.name)
        };
        let mut cells = vec![
            b.choice("material", materials, move |p| {
                Some(&mut layer(p)?.material)
            }),
            b.size("thickness", "mm", MILLIMETRES, move |p| {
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
        ];
        if is_heated {
            let heated = b.number("heated", "", 1.0, move |p| Some(&mut layer(p)?.heated_w_m2));
            cells.push(heated);
        }
        cells.push(b.computed("resistance", move |p| {
            p.construction(id)
                .and_then(|c| c.layers.get(i))
                .map_or_else(String::new, |l| number(l.slab().resistance_m2k_w(), 2))
        }));
        Row {
            cells,
            up: raiser(move |p| Some(&mut construction(p, id)?.layers), i),
            copy: copier(move |p| Some(&mut construction(p, id)?.layers), i),
            remove: remover(move |p| Some(&mut construction(p, id)?.layers), i),
        }
    });
}

/// Pipes or cables in one of the layers, for floor heating.
fn floor_heating(b: &mut Builder, id: Id) {
    let is_on = move |p: &Project| {
        let layers = p.construction(id).map(|c| c.layers.iter());
        layers.is_some_and(|mut layers| layers.any(|layer| layer.heated_w_m2.is_some()))
    };
    let set = move |p: &mut Project, on: bool| {
        let Some(construction) = construction(p, id) else {
            return;
        };
        for layer in &mut construction.layers {
            layer.heated_w_m2 = None;
        }
        if on {
            heat_a_layer(&mut construction.layers);
        }
    };
    let cells = vec![b.toggle("has_floor_heating", is_on, set)];
    b.fields_with_hint("floor_heating", cells);
}

/// The pipes usually lie in the concrete, and otherwise under the innermost layer.
fn heat_a_layer(layers: &mut [Layer]) {
    const HEAVY_KG_M3: f64 = 1500.0;
    const USUAL_W_M2: f64 = 50.0;
    let is_heavy = |layer: &Layer| layer.material.density_kg_m3 >= HEAVY_KG_M3;
    let index = layers.iter().rposition(is_heavy);
    let index = index.unwrap_or_else(|| layers.len().saturating_sub(1));
    if let Some(layer) = layers.get_mut(index) {
        layer.heated_w_m2 = Some(USUAL_W_M2);
    }
}

fn detail_page(b: &mut Builder, id: Id) {
    let Some(current) = b.session.read(b.cx).project().detail(id).cloned() else {
        return;
    };
    let kinds = Options {
        // A point has more columns.
        rebuilds: true,
        ..plain(vec![(tr("choice.line"), false), (tr("choice.point"), true)])
    };
    let mut cells = vec![
        b.text("name", move |p| Some(&mut detail(p, id)?.name)),
        b.choice("bridge_kind", kinds, move |p| {
            Some(&mut detail(p, id)?.is_point)
        }),
    ];
    if !current.is_point {
        let measured = plain(vec![
            (tr("choice.past_partitions"), true),
            (tr("choice.up_to_partitions"), false),
        ]);
        cells.push(b.choice("walls_measured", measured, move |p| {
            Some(&mut detail(p, id)?.passes_partitions)
        }));
    }
    b.fields_with_hint("detail", cells);
    let view = DetailView::new(b.session.clone(), id, b.cx);
    b.view("detail_outcome", view);
    detail_blocks(b, id, &current);

    let add = edit(move |p| {
        if let Some(detail) = detail(p, id) {
            detail.deductions.push(Deduction {
                name: tr("new.deduction").into(),
                value: 0.0,
                size: 0.0,
            });
        }
    });
    let columns = [
        ("name", 3.0),
        ("deducted_value", 1.6),
        ("deducted_size", 1.6),
    ];
    let count = current.deductions.len();
    b.table("detail_deductions", &columns, count, add, |b, i| {
        let row = finder(move |p| detail(p, id)?.deductions.get_mut(i));
        Row {
            cells: vec![
                b.text("name", move |p| Some(&mut row(p)?.name)),
                b.number("deducted_value", "", 1.0, move |p| Some(&mut row(p)?.value)),
                b.number("deducted_size", "", 1.0, move |p| Some(&mut row(p)?.size)),
            ],
            up: None,
            copy: copier(move |p| Some(&mut detail(p, id)?.deductions), i),
            remove: remover(move |p| Some(&mut detail(p, id)?.deductions), i),
        }
    });
}

/// What a block can hold, with the usual resistances of the surfaces of a wall (SS-EN ISO 6946).
fn fills(current: &Fill) -> Options<Fill> {
    let mut values: Vec<(SharedString, Fill)> = vec![
        (
            tr("detail.outdoors"),
            Fill::Outdoors {
                surface_m2k_w: OUTER_SURFACE_M2K_W,
            },
        ),
        (
            tr("detail.indoors"),
            Fill::Indoors {
                surface_m2k_w: inner_surface_m2k_w(90.0),
            },
        ),
    ];
    let current = match current {
        Fill::Solid(material) => Some(material),
        Fill::Indoors { .. } | Fill::Outdoors { .. } => None,
    };
    values.extend(
        materials_with(current)
            .into_iter()
            .map(|m| (m.name.clone().into(), Fill::Solid(m))),
    );
    let same = |a: &Fill, b: &Fill| match (a, b) {
        (Fill::Solid(a), Fill::Solid(b)) => a.name == b.name,
        _ => same_kind(a, b),
    };
    Options {
        rebuilds: true,
        ..Options::new(values, same)
    }
}

fn detail_blocks(b: &mut Builder, id: Id, current: &Detail) {
    let is_point = current.is_point;
    let mut columns = vec![
        ("fill", 2.6),
        ("conductivity_or_resistance", 1.5),
        ("from_left", 1.0),
        ("width", 1.0),
        ("from_bottom", 1.0),
        ("block_height", 1.0),
    ];
    if is_point {
        columns.extend([("from_front", 1.0), ("depth", 1.0)]);
    }
    let add = edit(move |p| {
        if let Some(detail) = detail(p, id)
            && let Some(last) = detail
                .blocks
                .last()
                .cloned()
                .or_else(|| library::detail().blocks.pop())
        {
            detail.blocks.push(last);
        }
    });
    let count = current.blocks.len();
    b.table("blocks", &columns, count, add, |b, i| {
        let block = finder(move |p| detail(p, id)?.blocks.get_mut(i));
        let fill = &current.blocks[i].fill;
        let property = if matches!(fill, Fill::Solid(_)) {
            b.number("conductivity", "", 1.0, move |p| {
                match &mut block(p)?.fill {
                    Fill::Solid(material) => Some(&mut material.conductivity_w_mk),
                    Fill::Indoors { .. } | Fill::Outdoors { .. } => None,
                }
            })
        } else {
            b.number("surface_resistance", "", 1.0, move |p| {
                match &mut block(p)?.fill {
                    Fill::Indoors { surface_m2k_w } | Fill::Outdoors { surface_m2k_w } => {
                        Some(surface_m2k_w)
                    }
                    Fill::Solid(_) => None,
                }
            })
        };
        let mut cells = vec![
            b.choice("fill", fills(fill), move |p| Some(&mut block(p)?.fill)),
            property,
            b.number("from_left", "", MILLIMETRES, move |p| {
                Some(&mut block(p)?.x_m)
            }),
            b.number("width", "", MILLIMETRES, move |p| {
                Some(&mut block(p)?.width_m)
            }),
            b.number("from_bottom", "", MILLIMETRES, move |p| {
                Some(&mut block(p)?.y_m)
            }),
            b.number("block_height", "", MILLIMETRES, move |p| {
                Some(&mut block(p)?.height_m)
            }),
        ];
        if is_point {
            cells.push(b.number("from_front", "", MILLIMETRES, move |p| {
                Some(&mut block(p)?.z_m)
            }));
            cells.push(b.number("depth", "", MILLIMETRES, move |p| {
                Some(&mut block(p)?.depth_m)
            }));
        }
        Row {
            cells,
            up: raiser(move |p| Some(&mut detail(p, id)?.blocks), i),
            copy: copier(move |p| Some(&mut detail(p, id)?.blocks), i),
            remove: remover(move |p| Some(&mut detail(p, id)?.blocks), i),
        }
    });
}

/// The library's materials, and one from another project that isn't among them.
fn materials_with(current: Option<&Material>) -> Vec<Material> {
    let mut materials = library::materials();
    let own = current.filter(|own| !materials.iter().any(|m| m.name == own.name));
    materials.extend(own.cloned());
    materials
}

/// Moves one row of a table up. The first row has nowhere to go.
fn raiser<T: 'static>(
    rows: impl for<'x> Fn(&'x mut Project) -> Option<&'x mut Vec<T>> + 'static,
    index: usize,
) -> Option<Edit> {
    (index > 0).then(|| {
        edit(move |p| {
            if let Some(rows) = rows(p).filter(|rows| index < rows.len()) {
                rows.swap(index - 1, index);
            }
        })
    })
}

/// Adds a row like another one, last in the table.
fn copier<T: Clone + 'static>(
    rows: impl for<'x> Fn(&'x mut Project) -> Option<&'x mut Vec<T>> + 'static,
    index: usize,
) -> Option<Edit> {
    Some(edit(move |p| {
        if let Some(rows) = rows(p) {
            rows.extend(rows.get(index).cloned());
        }
    }))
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

fn shade_page(b: &mut Builder, id: Id) {
    let Some(current) = b.session.read(b.cx).project().shade(id).cloned() else {
        return;
    };
    let cells = vec![b.text("name", move |p| Some(&mut shade(p, id)?.name))];
    b.fields_with_hint("shade", cells);

    let nothing_yet = Overhang {
        depth_m: 0.0,
        distance_m: 0.0,
        past_sides_m: 0.0,
    };
    let mut cells = vec![b.optional("has_overhang", nothing_yet, move |p| {
        Some(&mut shade(p, id)?.overhang)
    })];
    if current.overhang.is_some() {
        let overhang = finder(move |p| shade(p, id)?.overhang.as_mut());
        cells.extend([
            b.size("overhang_depth", "m", 1.0, move |p| {
                Some(&mut overhang(p)?.depth_m)
            }),
            b.number("overhang_distance", "m", 1.0, move |p| {
                Some(&mut overhang(p)?.distance_m)
            }),
            b.number("overhang_past", "m", 1.0, move |p| {
                Some(&mut overhang(p)?.past_sides_m)
            }),
        ]);
    }
    b.fields_with_hint("overhang", cells);

    let nothing_yet = SideScreen {
        depth_m: 0.0,
        distance_m: 0.0,
    };
    let mut cells = vec![b.optional("has_left", nothing_yet, move |p| {
        Some(&mut shade(p, id)?.left)
    })];
    if current.left.is_some() {
        let left = finder(move |p| shade(p, id)?.left.as_mut());
        cells.extend([
            b.size("left_depth", "m", 1.0, move |p| Some(&mut left(p)?.depth_m)),
            b.number("left_distance", "m", 1.0, move |p| {
                Some(&mut left(p)?.distance_m)
            }),
        ]);
    }
    cells.push(b.optional("has_right", nothing_yet, move |p| {
        Some(&mut shade(p, id)?.right)
    }));
    if current.right.is_some() {
        let right = finder(move |p| shade(p, id)?.right.as_mut());
        cells.extend([
            b.size("right_depth", "m", 1.0, move |p| {
                Some(&mut right(p)?.depth_m)
            }),
            b.number("right_distance", "m", 1.0, move |p| {
                Some(&mut right(p)?.distance_m)
            }),
        ]);
    }
    b.fields_with_hint("side_screens", cells);

    if current.sticks_out() {
        let cells = vec![
            b.size("opening_width", "m", 1.0, move |p| {
                Some(&mut shade(p, id)?.opening_width_m)
            }),
            b.size("opening_height", "m", 1.0, move |p| {
                Some(&mut shade(p, id)?.opening_height_m)
            }),
        ];
        b.fields_with_hint("shade_opening", cells);
    }
    obstacles(b, id, current.obstacles.len());
}

fn obstacles(b: &mut Builder, id: Id, count: usize) {
    let columns = [
        ("name", 3.0),
        ("from_direction", 1.5),
        ("to_direction", 1.5),
        ("obstacle_height", 1.5),
    ];
    let add = edit(move |p| {
        if let Some(shade) = shade(p, id) {
            // From east to west by way of south. The height has to be filled in.
            shade.obstacles.push(Obstacle {
                name: tr("new.obstacle").into(),
                from_deg: 90.0,
                to_deg: 270.0,
                height_deg: 0.0,
            });
        }
    });
    b.table("obstacles", &columns, count, add, |b, i| {
        let obstacle = finder(move |p| shade(p, id)?.obstacles.get_mut(i));
        Row {
            cells: vec![
                b.text("name", move |p| Some(&mut obstacle(p)?.name)),
                b.direction("from_direction", move |p| Some(&mut obstacle(p)?.from_deg)),
                b.direction("to_direction", move |p| Some(&mut obstacle(p)?.to_deg)),
                b.size("obstacle_height", "°", 1.0, move |p| {
                    Some(&mut obstacle(p)?.height_deg)
                }),
            ],
            up: None,
            copy: copier(move |p| Some(&mut shade(p, id)?.obstacles), i),
            remove: remover(move |p| Some(&mut shade(p, id)?.obstacles), i),
        }
    });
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
        b.number("moisture", "g/h m²", 1.0, move |p| {
            Some(&mut case(p, id)?.moisture_g_h_m2)
        }),
    ];
    b.fields_with_hint("gains", cells);

    let usual = Activity {
        activity_met: 1.2,
        lightest_clo: 0.5,
        warmest_clo: 1.0,
        air_speed_m_s: 0.1,
    };
    let activity = finder(move |p| case(p, id)?.activity.as_mut());
    let mut cells = vec![b.optional("judges_comfort", usual, move |p| {
        Some(&mut case(p, id)?.activity)
    })];
    let project = b.session.read(b.cx).project();
    if project
        .operating_case(id)
        .is_some_and(|c| c.activity.is_some())
    {
        cells.extend([
            b.number("activity_met", "met", 1.0, move |p| {
                Some(&mut activity(p)?.activity_met)
            }),
            b.number("lightest_clothing", "clo", 1.0, move |p| {
                Some(&mut activity(p)?.lightest_clo)
            }),
            b.number("warmest_clothing", "clo", 1.0, move |p| {
                Some(&mut activity(p)?.warmest_clo)
            }),
            b.number("air_speed", "m/s", 1.0, move |p| {
                Some(&mut activity(p)?.air_speed_m_s)
            }),
        ]);
    }
    b.fields_with_hint("comfort", cells);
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
        b.number("recirculated", "%", PERCENT, move |p| {
            Some(&mut unit(p, id)?.recirculated_share)
        }),
    ];
    b.fields_with_hint("air_handling_unit", cells);
    let mut cells = vec![b.optional("recovers", 0.8, move |p| {
        Some(&mut unit(p, id)?.heat_recovery)
    })];
    if current.heat_recovery.is_some() {
        cells.push(b.number("heat_recovery", "%", PERCENT, move |p| {
            unit(p, id)?.heat_recovery.as_mut()
        }));
        cells.push(b.number("moisture_recovery", "%", PERCENT, move |p| {
            Some(&mut unit(p, id)?.moisture_recovery)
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
        cells.push(b.optional("coil_condenses", 10.0, move |p| {
            Some(&mut unit(p, id)?.coil_surface_c)
        }));
        if current.coil_surface_c.is_some() {
            cells.push(b.number("coil_surface", "°C", 1.0, move |p| {
                unit(p, id)?.coil_surface_c.as_mut()
            }));
        }
    }
    b.fields_with_hint("coils", cells);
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
    let cases = plain(references(b, List::OperatingCases));
    let categories: Vec<(SharedString, Category)> =
        text::CATEGORIES.map(|c| (text::category(c), c)).into();
    let cells = vec![
        b.text("name", move |p| Some(&mut zone(p, id)?.name)),
        b.choice("category", plain(categories), move |p| {
            Some(&mut zone(p, id)?.category)
        }),
        area(b, id, &current, Measured::Floor),
        b.size("air_volume", "m³", 1.0, move |p| {
            Some(&mut zone(p, id)?.air_volume_m3)
        }),
        b.number("storeys", "", 1.0, move |p| Some(&mut zone(p, id)?.storeys)),
        b.choice("operating_case", cases, move |p| {
            Some(&mut zone(p, id)?.operating_case)
        }),
    ];
    b.fields_with_hint("zone", cells);
}

fn zone_part_page(b: &mut Builder, part: ZonePart, id: Id) {
    let mut zones = b.session.read(b.cx).project().zones.iter();
    let Some(current) = zones.find(|z| z.id == id).cloned() else {
        return;
    };
    match part {
        ZonePart::Surfaces => {
            parts(b, id, &current);
            measures(b, id, &current);
        }
        ZonePart::Windows => windows(b, id, &current),
        ZonePart::ThermalBridges => thermal_bridges(b, id, &current.thermal_bridges),
        ZonePart::Ventilation => ventilation(b, id, &current),
        ZonePart::Operation => schedule(b, id, current.schedule.len()),
    }
}

fn ventilation(b: &mut Builder, id: Id, current: &Zone) {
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
            with_areas_of(p, id)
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

    let faster = Boost {
        largest_share: 2.0,
        from_c: 23.0,
        to_c: 25.0,
    };
    let boost = finder(move |p| zone(p, id)?.boost.as_mut());
    let mut cells = vec![b.optional("boosts", faster, move |p| Some(&mut zone(p, id)?.boost))];
    if current.boost.is_some() {
        cells.extend([
            b.number("boost_share", "%", PERCENT, move |p| {
                Some(&mut boost(p)?.largest_share)
            }),
            b.number("boost_from", "°C", 1.0, move |p| {
                Some(&mut boost(p)?.from_c)
            }),
            b.number("boost_to", "°C", 1.0, move |p| Some(&mut boost(p)?.to_c)),
        ]);
    }
    b.fields_with_hint("boost", cells);
    humidity(b, id, current);
    air_from(b, id, current.air_from.len());
}

/// What takes vapour from the air of a zone and what adds it.
fn humidity(b: &mut Builder, id: Id, current: &Zone) {
    let mut cells = vec![b.optional("cooler_condenses", 12.0, move |p| {
        Some(&mut zone(p, id)?.cooler_surface_c)
    })];
    if current.cooler_surface_c.is_some() {
        cells.push(b.number("cooler_surface", "°C", 1.0, move |p| {
            zone(p, id)?.cooler_surface_c.as_mut()
        }));
    }
    let ordinary = Humidifier {
        lowest_relative_humidity: 0.3,
        heat: HumidifierHeat::Electricity,
    };
    cells.push(b.optional("humidifies", ordinary, move |p| {
        Some(&mut zone(p, id)?.humidifier)
    }));
    if current.humidifier.is_some() {
        let humidifier = finder(move |p| zone(p, id)?.humidifier.as_mut());
        cells.push(b.number("lowest_humidity", "%", PERCENT, move |p| {
            Some(&mut humidifier(p)?.lowest_relative_humidity)
        }));
        let kinds = [HumidifierHeat::Electricity, HumidifierHeat::HeatingSystem];
        let kinds = kinds.map(|heat| (text::humidifier_heat(heat), heat));
        cells.push(b.choice("humidifier_heat", plain(kinds.into()), move |p| {
            Some(&mut humidifier(p)?.heat)
        }));
    }
    b.fields_with_hint("humidity", cells);
}

fn with_areas_of(p: &Project, id: Id) -> Option<Zone> {
    p.zones.iter().find(|z| z.id == id).map(with_areas)
}

/// An area to type in, or the one that its measurements give.
fn area(b: &mut Builder, id: Id, current: &Zone, what: Measured) -> Cell {
    let key = if what == Measured::Floor {
        "floor_area"
    } else {
        "area"
    };
    if current.is_measured(what) {
        return b.computed(key, move |p| {
            let zone = p.zones.iter().find(|z| z.id == id);
            let measures = zone.iter().flat_map(|z| &z.measures);
            let area_m2 = measures
                .filter(|m| m.of == what)
                .map(Measure::area_m2)
                .sum();
            format!("{} m²", number(area_m2, 1))
        });
    }
    b.size(key, "m²", 1.0, move |p| {
        let zone = zone(p, id)?;
        match what {
            Measured::Floor => Some(&mut zone.floor_area_m2),
            Measured::Part(index) => Some(&mut zone.parts.get_mut(index)?.area_m2),
            Measured::Window(index) => Some(&mut zone.windows.get_mut(index)?.area_m2),
        }
    })
}

/// What has been measured on the drawings, for the floor, the parts and the windows.
fn measures(b: &mut Builder, id: Id, current: &Zone) {
    let things = move |p: &Project| {
        let mut things = vec![(tr("field.floor_area"), Measured::Floor)];
        if let Some(zone) = p.zones.iter().find(|z| z.id == id) {
            let parts = zone.parts.iter().enumerate();
            things.extend(parts.map(|(i, part)| (part.name.clone().into(), Measured::Part(i))));
            let windows = zone.windows.iter().enumerate();
            things.extend(windows.map(|(i, w)| (w.name.clone().into(), Measured::Window(i))));
        }
        things
    };
    let add = edit(move |p| {
        if let Some(zone) = zone(p, id) {
            // Most things have more than one measurement.
            let of = zone.measures.last().map_or(Measured::Floor, |m| m.of);
            zone.measures.push(Measure {
                of,
                count: 1.0,
                width_m: 0.0,
                height_m: 0.0,
            });
        }
    });
    let columns = [
        ("measured", 3.0),
        ("count", 1.0),
        ("width_m", 1.2),
        ("height_m", 1.2),
        ("area", 1.2),
    ];
    let count = current.measures.len();
    b.table("measures", &columns, count, add, |b, i| {
        let measure = finder(move |p| zone(p, id)?.measures.get_mut(i));
        let things = Options {
            // The area turns from something to type in into something worked out.
            rebuilds: true,
            ..on_this_page(b, things)
        };
        Row {
            cells: vec![
                b.choice("measured", things, move |p| Some(&mut measure(p)?.of)),
                b.number("count", "", 1.0, move |p| Some(&mut measure(p)?.count)),
                b.size("width_m", "m", 1.0, move |p| Some(&mut measure(p)?.width_m)),
                b.size("height_m", "m", 1.0, move |p| {
                    Some(&mut measure(p)?.height_m)
                }),
                b.computed("area", move |p| {
                    let zone = p.zones.iter().find(|z| z.id == id);
                    zone.and_then(|z| z.measures.get(i))
                        .map_or_else(String::new, |m| format!("{} m²", number(m.area_m2(), 1)))
                }),
            ],
            up: None,
            copy: copier(move |p| Some(&mut zone(p, id)?.measures), i),
            remove: remover(move |p| Some(&mut zone(p, id)?.measures), i),
        }
    });
}

fn parts(b: &mut Builder, id: Id, current: &Zone) {
    // Where windows sit in a part, what is left of it is of interest too.
    let has_net_area = current
        .windows
        .iter()
        .any(|window| window.sits_in.is_some());
    let mut columns = vec![
        ("name", 2.0),
        ("construction", 2.6),
        ("exposure", 1.7),
        ("area", 1.0),
    ];
    if has_net_area {
        columns.push(("net_area", 1.0));
    }
    columns.extend([("exposure_detail", 1.3), ("tilt", 0.9), ("height", 1.0)]);
    let first = references(b, List::Constructions)
        .first()
        .map_or(0, |(_, id)| *id);
    let add = edit(move |p| {
        if let Some(zone) = zone(p, id) {
            // The next wall is often like the last one, but never of the same size.
            let last = zone.parts.last().cloned().unwrap_or(Part {
                name: String::new(),
                construction: first,
                area_m2: 0.0,
                exposure: Exposure::Outdoor(SOUTH_WALL),
                height_m: 1.5,
            });
            zone.parts.push(Part {
                name: tr("new.part").into(),
                area_m2: 0.0,
                ..last
            });
        }
    });
    b.table("parts", &columns, current.parts.len(), add, |b, i| {
        let part = finder(move |p| zone(p, id)?.parts.get_mut(i));
        let mut exposures = vec![
            (tr("exposure.outdoor"), Exposure::Outdoor(SOUTH_WALL)),
            (tr("exposure.ground"), Exposure::Ground { perimeter_m: 0.0 }),
            (
                tr("exposure.unheated"),
                Exposure::Unheated { reduction: 0.5 },
            ),
            (tr("exposure.internal"), Exposure::Internal),
        ];
        if let Some((_, other)) = other_zones(b, id).first() {
            let shared = Exposure::Zone { id: *other };
            exposures.push((tr("exposure.zone"), shared));
        }
        let exposures = Options {
            rebuilds: true,
            ..Options::new(exposures, same_kind)
        };
        let constructions = plain(references(b, List::Constructions));
        let mut cells = vec![
            b.text("name", move |p| Some(&mut part(p)?.name)),
            b.choice("construction", constructions, move |p| {
                Some(&mut part(p)?.construction)
            }),
            b.choice("exposure", exposures, move |p| Some(&mut part(p)?.exposure)),
            area(b, id, current, Measured::Part(i)),
        ];
        if has_net_area {
            cells.push(b.computed("net_area", move |p| {
                with_areas_of(p, id)
                    .and_then(|z| z.parts.get(i).map(|part| part.area_m2))
                    .map_or_else(String::new, |m2| format!("{} m²", number(m2, 1)))
            }));
        }
        let orientation = finder(move |p| match &mut part(p)?.exposure {
            Exposure::Outdoor(orientation) => Some(orientation),
            _ => None,
        });
        cells.extend(match current.parts[i].exposure {
            Exposure::Outdoor(_) => [
                b.direction("azimuth", move |p| Some(&mut orientation(p)?.azimuth_deg)),
                b.number("tilt", "°", 1.0, move |p| {
                    Some(&mut orientation(p)?.tilt_deg)
                }),
            ],
            Exposure::Ground { .. } => [
                b.size(
                    "perimeter",
                    &tr("unit.perimeter"),
                    1.0,
                    move |p| match &mut part(p)?.exposure {
                        Exposure::Ground { perimeter_m } => Some(perimeter_m),
                        _ => None,
                    },
                ),
                Cell::Covered,
            ],
            Exposure::Unheated { .. } => [
                b.number(
                    "reduction",
                    &tr("unit.reduction"),
                    PERCENT,
                    move |p| match &mut part(p)?.exposure {
                        Exposure::Unheated { reduction } => Some(reduction),
                        _ => None,
                    },
                ),
                Cell::Covered,
            ],
            Exposure::Internal => [Cell::Empty, Cell::Empty],
            Exposure::Zone { .. } => {
                let zones = plain(other_zones(b, id));
                let other = b.choice("other_zone", zones, move |p| match &mut part(p)?.exposure {
                    Exposure::Zone { id } => Some(id),
                    _ => None,
                });
                [other, Cell::Covered]
            }
        });
        cells.push(b.number("height", "m", 1.0, move |p| Some(&mut part(p)?.height_m)));
        Row {
            cells,
            up: None,
            // The measurements stay with the first one. The copy gets the area they gave.
            copy: Some(edit(move |p| {
                if let Some(zone) = zone(p, id)
                    && let Some(mut part) = zone.parts.get(i).cloned()
                {
                    part.area_m2 = zone
                        .measured_area_m2(Measured::Part(i))
                        .unwrap_or(part.area_m2);
                    zone.parts.push(part);
                }
            })),
            remove: edit(move |p| {
                if let Some(zone) = zone(p, id).filter(|zone| i < zone.parts.len()) {
                    zone.remove_part(i);
                }
            }),
        }
    });
}

/// The zones that a zone can share a wall or air with.
fn other_zones(b: &Builder, id: Id) -> Vec<(SharedString, Id)> {
    let mut zones = references(b, List::Zones);
    zones.retain(|(_, other)| *other != id);
    zones
}

/// Air led here from other zones. A building with one zone has none.
fn air_from(b: &mut Builder, id: Id, count: usize) {
    let zones = other_zones(b, id);
    let Some((_, first)) = zones.first().cloned() else {
        return;
    };
    let add = edit(move |p| {
        if let Some(zone) = zone(p, id) {
            zone.air_from.push(AirFrom {
                zone: first,
                flow_l_s: 0.0,
            });
        }
    });
    let columns = [("other_zone", 3.0), ("air_from", 1.2)];
    b.table("air_from", &columns, count, add, |b, i| {
        let air = finder(move |p| zone(p, id)?.air_from.get_mut(i));
        Row {
            cells: vec![
                b.choice("other_zone", plain(zones.clone()), move |p| {
                    Some(&mut air(p)?.zone)
                }),
                b.number("air_from", "l/s", 1.0, move |p| Some(&mut air(p)?.flow_l_s)),
            ],
            up: None,
            copy: None,
            remove: remover(move |p| Some(&mut zone(p, id)?.air_from), i),
        }
    });
}

/// Turns a window the same way as the wall or roof that it sits in.
fn face_like_wall(zone: &mut Zone, window: usize) {
    let Some(window) = zone.windows.get_mut(window) else {
        return;
    };
    let wall = window.sits_in.and_then(|wall| zone.parts.get(wall));
    if let Some(Part {
        exposure: Exposure::Outdoor(orientation),
        ..
    }) = wall
    {
        window.orientation = *orientation;
    }
}

fn windows(b: &mut Builder, id: Id, current: &Zone) {
    let has_shades = !b.session.read(b.cx).project().shades.is_empty();
    // The names give way to the choice of a shade, so that the buttons of the rows stay in sight.
    let (name, sits_in, window_type) = if has_shades {
        (1.65, 1.95, 1.75)
    } else {
        (1.8, 2.0, 2.2)
    };
    let mut columns = vec![
        ("name", name),
        ("sits_in", sits_in),
        ("window_type", window_type),
        ("area", 0.95),
        ("azimuth", 1.2),
        ("tilt", 0.95),
        ("height", 1.0),
        ("horizon", 1.0),
    ];
    if has_shades {
        columns.push(("shade", 1.55));
    }
    let first = references(b, List::WindowTypes)
        .first()
        .map_or(0, |(_, id)| *id);
    let add = edit(move |p| {
        if let Some(zone) = zone(p, id) {
            let last = zone.windows.last().cloned().unwrap_or(Window {
                name: String::new(),
                window_type: first,
                area_m2: 0.0,
                orientation: SOUTH_WALL,
                height_m: 1.5,
                horizon_deg: 10.0,
                shade: None,
                sits_in: None,
            });
            zone.windows.push(Window {
                name: tr("new.window").into(),
                area_m2: 0.0,
                ..last
            });
        }
    });
    // A window sits in something that faces the outdoor air. What is wrong already is shown.
    let walls = move |p: &Project, chosen: Option<usize>| {
        let mut walls = vec![(tr("choice.already_deducted"), None)];
        if let Some(zone) = p.zones.iter().find(|z| z.id == id) {
            let parts = zone.parts.iter().enumerate();
            walls.extend(
                parts
                    .filter(|(i, part)| {
                        matches!(part.exposure, Exposure::Outdoor(_)) || chosen == Some(*i)
                    })
                    .map(|(i, part)| (part.name.clone().into(), Some(i))),
            );
        }
        walls
    };
    let count = current.windows.len();
    b.table("windows", &columns, count, add, |b, i| {
        let window = finder(move |p| zone(p, id)?.windows.get_mut(i));
        let types = plain(references(b, List::WindowTypes));
        let walls = Options {
            then: Some(edit(move |p| {
                if let Some(zone) = zone(p, id) {
                    face_like_wall(zone, i);
                }
            })),
            // The window faces the way its wall does, and its fields have to show that.
            rebuilds: true,
            ..plain(walls(
                b.session.read(b.cx).project(),
                current.windows[i].sits_in,
            ))
        };
        let mut cells = vec![
            b.text("name", move |p| Some(&mut window(p)?.name)),
            b.choice("sits_in", walls, move |p| Some(&mut window(p)?.sits_in)),
            b.choice("window_type", types, move |p| {
                Some(&mut window(p)?.window_type)
            }),
            area(b, id, current, Measured::Window(i)),
            b.direction("azimuth", move |p| {
                Some(&mut window(p)?.orientation.azimuth_deg)
            }),
            b.number("tilt", "°", 1.0, move |p| {
                Some(&mut window(p)?.orientation.tilt_deg)
            }),
            b.number("height", "m", 1.0, move |p| Some(&mut window(p)?.height_m)),
            b.number("horizon", "°", 1.0, move |p| {
                Some(&mut window(p)?.horizon_deg)
            }),
        ];
        if has_shades {
            let mut shades = vec![(tr("choice.no_shade"), None)];
            let items = references(b, List::Shades).into_iter();
            shades.extend(items.map(|(name, id)| (name, Some(id))));
            cells.push(b.choice("shade", plain(shades), move |p| Some(&mut window(p)?.shade)));
        }
        Row {
            cells,
            up: None,
            copy: Some(edit(move |p| {
                if let Some(zone) = zone(p, id)
                    && let Some(mut window) = zone.windows.get(i).cloned()
                {
                    let measured_m2 = zone.measured_area_m2(Measured::Window(i));
                    window.area_m2 = measured_m2.unwrap_or(window.area_m2);
                    zone.windows.push(window);
                }
            })),
            remove: edit(move |p| {
                if let Some(zone) = zone(p, id).filter(|zone| i < zone.windows.len()) {
                    zone.remove_window(i);
                }
            }),
        }
    });
}

fn thermal_bridges(b: &mut Builder, id: Id, current: &[ThermalBridge]) {
    let has_details = !b.session.read(b.cx).project().details.is_empty();
    let add = edit(move |p| {
        if let Some(zone) = zone(p, id) {
            let name = tr("new.thermal_bridge").into();
            zone.thermal_bridges.push(ThermalBridge {
                name,
                psi_w_mk: 0.0,
                length_m: 0.0,
                detail: None,
            });
        }
    });
    let mut columns = vec![("name", 3.0)];
    if has_details {
        columns.push(("psi_from", 2.4));
    }
    columns.extend([("psi", 1.5), ("length_or_count", 1.4), ("loss", 1.2)]);
    let count = current.len();
    b.table("thermal_bridges", &columns, count, add, |b, i| {
        let bridge = finder(move |p| zone(p, id)?.thermal_bridges.get_mut(i));
        // What the detail gives is shown when it has been worked out.
        let known = move |p: &Project| -> Option<ThermalBridge> {
            let zone = p.zones.iter().find(|z| z.id == id)?;
            let mut bridge = zone.thermal_bridges.get(i)?.clone();
            if let Some(id) = bridge.detail {
                bridge.psi_w_mk = value(p, id)?;
            }
            Some(bridge)
        };
        let shown = move |p: &Project, figure: fn(&ThermalBridge) -> String| {
            known(p).map_or_else(|| "–".to_owned(), |bridge| figure(&bridge))
        };
        let mut cells = vec![b.text("name", move |p| Some(&mut bridge(p)?.name))];
        if has_details {
            let mut sources = vec![(tr("choice.own_value"), None)];
            let details = references(b, List::Details).into_iter();
            sources.extend(details.map(|(name, id)| (name, Some(id))));
            let sources = Options {
                rebuilds: true,
                ..plain(sources)
            };
            cells.push(b.choice("psi_from", sources, move |p| Some(&mut bridge(p)?.detail)));
        }
        let psi = if current[i].detail.is_some() {
            b.computed("psi", move |p| shown(p, |x| number(x.psi_w_mk, 3)))
        } else {
            b.number("psi", "", 1.0, move |p| Some(&mut bridge(p)?.psi_w_mk))
        };
        cells.extend([
            psi,
            b.size("length", "", 1.0, move |p| Some(&mut bridge(p)?.length_m)),
            b.computed("loss", move |p| shown(p, |x| number(x.loss_w_k(), 2))),
        ]);
        Row {
            cells,
            up: None,
            copy: copier(move |p| Some(&mut zone(p, id)?.thermal_bridges), i),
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
    let add = edit(move |p| {
        if let Some(zone) = zone(p, id) {
            // It changes nothing until another case is chosen.
            zone.schedule.push(ScheduleRule {
                operating_case: zone.operating_case,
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
    b.table("schedule", &columns, count, add, |b, i| {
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
            copy: copier(move |p| Some(&mut zone(p, id)?.schedule), i),
            remove: remover(move |p| Some(&mut zone(p, id)?.schedule), i),
        }
    });
}

fn plant(b: &mut Builder) {
    let current = b.session.read(b.cx).project().plant.clone();
    heat_pumps(b, &current);
    boreholes(b, &current);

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

    let sources = vec![
        (tr("choice.no_cooling"), None),
        (
            tr("choice.chiller"),
            Some(CoolingSource::Chiller {
                cop: 3.5,
                rated: None,
            }),
        ),
        (
            tr("choice.district_cooling"),
            Some(CoolingSource::DistrictCooling),
        ),
    ];
    let same = |a: &Option<CoolingSource>, b: &Option<CoolingSource>| match (a, b) {
        (Some(a), Some(b)) => same_kind(a, b),
        _ => a.is_none() && b.is_none(),
    };
    let sources = Options {
        rebuilds: true,
        ..Options::new(sources, same)
    };
    let mut cells = vec![b.choice("cooling_source", sources, |p| Some(&mut p.plant.cooling))];
    if let Some(CoolingSource::Chiller { rated, .. }) = current.cooling {
        chiller(b, &mut cells, rated.is_some());
    }
    b.fields_with_hint("cooling", cells);
    free_cooling(b, &current);
    solar_collector(b, current.solar_collector.is_some());
    solar_cells(b, &current);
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

/// A usual heat pump of a kind.
fn usual_pump(source: HeatSource) -> HeatPump {
    let (rated_source_c, rated_cop) = match source {
        HeatSource::Ground { .. } => (0.0, 4.5),
        HeatSource::OutdoorAir => (7.0, 4.5),
        HeatSource::ExhaustAir { .. } => (20.0, 4.0),
    };
    HeatPump {
        source,
        rated_heat_w: 6000.0,
        rated_cop,
        rated_source_c,
        rated_supply_c: 35.0,
        makes_hot_water: true,
    }
}

/// A heat pump of another kind has a data sheet of its own, so its rating point comes along.
/// The rest is what the user has typed.
fn change_kind(pump: &mut HeatPump, new: HeatPump) {
    *pump = HeatPump {
        rated_heat_w: pump.rated_heat_w,
        makes_hot_water: pump.makes_hot_water,
        ..new
    };
}

const ROOF: Orientation = Orientation {
    azimuth_deg: 180.0,
    tilt_deg: 30.0,
};

/// One pump on each row, in the order they start.
fn heat_pumps(b: &mut Builder, plant: &Plant) {
    let columns = [
        ("heat_source", 1.6),
        ("heat_pump_use", 1.9),
        ("source_limit", 1.4),
        ("rated_heat", 1.1),
        ("rated_cop", 0.9),
        ("rated_source", 1.1),
        ("rated_supply", 1.2),
    ];
    let add = edit(|p| {
        p.plant.heat_pumps.push(HeatPump {
            rated_heat_w: 0.0,
            ..usual_pump(HeatSource::Ground { brine_c: 0.0 })
        });
    });
    let follows_boreholes = plant.boreholes.is_some();
    let count = plant.heat_pumps.len();
    b.table("heat_pumps", &columns, count, add, |b, i| {
        let pump = finder(move |p| p.plant.heat_pumps.get_mut(i));
        let current = &plant.heat_pumps[i];
        let sources = [
            HeatSource::Ground { brine_c: 0.0 },
            HeatSource::OutdoorAir,
            HeatSource::ExhaustAir { coldest_c: 2.0 },
        ];
        let sources = sources.map(|source| (text::heat_source(source), usual_pump(source)));
        let sources = Options {
            put: change_kind,
            rebuilds: true,
            ..Options::new(sources.into(), |a: &HeatPump, b| {
                same_kind(&a.source, &b.source)
            })
        };
        let uses = vec![
            (tr("choice.heating_and_water"), true),
            (tr("choice.heating_only"), false),
        ];
        let limit = match current.source {
            HeatSource::Ground { .. } if follows_boreholes => {
                b.computed("source_limit", |_| tr("list.boreholes").to_string())
            }
            HeatSource::OutdoorAir => b.computed("source_limit", |_| "–".to_owned()),
            HeatSource::Ground { .. } | HeatSource::ExhaustAir { .. } => {
                b.number("source_limit", "", 1.0, move |p| {
                    match &mut pump(p)?.source {
                        HeatSource::Ground { brine_c: limit_c }
                        | HeatSource::ExhaustAir { coldest_c: limit_c } => Some(limit_c),
                        HeatSource::OutdoorAir => None,
                    }
                })
            }
        };
        Row {
            cells: vec![
                b.choice("heat_source", sources, pump),
                b.choice("heat_pump_use", plain(uses), move |p| {
                    Some(&mut pump(p)?.makes_hot_water)
                }),
                limit,
                b.size("rated_heat", "", KILOWATTS, move |p| {
                    Some(&mut pump(p)?.rated_heat_w)
                }),
                b.number("rated_cop", "", 1.0, move |p| Some(&mut pump(p)?.rated_cop)),
                b.number("rated_source", "", 1.0, move |p| {
                    Some(&mut pump(p)?.rated_source_c)
                }),
                b.number("rated_supply", "", 1.0, move |p| {
                    Some(&mut pump(p)?.rated_supply_c)
                }),
            ],
            up: (i > 0).then(|| {
                edit(move |p| {
                    if i < p.plant.heat_pumps.len() {
                        p.plant.heat_pumps.swap(i - 1, i);
                    }
                })
            }),
            copy: copier(|p| Some(&mut p.plant.heat_pumps), i),
            remove: remover(|p| Some(&mut p.plant.heat_pumps), i),
        }
    });
}

fn boreholes(b: &mut Builder, plant: &Plant) {
    fn field(p: &mut Project) -> Option<&mut Boreholes> {
        p.plant.boreholes.as_mut()
    }
    let initial = Boreholes {
        rows: 1,
        per_row: 1,
        spacing_m: 20.0,
        depth_m: 150.0,
        undisturbed_c: 8.0,
        conductivity_w_mk: 3.5,
        resistance_mk_w: 0.1,
        years_in_use: 10,
    };
    let mut cells = vec![b.optional("has_boreholes", initial, |p| Some(&mut p.plant.boreholes))];
    if plant.boreholes.is_some() {
        cells.extend([
            b.number("borehole_rows", "", 1.0, |p| Some(&mut field(p)?.rows)),
            b.number("boreholes_per_row", "", 1.0, |p| {
                Some(&mut field(p)?.per_row)
            }),
            b.number("borehole_spacing", "m", 1.0, |p| {
                Some(&mut field(p)?.spacing_m)
            }),
            b.number("borehole_depth", "m", 1.0, |p| Some(&mut field(p)?.depth_m)),
            b.number("undisturbed", "°C", 1.0, |p| {
                Some(&mut field(p)?.undisturbed_c)
            }),
            b.number("rock_conductivity", "W/mK", 1.0, |p| {
                Some(&mut field(p)?.conductivity_w_mk)
            }),
            b.number("borehole_resistance", "mK/W", 1.0, |p| {
                Some(&mut field(p)?.resistance_mk_w)
            }),
            b.number("years_in_use", "", 1.0, |p| {
                Some(&mut field(p)?.years_in_use)
            }),
        ]);
    }
    b.fields_with_hint("boreholes", cells);
}

fn chiller(b: &mut Builder, cells: &mut Vec<Cell>, follows_weather: bool) {
    fn rating(p: &mut Project) -> Option<&mut Option<ChillerRating>> {
        match &mut p.plant.cooling {
            Some(CoolingSource::Chiller { rated, .. }) => Some(rated),
            _ => None,
        }
    }
    cells.push(
        b.number("chiller_cop", "", 1.0, |p| match &mut p.plant.cooling {
            Some(CoolingSource::Chiller { cop, .. }) => Some(cop),
            _ => None,
        }),
    );
    let initial = ChillerRating {
        outdoor_c: 35.0,
        water_c: 7.0,
    };
    cells.push(b.optional("chiller_weather", initial, rating));
    if follows_weather {
        cells.extend([
            b.number("chiller_outdoor", "°C", 1.0, |p| {
                Some(&mut rating(p)?.as_mut()?.outdoor_c)
            }),
            b.number("chiller_water", "°C", 1.0, |p| {
                Some(&mut rating(p)?.as_mut()?.water_c)
            }),
        ]);
    }
}

fn free_cooling(b: &mut Builder, plant: &Plant) {
    fn cooling(p: &mut Project) -> Option<&mut FreeCooling> {
        p.plant.free_cooling.as_mut()
    }
    let initial = FreeCooling {
        source: FreeCoolingSource::OutdoorAir,
        max_power_w: 5000.0,
        warmest_source_c: 10.0,
        cop: 20.0,
    };
    let mut cells = vec![b.optional("has_free_cooling", initial, |p| {
        Some(&mut p.plant.free_cooling)
    })];
    if plant.free_cooling.is_some() {
        let sources = [FreeCoolingSource::OutdoorAir, FreeCoolingSource::Boreholes];
        let sources = sources.map(|source| (text::free_cooling_source(source), source));
        cells.extend([
            b.choice("free_cooling_source", plain(sources.into()), |p| {
                Some(&mut cooling(p)?.source)
            }),
            b.number("free_cooling_power", "kW", KILOWATTS, |p| {
                Some(&mut cooling(p)?.max_power_w)
            }),
            b.number("warmest_source", "°C", 1.0, |p| {
                Some(&mut cooling(p)?.warmest_source_c)
            }),
            b.number("free_cooling_cop", "", 1.0, |p| Some(&mut cooling(p)?.cop)),
        ]);
    }
    b.fields_with_hint("free_cooling", cells);
}

fn solar_collector(b: &mut Builder, has_collector: bool) {
    fn collector(p: &mut Project) -> Option<&mut SolarCollector> {
        p.plant.solar_collector.as_mut()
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
            b.direction("azimuth", |p| {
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
}

/// One row for each group of panels that face the same way, and the battery they share.
fn solar_cells(b: &mut Builder, plant: &Plant) {
    let columns = [
        ("peak_power", 1.0),
        ("azimuth", 1.0),
        ("tilt", 1.0),
        ("performance_ratio", 1.0),
    ];
    let add = edit(|p| {
        p.plant.solar_cells.push(SolarCells {
            peak_power_w: 0.0,
            orientation: ROOF,
            performance_ratio: 0.8,
        });
    });
    let count = plant.solar_cells.len();
    b.table("solar_cells", &columns, count, add, |b, i| {
        let cells = finder(move |p| p.plant.solar_cells.get_mut(i));
        Row {
            cells: vec![
                b.size("peak_power", "kW", KILOWATTS, move |p| {
                    Some(&mut cells(p)?.peak_power_w)
                }),
                b.direction("azimuth", move |p| {
                    Some(&mut cells(p)?.orientation.azimuth_deg)
                }),
                b.number("tilt", "°", 1.0, move |p| {
                    Some(&mut cells(p)?.orientation.tilt_deg)
                }),
                b.number("performance_ratio", "%", PERCENT, move |p| {
                    Some(&mut cells(p)?.performance_ratio)
                }),
            ],
            up: None,
            copy: copier(|p| Some(&mut p.plant.solar_cells), i),
            remove: remover(|p| Some(&mut p.plant.solar_cells), i),
        }
    });

    fn battery(p: &mut Project) -> Option<&mut Battery> {
        p.plant.battery.as_mut()
    }
    let initial = Battery {
        capacity_wh: 10_000.0,
        max_power_w: 5000.0,
        efficiency: 0.9,
    };
    let mut cells = vec![b.optional("has_battery", initial, |p| Some(&mut p.plant.battery))];
    if plant.battery.is_some() {
        cells.extend([
            b.number("battery_capacity", "kWh", KILOWATTS, |p| {
                Some(&mut battery(p)?.capacity_wh)
            }),
            b.number("battery_power", "kW", KILOWATTS, |p| {
                Some(&mut battery(p)?.max_power_w)
            }),
            b.number("battery_efficiency", "%", PERCENT, |p| {
                Some(&mut battery(p)?.efficiency)
            }),
        ]);
    }
    b.fields_with_hint("battery", cells);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_heat_pump_of_another_kind_brings_a_rating_point_of_its_own() {
        let project = library::example_house();
        for source in [
            HeatSource::Ground { brine_c: 0.0 },
            HeatSource::OutdoorAir,
            HeatSource::ExhaustAir { coldest_c: 2.0 },
        ] {
            let mut project = project.clone();
            project.plant.heat_pumps[0].rated_heat_w = 11_000.0;
            change_kind(&mut project.plant.heat_pumps[0], usual_pump(source));
            assert_eq!(project.plant.heat_pumps[0].source, source);
            assert_eq!(project.plant.heat_pumps[0].rated_heat_w, 11_000.0);
            assert_eq!(dygn_core::validate::validate(&project), [], "{source:?}");
        }
    }

    #[test]
    fn a_window_turns_with_its_wall_but_not_with_a_floor() {
        let mut project = library::example_house();
        let zone = &mut project.zones[0];
        let north = Orientation {
            azimuth_deg: 0.0,
            tilt_deg: 90.0,
        };
        zone.parts[0].exposure = Exposure::Outdoor(north);
        zone.windows[1].sits_in = Some(0);
        face_like_wall(zone, 1);
        assert_eq!(zone.windows[1].orientation, north);
        let ground = |part: &Part| matches!(part.exposure, Exposure::Ground { .. });
        zone.windows[1].sits_in = zone.parts.iter().position(ground);
        face_like_wall(zone, 1);
        assert_eq!(zone.windows[1].orientation, north);
    }

    #[test]
    fn floor_heating_starts_in_the_concrete() {
        let heated = |name: &str| {
            let mut constructions = library::constructions().into_iter();
            let mut layers = constructions
                .find(|c| c.name.starts_with(name))
                .unwrap()
                .layers;
            heat_a_layer(&mut layers);
            let index = layers.iter().position(|layer| layer.heated_w_m2.is_some());
            layers[index.unwrap()].material.name.clone()
        };
        assert_eq!(heated("Platta på mark"), "Betong");
        assert_eq!(heated("Mellanbjälklag, trä"), "Furu och gran");
    }

    #[test]
    fn weekdays_are_named_as_in_the_form() {
        assert_eq!(weekdays([true; 7]), "Alla dagar");
        let some = [true, false, false, false, false, true, false];
        assert_eq!(weekdays(some), "Måndag, Lördag");
    }
}
