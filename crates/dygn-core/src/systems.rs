//! What the installations need to buy to deliver the heat, cooling and electricity of each hour.

use crate::airflow::air_density_kg_m3;
use crate::climate::{Climate, DesignWinter};
use crate::model::{
    CoolingSource, EnergyCarrier, HeatPump, HeatSource, Plant, Project, SolarCollector,
};
use crate::simulate::{AIR_HEAT_J_KGK, FAN_AIR_C, Simulation, ZoneHour};
use crate::solar::SunPosition;

const WATER_WH_LK: f64 = 1.163;
const COLD_WATER_C: f64 = 8.0;
const HOTTEST_TANK_C: f64 = 90.0;
const KELVIN: f64 = 273.15;
/// Heat output changes by about this much per degree at the source.
const CAPACITY_PER_K: f64 = 0.025;

/// The whole building during one hour, in watts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlantHour {
    pub space_heating_w: f64,
    pub hot_water_w: f64,
    pub circulation_w: f64,
    pub cooling_w: f64,
    pub solar_heat_w: f64,
    pub heat_pump_heat_w: f64,
    pub heat_pump_electricity_w: f64,
    pub boiler_heat_w: f64,
    pub boiler_energy_w: f64,
    pub cooling_energy_w: f64,
    pub fan_electricity_w: f64,
    pub auxiliary_electricity_w: f64,
    pub building_electricity_w: f64,
    pub activity_electricity_w: f64,
    pub solar_cells_w: f64,
    /// Solar electricity used by the building itself in the same hour.
    pub solar_cells_used_w: f64,
}

impl PlantHour {
    pub(crate) fn boiler_electricity_w(&self, plant: &Plant) -> f64 {
        if plant.boiler.carrier == EnergyCarrier::Electricity {
            self.boiler_energy_w
        } else {
            0.0
        }
    }

    pub(crate) fn chiller_electricity_w(&self, plant: &Plant) -> f64 {
        match plant.cooling {
            Some(CoolingSource::Chiller { .. }) => self.cooling_energy_w,
            Some(CoolingSource::DistrictCooling) | None => 0.0,
        }
    }

    /// Electricity for the building, before the solar cells' share is taken off.
    pub fn building_electricity_need_w(&self, plant: &Plant) -> f64 {
        self.heat_pump_electricity_w
            + self.fan_electricity_w
            + self.auxiliary_electricity_w
            + self.building_electricity_w
            + self.boiler_electricity_w(plant)
            + self.chiller_electricity_w(plant)
    }
}

/// Water temperature to the heating system: highest on the coldest day, lowest at 20 °C.
pub fn supply_temperature_c(plant: &Plant, outdoor_c: f64, coldest_c: f64) -> f64 {
    let share = ((20.0 - outdoor_c) / (20.0 - coldest_c)).clamp(0.0, 1.0);
    plant.supply_c_warmest + (plant.supply_c_coldest - plant.supply_c_warmest) * share
}

pub(crate) fn carnot(source_c: f64, sink_c: f64) -> f64 {
    let lift = (sink_c - source_c).max(10.0);
    (sink_c + KELVIN) / lift
}

impl HeatPump {
    /// What the pump takes heat from at the rating point. Exhaust air cools as it gives off its
    /// heat, so the pump works at the mean of the air's first and last temperature.
    fn rated_mean_source_c(&self) -> f64 {
        match self.source {
            HeatSource::ExhaustAir { coldest_c } => f64::midpoint(self.rated_source_c, coldest_c),
            HeatSource::OutdoorAir | HeatSource::Ground { .. } => self.rated_source_c,
        }
    }

    /// The share of the ideal process reached at the rating point is kept at other temperatures.
    pub fn cop(&self, source_c: f64, sink_c: f64) -> f64 {
        let share = self.rated_cop / carnot(self.rated_mean_source_c(), self.rated_supply_c);
        (share * carnot(source_c, sink_c)).max(1.0)
    }

