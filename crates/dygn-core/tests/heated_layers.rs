//! Pipes and cables cast in floors, walls and ceilings: what they lose, and how slowly they answer.

#![allow(
    clippy::unwrap_used,
    reason = "a failing helper points at the test that called it"
)]

use dygn_core::climate::{Climate, Weather};
use dygn_core::compliance::{Envelope, Level, check};
use dygn_core::doubts::{Doubt, doubts};
use dygn_core::library::example_house;
use dygn_core::model::{Boiler, Category, Construction, EnergyCarrier, Exposure, Part, Project};
use dygn_core::results::{Results, calculate};
use dygn_core::simulate::ZoneHour;
use dygn_core::validate::{Place, Problem, validate};

fn climate() -> Climate {
    Climate::from_library("goteborg").unwrap()
}

/// Weather that stays the same all year, without wind and sun.
fn steady(temperature_c: f64) -> Climate {
    let mut climate = climate();
    climate.hours.fill(Weather {
        temperature_c,
        wind_speed_m_s: 0.0,
        wind_direction_deg: 0.0,
        global_horizontal_w_m2: 0.0,
        direct_normal_w_m2: 0.0,
        relative_humidity: None,
    });
    climate
}

fn ground_part(project: &Project) -> &Part {
    let mut parts = project.zones[0].parts.iter();
    parts
        .find(|part| matches!(part.exposure, Exposure::Ground { .. }))
        .unwrap()
}

fn floor(project: &mut Project) -> &mut Construction {
    let id = ground_part(project).construction;
    let mut constructions = project.constructions.iter_mut();
    constructions.find(|c| c.id == id).unwrap()
}

/// The place of the concrete among the layers of the ground floor.
fn slab_layer(floor: &Construction) -> usize {
    let mut layers = floor.layers.iter();
    layers
        .position(|l| l.material.density_kg_m3 > 2000.0)
        .unwrap()
}

/// The example house with pipes in its ground floor and nothing else that heats the rooms.
fn with_heated_floor(full_w_m2: f64) -> Project {
    let mut project = example_house();
    project.zones[0].max_heating_w = Some(0.0);
    let floor = floor(&mut project);
    let layer = slab_layer(floor);
    floor.layers[layer].heated_w_m2 = Some(full_w_m2);
    project
}

fn zone(results: &Results) -> &[ZoneHour] {
    &results.simulation.zones[0]
}

fn assert_balanced(results: &Results) {
    for balance in results.months.iter().chain([&results.year]) {
        let difference = balance.supplied() - balance.emitted();
        assert!(difference.abs() < 1e-3 * balance.emitted(), "{balance:?}");
    }
}

#[test]
fn a_heated_floor_loses_its_share_to_the_ground() {
    // Without internal gains, which would warm the surface of the floor as well.
    let without_gains = |mut project: Project| {
        project.plant.circulation_loss_w = 0.0;
        for case in &mut project.operating_cases {
            case.people_w_m2 = 0.0;
            case.activity_electricity_w_m2 = 0.0;
            case.building_electricity_w_m2 = 0.0;
        }
        project
    };
    let radiators = calculate(&without_gains(example_house()), &steady(-5.0)).unwrap();
    let mut project = without_gains(with_heated_floor(60.0));
    let results = calculate(&project, &steady(-5.0)).unwrap();
    assert_balanced(&results);
    let (hour, other) = (zone(&results)[8000], zone(&radiators)[8000]);
    assert!((hour.indoor_c - other.indoor_c).abs() < 1e-6);
    assert_eq!((hour.heating_w, other.layer_heating_w), (0.0, 0.0));

    // From the middle of the heated layer, the heat divides itself by the resistances.
    let part = ground_part(&project).clone();
    let u_w_m2k = Envelope::part_u_w_m2k(&project, &part).unwrap();
    let floor = floor(&mut project);
    let whole_m2k_w = 1.0 / (u_w_m2k - floor.extra_u_w_m2k);
    let layer = slab_layer(floor);
    let above = floor.layers[layer + 1..].iter();
    let above_m2k_w: f64 = above.map(|l| l.slab().resistance_m2k_w()).sum();
    let half_m2k_w = floor.layers[layer].slab().resistance_m2k_w() / 2.0;
    let lost_share = (0.17 + above_m2k_w + half_m2k_w) / whole_m2k_w;
    assert!(lost_share > 0.03, "{lost_share}");

    // Both floors also lose heat because the room is warmer than the ground. A floor feels the air
    // through its surface resistance of 0.17 m²K/W, less what is radiation, 5.13 W/m²K.
    let expected_w = |hour: &ZoneHour| {
        let radiant_c = 2.0 * hour.operative_c - hour.indoor_c;
        let air_share = 1.0 - 5.13 * 0.17;
        let felt_c = air_share * hour.indoor_c + (1.0 - air_share) * radiant_c;
        u_w_m2k * part.area_m2 * (felt_c + 5.0) + lost_share * hour.layer_heating_w
    };
    for hour in [hour, other] {
        let expected_w = expected_w(&hour);
        assert!(
            (hour.ground_w - expected_w).abs() < 1e-3,
            "{} {expected_w}",
            hour.ground_w
        );
    }
    assert!(hour.layer_heating_w * (1.0 - lost_share) > other.heating_w);
}

