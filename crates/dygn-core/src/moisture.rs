//! Water vapour in the zones, hour by hour.
//!
//! The temperatures and air flows of an hour are settled first, as vapour hardly changes them. The
//! vapour then follows the same air. What condenses in the cooling and what the humidifiers add
//! costs heat, which the balance shows on its own. Walls and furniture are taken not to hold
//! moisture, so the humidity swings somewhat more over a day than in a real room.

use crate::SECONDS_PER_HOUR;
use crate::model::{AirHandlingUnit, HumidifierHeat, Zone};
use crate::moist_air::{
    EVAPORATION_J_KG, at_relative_humidity_kg_kg, relative_humidity, saturated_kg_kg,
};
use crate::simulate::{AIR_HEAT_J_KGK, SupplyAir, ZoneHour};

/// Zones that share air are solved in turn until no humidity moves more than this.
const SETTLED_KG_KG: f64 = 1e-10;
const MAX_PASSES: usize = 10_000;

/// Air on its way into a zone.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Stream {
    pub(crate) flow_kg_s: f64,
    pub(crate) vapour_kg_kg: f64,
}

/// A zone during an hour whose temperatures and flows are known.
pub(crate) struct Room<'a> {
    pub(crate) zone: &'a Zone,
    pub(crate) indoor_c: f64,
    pub(crate) air_kg: f64,
    pub(crate) before_kg_kg: f64,
    /// Everything but the air that is led from other zones.
    pub(crate) streams: [Stream; 3],
    /// From people, cooking and washing.
    pub(crate) source_kg_s: f64,
    pub(crate) cooling_w: f64,
}

/// Air led from one zone to another, by their places among the zones.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Led {
    pub(crate) from: usize,
    pub(crate) to: usize,
    pub(crate) flow_kg_s: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Settled {
    pub(crate) vapour_kg_kg: f64,
    condensed_kg_s: f64,
    humidified_kg_s: f64,
}

/// What a unit does to the vapour in the air it handles, per mass of dry air.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct UnitAir {
    pub(crate) supplied_kg_kg: f64,
    pub(crate) condensed_kg_kg: f64,
    /// In the exhaust air after the heat recovery.
    pub(crate) leaves_kg_kg: f64,
}

/// Air that a cooler takes from one temperature to another. The part that touches the surface
/// leaves as cold and as damp as air can be there, and mixes with the rest.
fn dried(vapour_kg_kg: f64, from_c: f64, to_c: f64, surface_c: f64) -> f64 {
    let at_surface = saturated_kg_kg(surface_c);
    if vapour_kg_kg <= at_surface || from_c <= surface_c {
        return vapour_kg_kg;
    }
    let touching = ((from_c - to_c) / (from_c - surface_c)).clamp(0.0, 1.0);
    let mixed = vapour_kg_kg - touching * (vapour_kg_kg - at_surface);
    // Mist would fall out where the mixture holds more than air can.
    mixed.min(saturated_kg_kg(to_c.max(surface_c)))
}

pub(crate) fn unit_air(
    unit: &AirHandlingUnit,
    supply: &SupplyAir,
    outdoor_c: f64,
    outdoor_kg_kg: f64,
    extract_kg_kg: f64,
) -> UnitAir {
    let difference = extract_kg_kg - outdoor_kg_kg;
    // The exchanger moves vapour in step with the heat, also when it is held back.
    let efficiency = unit.heat_recovery.unwrap_or(0.0);
    let warmer_k = supply.extract_c - outdoor_c;
    let gained = if supply.recovered_k == 0.0 || efficiency <= 0.0 {
        0.0
    } else {
        unit.moisture_recovery * supply.recovered_k / (efficiency * warmer_k) * difference
    };
    let before = outdoor_kg_kg + supply.recirculated_share * difference + gained;
    let after = match unit.condensing_c() {
        Some(surface_c) if supply.cooling_k > 0.0 => {
            let to_c = supply.temperature_c;
            dried(before, to_c + supply.cooling_k, to_c, surface_c)
        }
        _ => before,
    };
    // The exhaust stream is smaller or larger than the supply, and its temperature tells how much.
    let lost = if gained == 0.0 {
        0.0
    } else {
        gained * (supply.extract_c - supply.exhaust_leaves_c) / supply.recovered_k
    };
    UnitAir {
        supplied_kg_kg: after,
        condensed_kg_kg: before - after,
        leaves_kg_kg: (extract_kg_kg - lost)
            .max(0.0)
            .min(saturated_kg_kg(supply.exhaust_leaves_c)),
    }
}

