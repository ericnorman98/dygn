//! Compares the engine with the programs behind ANSI/ASHRAE Standard 140-2020 (BESTEST), section
//! 5.2: a one-room building in Denver, light (600 series) and heavy (900 series).
//!
//! The ranges are the lowest and highest yearly load among the six reference programs, in tables
//! B8-1 and B8-2 of the standard. A result outside them needs an explanation.

#![allow(
    clippy::unwrap_used,
    reason = "a failing helper points at the test that called it"
)]

use dygn_core::climate::Climate;
use dygn_core::library::example_house;
use dygn_core::model::{
    Construction, Exposure, Layer, Material, Overhang, Part, Project, Shade, SideScreen, Window,
    WindowType,
};
use dygn_core::results::calculate;
use dygn_core::solar::Orientation;

const WEATHER: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/data/denver_725650_tmy3.epw"
);
const FLOOR_M2: f64 = 48.0;
const VOLUME_M3: f64 = 129.6;
/// 0.5 air changes an hour, corrected for the thin air at 1650 m.
const AIR_CHANGES_PER_H: f64 = 0.414;
const INTERNAL_GAINS_W: f64 = 200.0;

fn weather() -> String {
    std::fs::read_to_string(WEATHER)
        .unwrap_or_else(|error| panic!("run tools/fetch-test-weather.sh first: {error}"))
}

fn construction(id: u32, layers: &[(f64, f64, f64, f64)]) -> Construction {
    let layers = layers
        .iter()
        .map(
            |(thickness_m, conductivity_w_mk, density_kg_m3, specific_heat_j_kgk)| Layer {
                heated_w_m2: None,
                thickness_m: *thickness_m,
                material: Material {
                    name: String::new(),
                    conductivity_w_mk: *conductivity_w_mk,
                    density_kg_m3: *density_kg_m3,
                    specific_heat_j_kgk: *specific_heat_j_kgk,
                },
            },
        )
        .collect();
    Construction {
        id,
        name: String::new(),
        layers,
        extra_u_w_m2k: 0.0,
        solar_absorptance: 0.6,
        leakage_50pa_l_sm2: 0.0,
    }
}