#[test]
fn a_heated_floor_answers_slowly() {
    let radiators = calculate(&example_house(), &climate()).unwrap();
    let results = calculate(&with_heated_floor(60.0), &climate()).unwrap();
    assert_balanced(&results);
    let full_w = 60.0 * ground_part(&example_house()).area_m2;
    let hours = zone(&results);
    assert!(
        hours
            .iter()
            .all(|h| (0.0..=full_w * 1.001).contains(&h.layer_heating_w))
    );
    assert_eq!(radiators.simulation.unmet_hours[0].heating, 0);
    assert!(results.simulation.unmet_hours[0].heating > 0);
    // Heat that is still in the floor when the sun comes out makes the rooms warmer than needed.
    let warmed = |hours: &[ZoneHour]| hours.iter().map(|h| h.indoor_c).sum::<f64>();
    let winter = 0..90 * 24;
    assert!(warmed(&hours[winter.clone()]) > warmed(&zone(&radiators)[winter]));
    assert!(results.year.space_heating > radiators.year.space_heating);
}

#[test]
fn the_heater_of_the_zone_covers_what_the_floor_does_not_reach() {
    let mut project = with_heated_floor(5.0);
    project.zones[0].max_heating_w = None;
    let results = calculate(&project, &climate()).unwrap();
    assert_balanced(&results);
    assert_eq!(results.simulation.unmet_hours[0].heating, 0);
    let hours = zone(&results);
    let full_w = 5.0 * ground_part(&project).area_m2;
    let both = hours.iter().filter(|h| h.heating_w > 1.0);
    assert!(both.clone().count() > 100);
    // The heater only helps once the floor is fully on.
    assert!(both.clone().all(|h| h.layer_heating_w > 0.999 * full_w));
}

/// Two storeys with a floor between them, heated right under its surface and entered in the zone
/// above, and nothing else that heats them.
fn with_heated_storey_floor() -> Project {
    let mut project = example_house();
    let mut below = project.zones[0].clone();
    below.id = 2;
    let mut above = below.clone();
    above.id = 1;
    above.max_heating_w = Some(0.0);
    below.max_heating_w = Some(0.0);
    let mut between = project.constructions[0].clone();
    between.id = 77;
    let layer = between.layers.len() - 1;
    between.layers[layer].heated_w_m2 = Some(40.0);
    project.constructions.push(between);
    above.parts.push(Part {
        name: "Bjälklag".to_owned(),
        construction: 77,
        area_m2: 80.0,
        exposure: Exposure::Zone { id: 2 },
        height_m: 2.5,
    });
    project.zones = vec![above, below];
    project
}

/// The same building, with the floor entered in the zone below.
fn entered_below(project: &Project) -> Project {
    let mut turned = project.clone();
    let mut part = turned.zones[0].parts.pop().unwrap();
    part.exposure = Exposure::Zone { id: 1 };
    turned.zones[1].parts.push(part);
    turned.constructions.last_mut().unwrap().layers.reverse();
    turned
}

#[test]
fn a_heated_floor_between_two_zones_also_warms_the_one_below() {
    let mut project = with_heated_storey_floor();
    let results = calculate(&project, &steady(-5.0)).unwrap();
    assert_balanced(&results);
    let [above, below] = [0, 1].map(|zone| results.simulation.zones[zone][8000]);
    let full_w = 40.0 * 80.0;
    assert!((0.5 * full_w..full_w).contains(&above.layer_heating_w));
    assert!((above.indoor_c - 21.0).abs() < 1e-6);
    assert_eq!(below.layer_heating_w, 0.0);
    assert!((above.to_zones_w + below.to_zones_w).abs() < 1e-6);
    assert!(above.to_zones_w > 0.0);
    assert!(above.indoor_c > below.indoor_c + 3.0);
    // Without the heat from above, the zone below would only have its gains.
    let layers = &mut project.constructions.last_mut().unwrap().layers;
    layers.last_mut().unwrap().heated_w_m2 = None;
    let cold = calculate(&project, &steady(-5.0)).unwrap();
    assert!(below.indoor_c > cold.simulation.zones[1][8000].indoor_c + 0.5);
}