    pub fn capacity_w(&self, source_c: f64) -> f64 {
        let change = 1.0 + CAPACITY_PER_K * (source_c - self.rated_mean_source_c());
        self.rated_heat_w * change.clamp(0.3, 1.5)
    }
}

/// The exhaust air a heat pump can take heat from.
#[derive(Clone, Copy, Debug, Default)]
pub struct ExhaustAir {
    pub flow_l_s: f64,
    pub temperature_c: f64,
}

impl ExhaustAir {
    /// Combine the flows after heat recovery, weighted by exhaust volume.
    pub(crate) fn mix(streams: impl Iterator<Item = (f64, f64)>) -> Self {
        let mut flow_l_s = 0.0;
        let mut weighted = 0.0;
        for (flow, temperature_c) in streams {
            flow_l_s += flow;
            weighted += flow * temperature_c;
        }
        if flow_l_s <= 0.0 {
            return Self::default();
        }
        Self {
            flow_l_s,
            temperature_c: weighted / flow_l_s,
        }
    }
}

/// Runs the heat pump for hot water first and then for the radiators, within its capacity.
/// Returns heat for water, heat for the radiators, and electricity.
pub fn run_heat_pump(
    pump: &HeatPump,
    outdoor_c: f64,
    exhaust: ExhaustAir,
    hot_water: (f64, f64),
    heating: (f64, f64),
) -> (f64, f64, f64) {
    let (source_c, mut available_w) = match pump.source {
        HeatSource::OutdoorAir => (outdoor_c, f64::INFINITY),
        HeatSource::Ground { brine_c } => (brine_c, f64::INFINITY),
        HeatSource::ExhaustAir { coldest_c } => {
            let heat_w_k =
                exhaust.flow_l_s / 1000.0 * air_density_kg_m3(FAN_AIR_C) * AIR_HEAT_J_KGK;
            let source_c = f64::midpoint(exhaust.temperature_c, coldest_c);
            (
                source_c,
                heat_w_k * (exhaust.temperature_c - coldest_c).max(0.0),
            )
        }
    };
    let capacity_w = pump.capacity_w(source_c);
    let mut free_share = 1.0;
    let mut deliver = |(need_w, sink_c): (f64, f64)| -> (f64, f64) {
        // The COP floor must not turn a stopped exhaust-air pump into a resistance heater.
        if available_w <= 0.0 {
            return (0.0, 0.0);
        }
        let cop = pump.cop(source_c, sink_c);
        // Of each unit of heat, 1 - 1/COP is taken from the source.
        let from_source = 1.0 - 1.0 / cop;
        let source_limit = if from_source > 0.0 {
            available_w / from_source
        } else {
            f64::INFINITY
        };
        let heat_w = need_w
            .min(capacity_w * free_share)
            .min(source_limit)
            .max(0.0);
        free_share -= heat_w / capacity_w;
        available_w -= heat_w * from_source;
        (heat_w, heat_w / cop)
    };
    let water = if pump.makes_hot_water {
        deliver(hot_water)
    } else {
        (0.0, 0.0)
    };
    let radiators = deliver(heating);
    (water.0, radiators.0, water.1 + radiators.1)
}

struct Tank {
    temperature_c: f64,
    heat_wh_k: f64,
}

impl Tank {
    /// Stores the sun's heat for an hour and warms the hot water as far as it can.
    fn step(
        &mut self,
        collector: &SolarCollector,
        sun_w_m2: f64,
        outdoor_c: f64,
        need_w: f64,
        hot_water_c: f64,
    ) -> f64 {
        // Ambient heat is not solar yield, even when the tank starts below outdoor temperature.
        let loss_w_m2 = collector.loss_w_m2k * (self.temperature_c - outdoor_c).max(0.0);
        let gain_w =
            ((collector.zero_loss_efficiency * sun_w_m2 - loss_w_m2) * collector.area_m2).max(0.0);
        let room_w = (HOTTEST_TANK_C - self.temperature_c).max(0.0) * self.heat_wh_k;
        self.temperature_c += gain_w.min(room_w) / self.heat_wh_k;
        // A half-warm tank preheats the water, so it covers that share of the rise.
        let share =
            ((self.temperature_c - COLD_WATER_C) / (hot_water_c - COLD_WATER_C)).clamp(0.0, 1.0);
        let stored_w = (self.temperature_c - COLD_WATER_C).max(0.0) * self.heat_wh_k;
        let delivered_w = (need_w * share).min(stored_w);
        self.temperature_c -= delivered_w / self.heat_wh_k;
        delivered_w
    }
}