fn room(heavy: bool, windows_deg: [f64; 2]) -> Project {
    let siding = (0.009, 0.14, 530.0, 900.0);
    let (wall, floor) = if heavy {
        (
            vec![
                siding,
                (0.0615, 0.04, 10.0, 1400.0),
                (0.1, 0.51, 1400.0, 1000.0),
            ],
            vec![(1.007, 0.04, 0.0, 0.0), (0.08, 1.13, 1400.0, 1000.0)],
        )
    } else {
        (
            vec![
                siding,
                (0.066, 0.04, 12.0, 840.0),
                (0.012, 0.16, 950.0, 840.0),
            ],
            vec![(1.003, 0.04, 0.0, 0.0), (0.025, 0.14, 650.0, 1200.0)],
        )
    };
    let roof = [
        (0.019, 0.14, 530.0, 900.0),
        (0.1118, 0.04, 12.0, 840.0),
        (0.01, 0.16, 950.0, 840.0),
    ];

    let mut project = example_house();
    project.constructions = vec![
        construction(1, &wall),
        construction(2, &roof),
        construction(3, &floor),
    ];
    project.window_types = vec![WindowType {
        id: 1,
        name: String::new(),
        u_w_m2k: 2.1,
        solar_factor: 0.769,
        glazed_share: 1.0,
        shading: None,
        leakage_50pa_l_sm2: 0.0,
    }];
    let part = |construction, area_m2, exposure| Part {
        name: String::new(),
        construction,
        area_m2,
        exposure,
        height_m: 1.35,
    };
    let zone = &mut project.zones[0];
    zone.windows = windows_deg
        .map(|azimuth_deg| Window {
            name: String::new(),
            window_type: 1,
            area_m2: 6.0,
            orientation: Orientation {
                azimuth_deg,
                tilt_deg: 90.0,
            },
            height_m: 1.35,
            horizon_deg: 0.0,
            shade: None,
            sits_in: None,
        })
        .to_vec();
    zone.parts = [(0.0, 21.6), (90.0, 16.2), (180.0, 21.6), (270.0, 16.2)]
        .map(|(azimuth_deg, gross_m2)| {
            let glass = zone
                .windows
                .iter()
                .filter(|w| w.orientation.azimuth_deg == azimuth_deg);
            let net_m2 = gross_m2 - glass.map(|w| w.area_m2).sum::<f64>();
            part(
                1,
                net_m2,
                Exposure::Outdoor(Orientation {
                    azimuth_deg,
                    tilt_deg: 90.0,
                }),
            )
        })
        .to_vec();
    let up = Orientation {
        azimuth_deg: 180.0,
        tilt_deg: 0.0,
    };
    zone.parts.push(part(2, FLOOR_M2, Exposure::Outdoor(up)));
    zone.parts
        .push(part(3, FLOOR_M2, Exposure::Unheated { reduction: 1.0 }));
    zone.thermal_bridges.clear();
    zone.floor_area_m2 = FLOOR_M2;
    zone.air_volume_m3 = VOLUME_M3;
    zone.air_handling_unit = None;
    zone.supply_air_l_s = 0.0;
    zone.exhaust_air_l_s = AIR_CHANGES_PER_H * VOLUME_M3 / 3.6;
    project.plant.circulation_loss_w = 0.0;
    // An unlimited cooling service. Only the room loads enter the comparison.
    project.plant.cooling = Some(dygn_core::model::CoolingSource::DistrictCooling);
    let case = &mut project.operating_cases[0];
    case.heat_to_c = 20.0;
    case.cool_to_c = Some(27.0);
    case.air_out_above_c = None;
    case.activity_electricity_w_m2 = 0.0;
    case.people_w_m2 = INTERNAL_GAINS_W / FLOOR_M2;
    project
}

/// A roof 1 m deep, 0.5 m above windows of 3 by 2 m, and in some cases a screen as deep at each
/// side of them. The roof reaches `past_sides_m` past each window.
fn shaded(mut project: Project, past_sides_m: [f64; 2], screen: Option<SideScreen>) -> Project {
    for (window, (id, past_sides_m)) in
        (project.zones[0].windows.iter_mut()).zip((1..).zip(past_sides_m))
    {
        window.shade = Some(id);
        project.shades.push(Shade {
            id,
            opening_width_m: 3.0,
            opening_height_m: 2.0,
            overhang: Some(Overhang {
                depth_m: 1.0,
                distance_m: 0.5,
                past_sides_m,
            }),
            left: screen,
            right: screen,
            ..Shade::default()
        });
    }
    project
}

/// The roof covers the whole wall of 8 m, with the windows 0.5 m from its ends and 1 m apart. So it
/// reaches 0.5 m past one side of each window and 4.5 m past the other. The two mirror each other,
/// and only the side that the light comes from matters, so one window can have the short side twice
/// and the other the long one.
fn with_overhang(heavy: bool) -> Project {
    shaded(room(heavy, [180.0; 2]), [0.5, 4.5], None)
}

fn with_overhang_and_screens(heavy: bool) -> Project {
    let screen = SideScreen {
        depth_m: 1.0,
        distance_m: 0.0,
    };
    shaded(room(heavy, [90.0, 270.0]), [0.0; 2], Some(screen))
}

/// Yearly heating and cooling in MWh.
fn loads(project: &Project) -> (f64, f64) {
    let climate = Climate::from_epw(&weather()).unwrap();
    let year = calculate(project, &climate).unwrap().year;
    (year.space_heating / 1000.0, year.cooling / 1000.0)
}

/// The lowest and the highest.
type Range = (f64, f64);

fn assert_within(case: &str, project: &Project, heating: Range, cooling: Range) {
    let result = loads(project);
    let within = |value: f64, (low, high): Range| (low..=high).contains(&value);
    assert!(
        within(result.0, heating) && within(result.1, cooling),
        "case {case}: heating {:.3} {heating:?}, cooling {:.3} {cooling:?}",
        result.0,
        result.1
    );
}