impl Room<'_> {
    fn settle(&self, led: impl Iterator<Item = Stream>) -> Settled {
        let mut flow_kg_s = self.air_kg / SECONDS_PER_HOUR;
        let mut vapour_kg_s = flow_kg_s * self.before_kg_kg + self.source_kg_s;
        for stream in self.streams.into_iter().chain(led) {
            flow_kg_s += stream.flow_kg_s;
            vapour_kg_s += stream.flow_kg_s * stream.vapour_kg_kg;
        }
        let mut result = Settled {
            vapour_kg_kg: vapour_kg_s / flow_kg_s,
            ..Settled::default()
        };
        // The air that has to be cooled to the surface to give this much cooling.
        let (touching_kg_s, at_surface) = match self.zone.cooler_surface_c {
            Some(surface_c) if self.cooling_w > 0.0 => (
                self.cooling_w / (AIR_HEAT_J_KGK * (self.indoor_c - surface_c)),
                saturated_kg_kg(surface_c),
            ),
            _ => (0.0, 0.0),
        };
        if touching_kg_s > 0.0 && result.vapour_kg_kg > at_surface {
            result.vapour_kg_kg =
                (vapour_kg_s + touching_kg_s * at_surface) / (flow_kg_s + touching_kg_s);
            result.condensed_kg_s = touching_kg_s * (result.vapour_kg_kg - at_surface);
        }
        if let Some(humidifier) = self.zone.humidifier {
            let wanted =
                at_relative_humidity_kg_kg(self.indoor_c, humidifier.lowest_relative_humidity);
            if result.vapour_kg_kg < wanted {
                // The cooler works in the air that has been humidified, and takes some of it back.
                result.condensed_kg_s = touching_kg_s * (wanted - at_surface).max(0.0);
                result.humidified_kg_s = flow_kg_s * wanted - vapour_kg_s + result.condensed_kg_s;
                result.vapour_kg_kg = wanted;
            }
        }
        // More than this ends up as dew on windows and walls.
        result.vapour_kg_kg = result.vapour_kg_kg.min(saturated_kg_kg(self.indoor_c));
        result
    }
}

/// Finds the humidity at which every zone agrees with those that it gets air from.
pub(crate) fn settle(rooms: &[Room], led: &[Led]) -> Vec<Settled> {
    let start = rooms.iter().map(|room| Settled {
        vapour_kg_kg: room.before_kg_kg,
        ..Settled::default()
    });
    let mut settled: Vec<Settled> = start.collect();
    for _ in 0..MAX_PASSES {
        let mut moved: f64 = 0.0;
        for (to, room) in rooms.iter().enumerate() {
            let streams = led.iter().filter(|air| air.to == to).map(|air| Stream {
                flow_kg_s: air.flow_kg_s,
                vapour_kg_kg: settled[air.from].vapour_kg_kg,
            });
            let after = room.settle(streams);
            moved = moved.max((after.vapour_kg_kg - settled[to].vapour_kg_kg).abs());
            settled[to] = after;
        }
        if led.is_empty() || moved < SETTLED_KG_KG {
            break;
        }
    }
    settled
}

