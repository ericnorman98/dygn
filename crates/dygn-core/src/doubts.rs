//! What looks like a mistake in a project that can still be calculated. The figures stand, but the
//! engineer should look twice.

use crate::climate::LibraryPlace;
use crate::model::{ClimateChoice, Exposure, Id, Project};
use crate::results::Results;
use crate::solar::Orientation;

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
const TOO_HOT_C: f64 = 45.0;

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
        Exposure::Internal => false,
    }) || windows.any(|window| side(window.orientation) == wanted)
}

pub fn doubts(project: &Project, results: &Results) -> Vec<Doubt> {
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