/// The cooling misses the range by a known share of its nearest end. The test tells when that
/// changes, for better or worse. The test of each case has the reason.
fn assert_outside(case: &str, project: &Project, heating: Range, cooling: Range, share: f64) {
    let result = loads(project);
    let nearest = if share < 0.0 { cooling.0 } else { cooling.1 };
    let missed = result.1 / nearest - 1.0;
    assert!(
        (heating.0..=heating.1).contains(&result.0) && (missed - share).abs() < 0.002,
        "case {case}: heating {:.3} {heating:?}, cooling {:.3} {cooling:?}, {missed:.4} outside",
        result.0,
        result.1
    );
}

#[test]
fn case_600_light_with_south_windows() {
    assert_within(
        "600",
        &room(false, [180.0; 2]),
        (3.993, 4.504),
        (5.432, 6.162),
    );
}

#[test]
fn case_620_light_with_east_and_west_windows() {
    assert_within(
        "620",
        &room(false, [90.0, 270.0]),
        (4.094, 4.719),
        (3.841, 4.404),
    );
}

/// The engine spreads the sun over every surface, while most of it lands on the heavy floor in the
/// reference.
#[test]
fn case_900_heavy_with_south_windows_cools_3_percent_above_the_range() {
    let project = room(true, [180.0; 2]);
    assert_outside("900", &project, (1.379, 1.814), (2.267, 2.714), 0.034);
}

#[test]
fn case_920_heavy_with_east_and_west_windows() {
    assert_within(
        "920",
        &room(true, [90.0, 270.0]),
        (2.956, 3.607),
        (2.549, 3.128),
    );
}

/// What the shading alone does to the loads, against the lowest and highest change among the same
/// programs. That leaves out what each of them differs by already without shading.
fn assert_change(case: &str, without: &Project, with: &Project, more: Range, less: Range) {
    let (before, after) = (loads(without), loads(with));
    let (heating, cooling) = (after.0 - before.0, before.1 - after.1);
    assert!(
        (more.0..=more.1).contains(&heating) && (less.0..=less.1).contains(&cooling),
        "case {case}: {heating:.3} more heating {more:?}, {cooling:.3} less cooling {less:?}"
    );
}

/// The engine cools light buildings a little less than most of the programs, also without shading.
#[test]
fn case_610_light_with_an_overhang_cools_2_percent_below_the_range() {
    let (without, with) = (room(false, [180.0; 2]), with_overhang(false));
    assert_change("610", &without, &with, (0.051, 0.165), (1.259, 1.929));
    assert_outside("610", &with, (4.066, 4.592), (4.117, 4.382), -0.021);
}

/// For the same reason as case 610.
#[test]
fn case_630_light_with_overhangs_and_screens_cools_1_percent_below_the_range() {
    let without = room(false, [90.0, 270.0]);
    let with = with_overhang_and_screens(false);
    assert_change("630", &without, &with, (0.262, 0.553), (1.059, 1.651));
    assert_outside("630", &with, (4.356, 5.139), (2.573, 3.074), -0.012);
}

/// For the same reason as case 900. The range is lower here, so the same miss is a larger share.
#[test]
fn case_910_heavy_with_an_overhang_cools_7_percent_above_the_range() {
    let (without, with) = (room(true, [180.0; 2]), with_overhang(true));
    assert_change("910", &without, &with, (0.269, 0.482), (0.893, 1.230));
    assert_outside("910", &with, (1.648, 2.163), (1.191, 1.490), 0.072);
}

#[test]
fn case_930_heavy_with_overhangs_and_screens_to_the_east_and_west() {
    let without = room(true, [90.0, 270.0]);
    let with = with_overhang_and_screens(true);
    assert_change("930", &without, &with, (0.568, 0.978), (0.714, 1.160));
    assert_within("930", &with, (3.524, 4.384), (1.654, 2.161));
}