impl Settled {
    /// Adds the humidity of the hour, and the heat that the water took and gave, to the zone.
    pub(crate) fn write_to(&self, room: &Room, hour: &mut ZoneHour) {
        hour.relative_humidity = Some(relative_humidity(room.indoor_c, self.vapour_kg_kg));
        hour.condensed_w += self.condensed_kg_s * EVAPORATION_J_KG;
        let humidified_w = self.humidified_kg_s * EVAPORATION_J_KG;
        match room.zone.humidifier.map(|humidifier| humidifier.heat) {
            Some(HumidifierHeat::Electricity) => hour.steam_w = humidified_w,
            Some(HumidifierHeat::HeatingSystem) => hour.evaporated_w = humidified_w,
            None => {}
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test may stop where it fails")]
mod tests {
    use super::*;
    use crate::library::example_house;
    use crate::model::Humidifier;

    fn room(zone: &Zone, supplied_kg_kg: f64) -> Room<'_> {
        Room {
            zone,
            indoor_c: 22.0,
            air_kg: 360.0,
            before_kg_kg: 0.008,
            streams: [
                Stream {
                    flow_kg_s: 0.1,
                    vapour_kg_kg: supplied_kg_kg,
                },
                Stream::default(),
                Stream::default(),
            ],
            source_kg_s: 0.0,
            cooling_w: 0.0,
        }
    }

    #[test]
    fn a_room_ends_between_the_air_it_had_and_the_air_it_gets() {
        let zone = example_house().zones.remove(0);
        // 360 kg spread over the hour weighs as much as 0.1 kg/s.
        let settled = room(&zone, 0.004).settle(std::iter::empty());
        assert!((settled.vapour_kg_kg - 0.006).abs() < 1e-12);
        let people = Room {
            source_kg_s: 0.0002,
            ..room(&zone, 0.004)
        };
        let settled = people.settle(std::iter::empty());
        assert!((settled.vapour_kg_kg - 0.007).abs() < 1e-12);
    }

    #[test]
    fn what_condenses_is_what_goes_missing_from_the_air() {
        let mut zone = example_house().zones.remove(0);
        zone.cooler_surface_c = Some(10.0);
        let damp = Room {
            before_kg_kg: 0.013,
            cooling_w: 2000.0,
            ..room(&zone, 0.013)
        };
        let settled = damp.settle(std::iter::empty());
        let missing = 0.2 * (0.013 - settled.vapour_kg_kg);
        assert!(settled.condensed_kg_s > 0.0);
        assert!((settled.condensed_kg_s - missing).abs() < 1e-12);
        // Air that is drier than the cold surface passes it unchanged.
        let dry = Room {
            cooling_w: 2000.0,
            before_kg_kg: 0.005,
            ..room(&zone, 0.005)
        };
        assert_eq!(dry.settle(std::iter::empty()).condensed_kg_s, 0.0);
    }

    #[test]
    fn a_humidifier_adds_what_is_missing_and_nothing_to_damp_air() {
        let mut zone = example_house().zones.remove(0);
        zone.humidifier = Some(Humidifier {
            lowest_relative_humidity: 0.4,
            heat: HumidifierHeat::Electricity,
        });
        let wanted = at_relative_humidity_kg_kg(22.0, 0.4);
        let settled = room(&zone, 0.002).settle(std::iter::empty());
        assert!((settled.vapour_kg_kg - wanted).abs() < 1e-12);
        assert!((settled.humidified_kg_s - 0.2 * (wanted - 0.005)).abs() < 1e-12);
        assert_eq!(
            room(&zone, 0.009)
                .settle(std::iter::empty())
                .humidified_kg_s,
            0.0
        );
    }

    #[test]
    fn a_humidifier_makes_up_for_what_condenses_in_the_same_room() {
        let mut zone = example_house().zones.remove(0);
        zone.cooler_surface_c = Some(8.0);
        zone.humidifier = Some(Humidifier {
            lowest_relative_humidity: 0.5,
            heat: HumidifierHeat::Electricity,
        });
        let cooled = Room {
            cooling_w: 2000.0,
            ..room(&zone, 0.003)
        };
        let settled = cooled.settle(std::iter::empty());
        let wanted = at_relative_humidity_kg_kg(22.0, 0.5);
        assert!((settled.vapour_kg_kg - wanted).abs() < 1e-12);
        let touching_kg_s = 2000.0 / (AIR_HEAT_J_KGK * (22.0 - 8.0));
        let condensed_kg_s = touching_kg_s * (wanted - saturated_kg_kg(8.0));
        assert!((settled.condensed_kg_s - condensed_kg_s).abs() < 1e-12);
        // The air comes in at 3 g/kg and starts the hour at 8, and leaves as damp as is wanted.
        let missing_kg_s = 0.1 * (wanted - 0.003) + 0.1 * (wanted - 0.008);
        let added_kg_s = missing_kg_s + condensed_kg_s;
        assert!((settled.humidified_kg_s - added_kg_s).abs() < 1e-12);
    }

    #[test]
    fn a_room_never_holds_more_than_air_can() {
        let zone = example_house().zones.remove(0);
        let settled = room(&zone, 0.05).settle(std::iter::empty());
        assert!((settled.vapour_kg_kg - saturated_kg_kg(22.0)).abs() < 1e-12);
    }

    #[test]
    fn two_rooms_with_much_air_between_them_become_equally_damp() {
        let zone = example_house().zones.remove(0);
        let rooms = [room(&zone, 0.004), room(&zone, 0.010)];
        let led = [(0, 1), (1, 0)].map(|(from, to)| Led {
            from,
            to,
            flow_kg_s: 100.0,
        });
        let settled = settle(&rooms, &led);
        assert!((settled[0].vapour_kg_kg - settled[1].vapour_kg_kg).abs() < 1e-5);
        assert!((settled[0].vapour_kg_kg - 0.0075).abs() < 1e-5);
    }

    #[test]
    fn a_coil_dries_the_part_of_the_air_that_touches_it() {
        // From 28 to 16 °C over a surface at 8 °C: 12 of 20 degrees.
        let at_surface = saturated_kg_kg(8.0);
        let after = dried(0.012, 28.0, 16.0, 8.0);
        assert!((after - (0.012 - 0.6 * (0.012 - at_surface))).abs() < 1e-12);
        assert_eq!(dried(0.005, 28.0, 16.0, 8.0), 0.005);
        // Nearly saturated air can't stay above saturation when it leaves.
        let foggy = dried(saturated_kg_kg(30.0), 30.0, 18.0, 4.0);
        assert!(foggy <= saturated_kg_kg(18.0));
    }

    #[test]
    fn an_exchanger_that_recovers_moisture_takes_it_from_the_exhaust_air() {
        let mut unit = example_house().air_handling_units.remove(0);
        unit.heat_recovery = Some(0.8);
        unit.moisture_recovery = 0.6;
        let supply = SupplyAir {
            recovered_k: 16.0,
            extract_c: 20.0,
            exhaust_leaves_c: 4.0,
            ..SupplyAir::without_unit(0.0, 20.0)
        };
        let air = unit_air(&unit, &supply, 0.0, 0.002, 0.006);
        assert!((air.supplied_kg_kg - (0.002 + 0.6 * 0.004)).abs() < 1e-12);
        assert!((air.leaves_kg_kg - (0.006 - 0.6 * 0.004)).abs() < 1e-12);
        // Held back to half, it recovers half of both.
        let held_back = SupplyAir {
            recovered_k: 8.0,
            exhaust_leaves_c: 12.0,
            ..supply
        };
        let air = unit_air(&unit, &held_back, 0.0, 0.002, 0.006);
        assert!((air.supplied_kg_kg - (0.002 + 0.3 * 0.004)).abs() < 1e-12);
        unit.moisture_recovery = 0.0;
        let air = unit_air(&unit, &supply, 0.0, 0.002, 0.006);
        assert_eq!(air.supplied_kg_kg, 0.002);
        // Without exchange the exhaust air gets too cold to hold its vapour.
        assert!((air.leaves_kg_kg - saturated_kg_kg(4.0)).abs() < 1e-12);
    }
}