#[test]
fn the_zone_that_gets_most_of_the_heat_controls_a_floor_wherever_it_is_entered() {
    let mut project = with_heated_storey_floor();
    let turned = entered_below(&project);
    let climate = climate();
    let [above, below] = [&project, &turned].map(|p| calculate(p, &climate).unwrap());
    for zone in [0, 1] {
        let hours = above.simulation.zones[zone].iter();
        for (one, other) in hours.zip(&below.simulation.zones[zone]) {
            assert!((one.indoor_c - other.indoor_c).abs() < 1e-5);
            assert!((one.layer_heating_w - other.layer_heating_w).abs() < 1e-2);
        }
    }
    assert_balanced(&below);

    // A heater in the zone above hides how the floor answers, also when it is entered below.
    let mut with_heater = turned.clone();
    with_heater.zones[0].max_heating_w = None;
    let results = calculate(&with_heater, &climate).unwrap();
    let hidden = Doubt::HeatedFloorNeverAlone { zone: 1 };
    assert!(doubts(&with_heater, &results).contains(&hidden));
    let mut with_heater = turned.clone();
    with_heater.zones[1].max_heating_w = None;
    let results = calculate(&with_heater, &climate).unwrap();
    assert!(
        !doubts(&with_heater, &results)
            .iter()
            .any(|doubt| matches!(doubt, Doubt::HeatedFloorNeverAlone { .. }))
    );

    // What goes down to a store that isn't counted is lost to the rest.
    let power = |project: &Project| {
        let rules = check(project, &climate, Level::NewNearlyZeroEnergy).unwrap();
        rules.electric_power.value
    };
    project.zones[1].category = Category::NotCounted;
    let heated = power(&project);
    let same = power(&entered_below(&project));
    assert!((heated - same).abs() < 1e-9, "{heated} {same}");
    let layers = &mut project.constructions.last_mut().unwrap().layers;
    layers.last_mut().unwrap().heated_w_m2 = None;
    let radiators = power(&project);
    assert!(heated > radiators + 1e-3, "{heated} {radiators}");
}

#[test]
fn what_the_floor_loses_counts_in_the_electric_power() {
    let electric = |mut project: Project| {
        project.plant.heat_pumps.clear();
        project.plant.boiler = Boiler {
            carrier: EnergyCarrier::Electricity,
            efficiency: 1.0,
        };
        let rules = check(&project, &climate(), Level::NewNearlyZeroEnergy).unwrap();
        (rules.electric_power.value, rules.mean_u.value)
    };
    let (radiators_w_m2, u) = electric(example_house());
    let (floor_w_m2, same_u) = electric(with_heated_floor(60.0));
    assert_eq!(u, same_u);
    let more = floor_w_m2 / radiators_w_m2 - 1.0;
    assert!((0.02..0.15).contains(&more), "{more}");
    // A floor that hardly gives anything hardly loses anything either.
    let (little_w_m2, _) = electric(with_heated_floor(2.0));
    assert!((radiators_w_m2..floor_w_m2).contains(&little_w_m2));
}

#[test]
fn an_impossible_power_is_found_in_its_layer() {
    let found = validate(&with_heated_floor(0.0));
    assert_eq!(found.len(), 1);
    assert!(matches!(found[0].place, Place::Construction(_)));
    assert!(found[0].row.is_some());
    assert!(matches!(
        found[0].problem,
        Problem::OutOfRange {
            field: "heated",
            ..
        }
    ));
    assert!(validate(&with_heated_floor(500.0)).is_empty());
}

#[test]
fn a_hot_floor_and_a_heater_that_hides_it_are_pointed_out() {
    let doubts_of = |project: &Project| {
        let results = calculate(project, &climate()).unwrap();
        doubts(project, &results)
    };
    let mut project = with_heated_floor(100.0);
    assert_eq!(doubts_of(&project), []);
    project.zones[0].max_heating_w = None;
    assert_eq!(
        doubts_of(&project),
        [Doubt::HeatedFloorNeverAlone { zone: 1 }]
    );
    let mut project = with_heated_floor(101.0);
    let construction = floor(&mut project).id;
    assert_eq!(doubts_of(&project), [Doubt::HotFloor { construction }]);
}
