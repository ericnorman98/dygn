//! What looks like a mistake in a project that can still be calculated. The figures stand, but the
//! engineer should look twice.

use crate::climate::LibraryPlace;
use crate::library;
use crate::model::{
    Category, ClimateChoice, Construction, Exposure, Id, OperatingCase, Part, Project, Shade, Zone,
};
use crate::resolve::with_all_areas;
use crate::results::Results;
use crate::simulate::{ZoneHour, heated_from};
use crate::solar::Orientation;
use crate::validate::Place;

#[derive(Clone, Debug, PartialEq)]
pub enum Doubt {
    /// The air volume doesn't go with Atemp.
    RoomHeight {
        zone: Id,
        height_m: f64,
    },
    /// No surface faces the outdoors, the ground or an unheated space in this direction.
    Without(Side),
    /// More windows than outer wall around them.
    MostlyWindows {
        window_m2: f64,
        wall_m2: f64,
    },
    /// Much more air is blown into the building than is taken out, or the other way around.
    UnevenAir {
        supply_l_s: f64,
        exhaust_l_s: f64,
    },
    TooHot {
        zone: Id,
        warmest_c: f64,
    },
    /// The same wall seems to be entered in both of the zones it separates.
    PartitionTwice {
        zone: Id,
        other: Id,
    },
    /// The boreholes give so little that the water around them freezes.
    ColdBoreholes {
        coldest_c: f64,
    },
    /// The floor would get warmer than is comfortable to stand on.
    HotFloor {
        construction: Id,
    },
    /// Next to the heated floor, the zone has a heater that always keeps up and hides how slowly
    /// the floor answers.
    HeatedFloorNeverAlone {
        zone: Id,
    },
    /// A window faces another way than the wall or roof that it sits in.
    WindowFacesElsewhere {
        zone: Id,
        window: usize,
    },
    /// A window uses a shade that has nothing in it.
    EmptyShade {
        shade: Id,
    },
    /// The opening that the shade is made for is larger than the window.
    ShadeForLargerWindow {
        zone: Id,
        window: usize,
    },
    /// The fans speed up while the zone still needs heat, so the air has to be heated.
    BoostWhileHeating {
        zone: Id,
    },
    /// A cooler that is taken not to condense any water, though it is used.
    DryCooling(Place),
    /// Humidity matters, but nobody gives off any moisture indoors.
    NoMoisture,
    /// A thermal bridge without a value adds nothing.
    EmptyBridge {
        zone: Id,
        bridge: usize,
    },
    /// Something that is bought costs nothing.
    NoPrice,
    /// The zone isn't a home, but its people and loads are those of one.
    LivedInLikeAHome {
        zone: Id,
    },
    /// The weather in the library isn't from the place nearest to the municipality.
    WeatherFromElsewhere {
        nearest: &'static str,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Wall,
    Roof,
    Floor,
}

/// Between a low attic and a sports hall.
const ROOM_HEIGHTS_M: std::ops::RangeInclusive<f64> = 2.0..=15.0;
/// Sloping roofs lie below this, and leaning walls above it.
const WALL_FROM_DEG: f64 = 60.0;
const WALL_TO_DEG: f64 = 120.0;
/// Extraction a little above the supply is good practice. Twice as much is a typing mistake.
const MOST_UNEVEN: f64 = 1.5;
/// How much larger an opening can be than the window in it, when both are rounded.
const MOST_ROUNDED: f64 = 1.05;
const TOO_HOT_C: f64 = 45.0;
/// The brine leaves the pumps 3 K colder than it enters them, and ice grows around the pipes.
const COLDEST_BRINE_C: f64 = -4.0;
/// Between a window and the wall around it. A bay window can stand at an angle.
const MOST_TURNED_DEG: f64 = 45.0;
/// Makes the surface of a floor 29 °C in a room at 20 °C, the most where people stay (SS-EN 1264).
const WARMEST_FLOOR_W_M2: f64 = 100.0;

fn side(orientation: Orientation) -> Side {
    if orientation.tilt_deg < WALL_FROM_DEG {
        Side::Roof
    } else if orientation.tilt_deg <= WALL_TO_DEG {
        Side::Wall
    } else {
        Side::Floor
    }
}

fn has(project: &Project, wanted: Side) -> bool {
    let mut parts = project.zones.iter().flat_map(|zone| &zone.parts);
    let mut windows = project.zones.iter().flat_map(|zone| &zone.windows);
    parts.any(|part| match part.exposure {
        Exposure::Outdoor(orientation) => side(orientation) == wanted,
        // A basement wall is entered as ground too.
        Exposure::Ground { .. } => wanted != Side::Roof,
        // An attic, a garage or a crawl space: the project doesn't say which.
        Exposure::Unheated { .. } => true,
        Exposure::Internal | Exposure::Zone { .. } => false,
    }) || windows.any(|window| side(window.orientation) == wanted)
}

/// Two zones can well have several walls in common, but hardly one from each side that is as large
/// and built the same.
fn partitions_entered_twice(project: &Project) -> Vec<Doubt> {
    let between = |zone: &Zone, other: &Zone| -> Vec<(Id, f64)> {
        let parts = zone.parts.iter();
        parts
            .filter(|part| part.exposure == Exposure::Zone { id: other.id })
            .map(|part| (part.construction, part.area_m2))
            .collect()
    };
    let mut doubts = Vec::new();
    for (index, zone) in project.zones.iter().enumerate() {
        for other in &project.zones[index + 1..] {
            let seen_from_other = between(other, zone);
            if between(zone, other)
                .iter()
                .any(|part| seen_from_other.contains(part))
            {
                doubts.push(Doubt::PartitionTwice {
                    zone: zone.id,
                    other: other.id,
                });
            }
        }
    }
    doubts
}

fn heated_layers(project: &Project) -> Vec<Doubt> {
    let heat_w_m2 = |part: &Part| {
        let construction = project.construction(part.construction);
        construction.map_or(0.0, Construction::full_heat_w_m2)
    };
    let is_floor = |part: &Part| match part.exposure {
        Exposure::Ground { .. } => true,
        Exposure::Outdoor(orientation) => side(orientation) == Side::Floor,
        // It isn't known which way these face.
        Exposure::Unheated { .. } | Exposure::Internal | Exposure::Zone { .. } => false,
    };
    let mut doubts = Vec::new();
    for zone in &project.zones {
        let too_hot = |part: &&Part| is_floor(part) && heat_w_m2(part) > WARMEST_FLOOR_W_M2;
        for part in zone.parts.iter().filter(too_hot) {
            let doubt = Doubt::HotFloor {
                construction: part.construction,
            };
            if !doubts.contains(&doubt) {
                doubts.push(doubt);
            }
        }
    }
    for (index, zone) in project.zones.iter().enumerate() {
        let mut parts = project
            .zones
            .iter()
            .enumerate()
            .flat_map(|(owner, other)| other.parts.iter().map(move |part| (owner, part)));
        let has_own = parts.any(|(owner, part)| {
            heat_w_m2(part) > 0.0 && heated_from(project, owner, part) == index
        });
        if zone.max_heating_w.is_none() && has_own {
            doubts.push(Doubt::HeatedFloorNeverAlone { zone: zone.id });
        }
    }
    doubts
}

/// The angle between the directions that two surfaces face.
fn between_deg(a: Orientation, b: Orientation) -> f64 {
    let [(a_tilt, a_turn), (b_tilt, b_turn)] =
        [a, b].map(|o| (o.tilt_deg.to_radians(), o.azimuth_deg.to_radians()));
    let cosine =
        a_tilt.cos() * b_tilt.cos() + a_tilt.sin() * b_tilt.sin() * (a_turn - b_turn).cos();
    cosine.clamp(-1.0, 1.0).acos().to_degrees()
}

fn empty_shades(project: &Project) -> impl Iterator<Item = Doubt> {
    let is_used = |shade: &&Shade| {
        let mut windows = project.zones.iter().flat_map(|zone| &zone.windows);
        windows.any(|window| window.shade == Some(shade.id))
    };
    let empty = project.shades.iter().filter(|shade| shade.is_empty());
    let empty = empty.filter(is_used);
    empty.map(|shade| Doubt::EmptyShade { shade: shade.id })
}

/// An area can be of several windows, but hardly of a part of one. Expects the areas worked out.
fn shades_too_large(project: &Project) -> Vec<Doubt> {
    let mut doubts = Vec::new();
    for zone in &project.zones {
        for (index, window) in zone.windows.iter().enumerate() {
            let shade = window.shade.and_then(|id| project.shade(id));
            let shade = shade.filter(|shade| shade.sticks_out());
            let opening_m2 = shade.map_or(0.0, |s| s.opening_width_m * s.opening_height_m);
            if opening_m2 > window.area_m2 * MOST_ROUNDED {
                doubts.push(Doubt::ShadeForLargerWindow {
                    zone: zone.id,
                    window: index,
                });
            }
        }
    }
    doubts
}

fn windows_and_fans(project: &Project) -> Vec<Doubt> {
    let mut doubts = Vec::new();
    for zone in &project.zones {
        for (index, window) in zone.windows.iter().enumerate() {
            let part = window.sits_in.and_then(|part| zone.parts.get(part));
            if let Some(Exposure::Outdoor(orientation)) = part.map(|part| part.exposure)
                && between_deg(orientation, window.orientation) > MOST_TURNED_DEG
            {
                doubts.push(Doubt::WindowFacesElsewhere {
                    zone: zone.id,
                    window: index,
                });
            }
        }
        let warmest_c = project
            .cases_of(zone)
            .map(|case| case.heat_to_c)
            .fold(f64::NEG_INFINITY, f64::max);
        if zone.boost.is_some_and(|boost| boost.from_c < warmest_c) {
            doubts.push(Doubt::BoostWhileHeating { zone: zone.id });
        }
    }
    doubts
}

/// Cooling and humidifiers whose moisture is left out. Only asked for where the weather file tells
/// how humid it is outdoors, as nothing can be worked out otherwise.
fn forgotten_moisture(project: &Project, results: &Results) -> Vec<Doubt> {
    let zones = || project.zones.iter().zip(&results.simulation.zones);
    let mut hours = zones().flat_map(|(_, hours)| hours);
    if hours.any(|hour| hour.relative_humidity.is_none()) {
        return Vec::new();
    }
    let mut doubts = Vec::new();
    for (zone, hours) in zones() {
        if zone.cooler_surface_c.is_none() && hours.iter().any(|hour| hour.cooling_w > 0.0) {
            doubts.push(Doubt::DryCooling(Place::Zone(zone.id)));
        }
    }
    for unit in &project.air_handling_units {
        let cools = |(zone, hours): (&Zone, &Vec<ZoneHour>)| {
            zone.air_handling_unit == Some(unit.id)
                && hours.iter().any(|hour| hour.coil_cooling_w > 0.0)
        };
        if unit.coil_surface_c.is_none() && zones().any(cools) {
            doubts.push(Doubt::DryCooling(Place::AirHandlingUnit(unit.id)));
        }
    }
    let is_dry = |zone: &Zone| {
        project
            .cases_of(zone)
            .all(|case| case.moisture_g_h_m2 == 0.0)
    };
    if project.needs_humidity() && project.zones.iter().all(is_dry) {
        doubts.push(Doubt::NoMoisture);
    }
    doubts
}

/// What a new row or zone starts with, and nobody has changed.
fn not_filled_in(project: &Project) -> Vec<Doubt> {
    let homes = library::operating_cases().into_iter().take(1);
    let homes: Vec<_> = homes.map(|case| loads(&case)).collect();
    let mut doubts = Vec::new();
    for zone in &project.zones {
        for (index, bridge) in zone.thermal_bridges.iter().enumerate() {
            if bridge.detail.is_none() && bridge.psi_w_mk == 0.0 {
                doubts.push(Doubt::EmptyBridge {
                    zone: zone.id,
                    bridge: index,
                });
            }
        }
        let is_home = matches!(zone.category, Category::SmallHouse | Category::Apartments);
        let mut cases = project.cases_of(zone);
        if !is_home && cases.all(|case| homes.contains(&loads(case))) {
            doubts.push(Doubt::LivedInLikeAHome { zone: zone.id });
        }
    }
    let mut prices = project.prices.iter().flat_map(|prices| &prices.carriers);
    if prices.any(|price| price.energy_kr_kwh == 0.0) {
        doubts.push(Doubt::NoPrice);
    }
    doubts
}

fn loads(case: &OperatingCase) -> [f64; 3] {
    [
        case.people_w_m2,
        case.activity_electricity_w_m2,
        case.hot_water_w_m2,
    ]
}

/// Looks at a project as it was entered: once everything is worked out, it no longer tells which
/// wall a window sits in.
pub fn doubts(entered: &Project, results: &Results) -> Vec<Doubt> {
    let project = &with_all_areas(entered);
    let mut doubts = Vec::new();
    for zone in &project.zones {
        let height_m = zone.air_volume_m3 / zone.floor_area_m2;
        if !ROOM_HEIGHTS_M.contains(&height_m) {
            doubts.push(Doubt::RoomHeight {
                zone: zone.id,
                height_m,
            });
        }
    }
    for wanted in [Side::Wall, Side::Roof, Side::Floor] {
        if !has(project, wanted) {
            doubts.push(Doubt::Without(wanted));
        }
    }
    let is_wall = |orientation| side(orientation) == Side::Wall;
    let zones = || project.zones.iter();
    let wall_m2: f64 = zones()
        .flat_map(|zone| &zone.parts)
        .filter(|part| matches!(part.exposure, Exposure::Outdoor(o) if is_wall(o)))
        .map(|part| part.area_m2)
        .sum();
    let window_m2: f64 = zones()
        .flat_map(|zone| &zone.windows)
        .filter(|window| is_wall(window.orientation))
        .map(|window| window.area_m2)
        .sum();
    if wall_m2 > 0.0 && window_m2 > wall_m2 {
        doubts.push(Doubt::MostlyWindows { window_m2, wall_m2 });
    }
    let supply_l_s: f64 = zones().map(|zone| zone.supply_air_l_s).sum();
    let exhaust_l_s: f64 = zones().map(|zone| zone.exhaust_air_l_s).sum();
    let (less, more) = (supply_l_s.min(exhaust_l_s), supply_l_s.max(exhaust_l_s));
    // With only one of them, the building has exhaust or supply ventilation.
    if less > 0.0 && more > MOST_UNEVEN * less {
        doubts.push(Doubt::UnevenAir {
            supply_l_s,
            exhaust_l_s,
        });
    }
    doubts.extend(partitions_entered_twice(project));
    doubts.extend(shades_too_large(project));
    doubts.extend(empty_shades(project));
    doubts.extend(windows_and_fans(entered));
    doubts.extend(not_filled_in(entered));
    for (zone, hours) in project.zones.iter().zip(&results.simulation.zones) {
        let warmest_c = hours
            .iter()
            .map(|hour| hour.operative_c)
            .fold(f64::NEG_INFINITY, f64::max);
        if warmest_c > TOO_HOT_C {
            doubts.push(Doubt::TooHot {
                zone: zone.id,
                warmest_c,
            });
        }
    }
    let coldest_c = results.coldest_brine_c();
    doubts.extend(
        coldest_c
            .filter(|coldest_c| *coldest_c < COLDEST_BRINE_C)
            .map(|coldest_c| Doubt::ColdBoreholes { coldest_c }),
    );
    doubts.extend(heated_layers(project));
    doubts.extend(forgotten_moisture(project, results));
    if let ClimateChoice::Library(id) = &project.site.climate
        && let Some(nearest) = LibraryPlace::nearest_to(&project.site.municipality)
        && nearest.id != id
    {
        doubts.push(Doubt::WeatherFromElsewhere {
            nearest: nearest.name,
        });
    }
    doubts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::climate::Climate;
    use crate::library::example_house;
    use crate::model::{EnergyCarrier, Price, Prices};
    use crate::results::calculate;

    fn doubts_after(change: impl FnOnce(&mut Project)) -> Vec<Doubt> {
        let mut project = example_house();
        change(&mut project);
        let climate = Climate::from_library("goteborg").unwrap();
        let results = calculate(&project, &climate).unwrap();
        doubts(&project, &results)
    }

    #[test]
    fn an_ordinary_house_raises_no_doubts() {
        assert_eq!(doubts_after(|_| {}), []);
        // Exhaust ventilation takes out air and blows none in.
        assert_eq!(doubts_after(|p| p.zones[0].supply_air_l_s = 0.0), []);
    }

    #[test]
    fn cooling_whose_condensation_is_left_out_is_pointed_out() {
        let cooled = |p: &mut Project| {
            p.operating_cases[0].cool_to_c = Some(23.0);
            p.plant.cooling = Some(crate::model::CoolingSource::DistrictCooling);
        };
        assert_eq!(doubts_after(cooled), [Doubt::DryCooling(Place::Zone(1))]);
        let with_coil = |p: &mut Project| {
            cooled(p);
            p.zones[0].cooler_surface_c = Some(12.0);
            p.air_handling_units[0].cool_supply_to_c = Some(17.0);
            p.operating_cases[0].moisture_g_h_m2 = 3.0;
        };
        assert_eq!(
            doubts_after(with_coil),
            [Doubt::DryCooling(Place::AirHandlingUnit(1))]
        );
        // Everything told, except that people give off moisture.
        assert_eq!(
            doubts_after(|p| {
                with_coil(p);
                p.air_handling_units[0].coil_surface_c = Some(10.0);
                p.operating_cases[0].moisture_g_h_m2 = 0.0;
            }),
            [Doubt::NoMoisture]
        );
    }

    #[test]
    fn typing_mistakes_are_pointed_out() {
        // A comma that was left out: 3900 m³ instead of 390.
        let height = doubts_after(|p| p.zones[0].air_volume_m3 *= 10.0);
        assert!(matches!(height[..], [Doubt::RoomHeight { zone: 1, .. }]));
        let air = doubts_after(|p| p.zones[0].exhaust_air_l_s *= 10.0);
        assert!(matches!(air[..], [Doubt::UnevenAir { .. }]));
        let windows = doubts_after(|p| {
            for window in &mut p.zones[0].windows {
                window.area_m2 *= 10.0;
            }
        });
        assert!(matches!(windows[0], Doubt::MostlyWindows { .. }));
    }

    #[test]
    fn a_thermal_bridge_that_adds_nothing_is_pointed_out() {
        let empty = |bridge| Doubt::EmptyBridge { zone: 1, bridge };
        let without_value = doubts_after(|p| p.zones[0].thermal_bridges[0].psi_w_mk = 0.0);
        assert_eq!(without_value, [empty(0)]);
    }

    #[test]
    fn a_price_of_nothing_is_pointed_out() {
        let price = |energy_kr_kwh| Price {
            carrier: EnergyCarrier::Electricity,
            energy_kr_kwh,
            power_kr_kw_month: 50.0,
            fixed_kr_year: 0.0,
        };
        let with = |price| {
            doubts_after(move |p| {
                p.prices = Some(Prices {
                    carriers: vec![price],
                    ..Prices::default()
                });
            })
        };
        assert_eq!(with(price(0.0)), [Doubt::NoPrice]);
        assert_eq!(with(price(1.5)), []);
    }

    #[test]
    fn an_office_that_is_lived_in_like_a_home_is_pointed_out() {
        let office = |p: &mut Project| p.zones[0].category = Category::Office;
        let lived_in = Doubt::LivedInLikeAHome { zone: 1 };
        assert_eq!(doubts_after(office), std::slice::from_ref(&lived_in));
        assert_eq!(
            doubts_after(|p| p.zones[0].category = Category::Apartments),
            []
        );
        let other_case = doubts_after(|p| {
            office(p);
            p.zones[0].operating_case = 3;
        });
        assert!(!other_case.contains(&lived_in));
    }

    #[test]
    fn a_window_that_faces_another_way_than_its_wall_is_pointed_out() {
        let turned = |azimuth_deg: f64, tilt_deg: f64| {
            doubts_after(|p| {
                let zone = &mut p.zones[0];
                let facade = Orientation {
                    tilt_deg: 90.0,
                    azimuth_deg: 10.0,
                };
                let mut wall = zone.parts[0].clone();
                wall.exposure = Exposure::Outdoor(facade);
                wall.area_m2 = 100.0;
                zone.parts.push(wall);
                zone.windows[1].sits_in = Some(zone.parts.len() - 1);
                zone.windows[1].orientation = Orientation {
                    tilt_deg,
                    azimuth_deg,
                };
            })
        };
        let doubt = Doubt::WindowFacesElsewhere { zone: 1, window: 1 };
        // A few degrees across north are nothing.
        assert!(!turned(350.0, 90.0).contains(&doubt));
        assert!(turned(100.0, 90.0).contains(&doubt));
        assert!(turned(10.0, 30.0).contains(&doubt));
    }

    #[test]
    fn a_shade_for_a_larger_window_is_pointed_out() {
        let shaded = |width_m: f64, sticks_out: bool| {
            doubts_after(|p| {
                let overhang = crate::model::Overhang {
                    depth_m: 0.5,
                    distance_m: 0.2,
                    past_sides_m: 1.0,
                };
                p.shades.push(Shade {
                    id: 1,
                    opening_width_m: width_m,
                    opening_height_m: 1.0,
                    overhang: sticks_out.then_some(overhang),
                    obstacles: vec![crate::model::Obstacle {
                        to_deg: 90.0,
                        height_deg: 5.0,
                        ..Default::default()
                    }],
                    ..Shade::default()
                });
                p.zones[0].windows[1].area_m2 = 2.0;
                p.zones[0].windows[1].shade = Some(1);
            })
        };
        let doubt = Doubt::ShadeForLargerWindow { zone: 1, window: 1 };
        // One of two windows, the whole window, and more than there is.
        assert_eq!(shaded(1.0, true), []);
        assert_eq!(shaded(2.08, true), []);
        assert_eq!(shaded(2.2, true), [doubt]);
        // Then the size of the opening isn't used.
        assert_eq!(shaded(2.2, false), []);
    }

    #[test]
    fn a_shade_in_use_that_shades_nothing_is_pointed_out() {
        let with = |used: Option<Id>, obstacles: Vec<crate::model::Obstacle>| {
            doubts_after(|p| {
                p.shades.push(Shade {
                    id: 1,
                    obstacles,
                    ..Shade::default()
                });
                p.zones[0].windows[0].shade = used;
            })
        };
        assert_eq!(with(None, Vec::new()), []);
        assert_eq!(with(Some(1), Vec::new()), [Doubt::EmptyShade { shade: 1 }]);
        let hill = crate::model::Obstacle {
            to_deg: 90.0,
            height_deg: 10.0,
            ..Default::default()
        };
        assert_eq!(with(Some(1), vec![hill]), []);
    }

    #[test]
    fn fans_that_speed_up_in_a_zone_that_needs_heat_are_pointed_out() {
        let boosted_from = |from_c: f64| {
            doubts_after(|p| {
                p.zones[0].boost = Some(crate::model::Boost {
                    largest_share: 2.0,
                    from_c,
                    to_c: 26.0,
                });
            })
        };
        assert_eq!(boosted_from(21.0), []);
        assert_eq!(boosted_from(20.0), [Doubt::BoostWhileHeating { zone: 1 }]);
    }

    #[test]
    fn a_forgotten_side_of_the_building_is_pointed_out() {
        let without = |wanted: Side| {
            doubts_after(|p| {
                p.zones[0].parts.retain(|part| match part.exposure {
                    Exposure::Outdoor(orientation) => side(orientation) != wanted,
                    Exposure::Ground { .. } => wanted != Side::Floor,
                    _ => true,
                });
            })
        };
        assert!(without(Side::Roof).contains(&Doubt::Without(Side::Roof)));
        assert!(without(Side::Floor).contains(&Doubt::Without(Side::Floor)));
    }

    #[test]
    fn weather_from_another_town_is_pointed_out() {
        let doubts = doubts_after(|p| p.site.municipality = "Västerås".to_owned());
        assert_eq!(
            doubts,
            [Doubt::WeatherFromElsewhere {
                nearest: "Västerås"
            }]
        );
    }
}
