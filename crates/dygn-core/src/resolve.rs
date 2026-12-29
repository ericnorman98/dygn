//! Fills in what a project leaves to be worked out: areas from measurements, and thermal bridges
//! from how details are built.

use crate::details::outcome;
use crate::model::{Measured, Project, Zone};
use crate::simulate::SimulationError;
use crate::validate;

/// Areas that differ by less are the same.
const SAME_M2: f64 = 1e-6;

/// The zone with the areas that follow from its measurements, and with the windows taken away
/// from the parts they sit in. Nothing is left to work out in it.
pub fn with_areas(zone: &Zone) -> Zone {
    let mut zone = zone.clone();
    let measures = std::mem::take(&mut zone.measures);
    let measured_m2 = |what: Measured| {
        let mut areas = measures.iter().filter(|m| m.of == what).peekable();
        areas.peek()?;
        Some(areas.map(|m| m.area_m2()).sum::<f64>())
    };
    if let Some(area_m2) = measured_m2(Measured::Floor) {
        zone.floor_area_m2 = area_m2;
    }
    for (index, part) in zone.parts.iter_mut().enumerate() {
        if let Some(area_m2) = measured_m2(Measured::Part(index)) {
            part.area_m2 = area_m2;
        }
    }
    for (index, window) in zone.windows.iter_mut().enumerate() {
        if let Some(area_m2) = measured_m2(Measured::Window(index)) {
            window.area_m2 = area_m2;
        }
        let part = window.sits_in.take();
        if let Some(part) = part.and_then(|part| zone.parts.get_mut(part)) {
            part.area_m2 -= window.area_m2;
            // A wall that is all glass must not end up a hair below nothing.
            if part.area_m2.abs() < SAME_M2 {
                part.area_m2 = 0.0;
            }
        }
    }
    zone
}

pub(crate) fn with_all_areas(project: &Project) -> Project {
    Project {
        zones: project.zones.iter().map(with_areas).collect(),
        ..project.clone()
    }
}

/// The project with everything worked out. Fails rather than calculate with a thermal bridge that
/// isn't known.
pub fn resolved(project: &Project) -> Result<Project, SimulationError> {
    validate::project(project)?;
    let mut resolved = with_all_areas(project);
    let zones = resolved.zones.iter_mut();
    for bridge in zones.flat_map(|zone| &mut zone.thermal_bridges) {
        let Some(detail) = bridge.detail.and_then(|id| project.detail(id)) else {
            continue;
        };
        let name = || detail.name.clone();
        let outcome = outcome(detail).map_err(|why| SimulationError::Unsolved(name(), why))?;
        if !outcome.is_closed {
            return Err(SimulationError::MissingDeduction(name()));
        }
        bridge.psi_w_mk = outcome.value_w_k;
    }
    for zone in &mut resolved.zones {
        // All glass. The windows are left, and nothing refers to the wall around them any more.
        zone.parts.retain(|part| part.area_m2 != 0.0);
    }
    validate::losses(&resolved)?;
    Ok(resolved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::climate::Climate;
    use crate::details::Unsolved;
    use crate::library::{detail, example_house};
    use crate::model::Measure;
    use crate::results::calculate;

    fn measure(of: Measured, count: f64, width_m: f64, height_m: f64) -> Measure {
        Measure {
            of,
            count,
            width_m,
            height_m,
        }
    }

    #[test]
    fn measurements_add_up_and_windows_are_taken_away() {
        let mut zone = example_house().zones.remove(0);
        let before = zone.clone();
        zone.measures = vec![
            measure(Measured::Floor, 2.0, 10.0, 8.0),
            // A wall with a gable on top and a recess in it.
            measure(Measured::Part(0), 1.0, 10.0, 5.0),
            measure(Measured::Part(0), 0.5, 10.0, 2.0),
            measure(Measured::Part(0), -1.0, 1.0, 2.0),
            measure(Measured::Window(0), 4.0, 1.5, 1.0),
        ];
        zone.windows[0].sits_in = Some(0);
        zone.windows[1].sits_in = Some(1);
        let net = with_areas(&zone);
        assert_eq!(net.floor_area_m2, 160.0);
        assert_eq!(net.windows[0].area_m2, 6.0);
        assert_eq!(net.parts[0].area_m2, 50.0 + 10.0 - 2.0 - 6.0);
        // What was typed in counts as it is, less the windows.
        let window_m2 = before.windows[1].area_m2;
        assert_eq!(net.parts[1].area_m2, before.parts[1].area_m2 - window_m2);
        assert_eq!(net.parts[2], before.parts[2]);
        // The windows aren't taken away twice.
        assert_eq!(with_areas(&net), net);
        assert_eq!(with_areas(&before), before);
    }

    #[test]
    fn measured_areas_give_the_same_year_as_typed_ones() {
        let climate = Climate::from_library("goteborg").unwrap();
        let mut project = example_house();
        let typed = calculate(&project, &climate).unwrap();
        let zone = &mut project.zones[0];
        let wall_m2 = zone.parts[0].area_m2 + zone.windows[0].area_m2;
        zone.measures = vec![
            measure(Measured::Part(0), 1.0, wall_m2 / 2.0, 2.0),
            measure(Measured::Floor, 1.0, zone.floor_area_m2, 1.0),
        ];
        zone.windows[0].sits_in = Some(0);
        // What they replace doesn't matter any more.
        (zone.floor_area_m2, zone.parts[0].area_m2) = (0.0, 0.0);
        let measured = calculate(&project, &climate).unwrap();
        assert!((measured.year.space_heating / typed.year.space_heating - 1.0).abs() < 1e-9);
        assert_eq!(measured.floor_area_m2, typed.floor_area_m2);
    }

    #[test]
    fn a_zone_gets_the_thermal_bridge_of_its_detail() {
        let mut project = example_house();
        project.details.push(detail());
        let bridge = &mut project.zones[0].thermal_bridges[0];
        // Left behind from before the detail was chosen. It must not count, not even as a mistake.
        (bridge.psi_w_mk, bridge.detail) = (-2.0, Some(1));
        bridge.length_m = 1000.0;
        let psi_w_mk = outcome(&project.details[0]).unwrap().value_w_k;
        let known = resolved(&project).unwrap();
        assert_eq!(known.zones[0].thermal_bridges[0].psi_w_mk, psi_w_mk);
        assert_eq!(resolved(&known).unwrap(), known);
        project.zones[0].thermal_bridges[0].detail = Some(7);
        assert!(resolved(&project).is_err());
    }

    #[test]
    fn a_bridge_that_is_not_known_stops_the_calculation() {
        let mut project = example_house();
        project.details.push(detail());
        project.zones[0].thermal_bridges[0].detail = Some(1);
        let name = project.details[0].name.clone();
        // Without outdoor air next to the lower half, that half has no U-value.
        let mut open = project.clone();
        (
            open.details[0].blocks[0].y_m,
            open.details[0].blocks[0].height_m,
        ) = (1.1, 1.1);
        assert!(matches!(
            resolved(&open),
            Err(SimulationError::MissingDeduction(of)) if of == name
        ));
        let mut loose = project.clone();
        let mut alone = loose.details[0].blocks[1].clone();
        alone.x_m = 9.0;
        loose.details[0].blocks.push(alone);
        assert!(matches!(
            resolved(&loose),
            Err(SimulationError::Unsolved(of, Unsolved::Loose)) if of == name
        ));
        // A detail that nothing refers to can wait until it is finished.
        loose.zones[0].thermal_bridges[0].detail = None;
        assert!(resolved(&loose).is_ok());
    }
}