pub fn run_plant(project: &Project, climate: &Climate, simulation: &Simulation) -> Vec<PlantHour> {
    let plant = &project.plant;
    let coldest_c = DesignWinter::of(&project.site.municipality)
        .map_or_else(
            || {
                climate
                    .hours
                    .iter()
                    .map(|h| h.temperature_c)
                    .fold(f64::INFINITY, f64::min)
            },
            |winter| winter.temperatures_c[0],
        )
        .min(10.0);
    let mut tank = plant.solar_collector.map(|collector| Tank {
        temperature_c: COLD_WATER_C,
        heat_wh_k: collector.tank_l * WATER_WH_LK,
    });

    climate
        .hours
        .iter()
        .enumerate()
        .map(|(hour, weather)| {
            let zones: Vec<&ZoneHour> = simulation
                .zones
                .iter()
                .filter_map(|z| z.get(hour))
                .collect();
            let sum = |value: fn(&ZoneHour) -> f64| zones.iter().map(|z| value(z)).sum::<f64>();
            let sun = SunPosition::at(climate, hour);
            let radiation = |orientation| {
                sun.irradiance(weather, orientation, project.site.ground_reflectance, 0.0)
                    .total_w_m2()
            };
            let mut result = PlantHour {
                space_heating_w: sum(|z| z.heating_w + z.coil_heating_w),
                hot_water_w: sum(|z| z.hot_water_w),
                circulation_w: plant.circulation_loss_w,
                cooling_w: sum(|z| z.cooling_w + z.coil_cooling_w),
                fan_electricity_w: sum(|z| z.fan_electricity_w),
                auxiliary_electricity_w: plant.auxiliary_electricity_w,
                building_electricity_w: sum(|z| z.building_electricity_w),
                activity_electricity_w: sum(|z| z.activity_electricity_w),
                ..PlantHour::default()
            };
            let mut water_w = result.hot_water_w + result.circulation_w;
            if let (Some(collector), Some(tank)) = (&plant.solar_collector, tank.as_mut()) {
                let sun_w_m2 = radiation(collector.orientation);
                result.solar_heat_w = tank.step(
                    collector,
                    sun_w_m2,
                    weather.temperature_c,
                    water_w,
                    plant.hot_water_c,
                );
                water_w -= result.solar_heat_w;
            }
            let mut heat_left_w = water_w + result.space_heating_w;
            if let Some(pump) = &plant.heat_pump {
                let supply_c = supply_temperature_c(plant, weather.temperature_c, coldest_c);
                let (for_water, for_heating, electricity) = run_heat_pump(
                    pump,
                    weather.temperature_c,
                    ExhaustAir::mix(
                        zones
                            .iter()
                            .map(|z| (z.exhaust_air_l_s, z.exhaust_leaves_c)),
                    ),
                    (water_w, plant.hot_water_c),
                    (result.space_heating_w, supply_c),
                );
                result.heat_pump_heat_w = for_water + for_heating;
                result.heat_pump_electricity_w = electricity;
                heat_left_w -= result.heat_pump_heat_w;
            }
            result.boiler_heat_w = heat_left_w.max(0.0);
            result.boiler_energy_w = result.boiler_heat_w / plant.boiler.efficiency;
            result.cooling_energy_w = match plant.cooling {
                Some(CoolingSource::Chiller { cop }) => result.cooling_w / cop,
                Some(CoolingSource::DistrictCooling) => result.cooling_w,
                // Validation rules out both room cooling and an active cooling coil here.
                None => 0.0,
            };
            if let Some(cells) = plant.solar_cells {
                result.solar_cells_w = cells.peak_power_w * radiation(cells.orientation) / 1000.0
                    * cells.performance_ratio;
                result.solar_cells_used_w = result
                    .solar_cells_w
                    .min(result.building_electricity_need_w(plant));
            }
            result
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pump(source: HeatSource) -> HeatPump {
        HeatPump {
            source,
            rated_heat_w: 6000.0,
            rated_cop: 4.0,
            rated_source_c: 0.0,
            rated_supply_c: 35.0,
            makes_hot_water: true,
        }
    }

    const GROUND: HeatSource = HeatSource::Ground { brine_c: 0.0 };

    #[test]
    fn the_cop_is_the_rated_one_at_the_rating_point_and_falls_with_hotter_water() {
        let pump = pump(GROUND);
        assert!((pump.cop(0.0, 35.0) - 4.0).abs() < 1e-9);
        assert!(pump.cop(0.0, 55.0) < 3.0);
        assert!(pump.cop(7.0, 35.0) > 4.0);
    }

    #[test]
    fn hot_water_comes_first_and_the_capacity_is_shared() {
        let (water, heating, electricity) = run_heat_pump(
            &pump(GROUND),
            -10.0,
            ExhaustAir::default(),
            (2000.0, 55.0),
            (9000.0, 35.0),
        );
        assert_eq!(water, 2000.0);
        assert!((heating - 4000.0).abs() < 1e-6);
        assert!(electricity > 6000.0 / 4.0);
    }

    #[test]
    fn an_exhaust_air_pump_is_limited_by_the_air_it_gets() {
        let source = HeatSource::ExhaustAir { coldest_c: 5.0 };
        let run = |flow_l_s| {
            let exhaust = ExhaustAir {
                flow_l_s,
                temperature_c: 21.0,
            };
            run_heat_pump(&pump(source), 0.0, exhaust, (0.0, 55.0), (9000.0, 35.0))
        };
        assert_eq!(run(0.0).1, 0.0);
        let (_, heat, electricity) = run(50.0);
        let from_air = 0.050 * air_density_kg_m3(FAN_AIR_C) * AIR_HEAT_J_KGK * 16.0;
        assert!((heat - electricity - from_air).abs() < 1e-6);
    }

    #[test]
    fn a_pump_without_hot_water_leaves_it_to_the_boiler() {
        let pump = HeatPump {
            makes_hot_water: false,
            ..pump(GROUND)
        };
        let (water, heating, _) = run_heat_pump(
            &pump,
            0.0,
            ExhaustAir::default(),
            (2000.0, 55.0),
            (1000.0, 35.0),
        );
        assert_eq!((water, heating), (0.0, 1000.0));
    }

    #[test]
    fn the_tank_never_delivers_more_heat_than_the_sun_gave() {
        let collector = SolarCollector {
            area_m2: 8.0,
            orientation: crate::solar::Orientation {
                azimuth_deg: 180.0,
                tilt_deg: 45.0,
            },
            zero_loss_efficiency: 0.75,
            loss_w_m2k: 4.0,
            tank_l: 300.0,
        };
        let mut tank = Tank {
            temperature_c: COLD_WATER_C,
            heat_wh_k: 300.0 * WATER_WH_LK,
        };
        let (mut delivered, mut most) = (0.0, 0.0);
        for hour in 0..240 {
            let sun = if (8..16).contains(&(hour % 24)) {
                700.0
            } else {
                0.0
            };
            most += sun * 0.75 * 8.0;
            delivered += tank.step(&collector, sun, 15.0, 400.0, 55.0);
            assert!(tank.temperature_c <= HOTTEST_TANK_C + 1e-9);
        }
        assert!(delivered > 0.5 * 240.0 * 400.0, "{delivered}");
        assert!(delivered < most);
    }
}
