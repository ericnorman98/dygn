//! What the installations need to buy to deliver the heat, cooling and electricity of each hour.

use crate::airflow::air_density_kg_m3;
use crate::boreholes::Field;
use crate::climate::{Climate, DesignWinter};
use crate::model::{
    ChillerRating, CoolingSource, EnergyCarrier, FreeCooling, FreeCoolingSource, HeatPump,
    HeatSource, Plant, Project, SolarCells, SolarCollector,
};
use crate::moist_air::{EVAPORATION_J_KG, saturated_kg_kg};
use crate::shade::Outlook;
use crate::simulate::{AIR_HEAT_J_KGK, FAN_AIR_C, Simulation, ZoneHour};
use crate::solar::SunPosition;

const WATER_WH_LK: f64 = 1.163;
const COLD_WATER_C: f64 = 8.0;
const HOTTEST_TANK_C: f64 = 90.0;
const KELVIN: f64 = 273.15;
/// Heat output changes by about this much per degree at the source.
const CAPACITY_PER_K: f64 = 0.025;
/// Between the brine that enters a pump and leaves it at the rating point (SS-EN 14511).
const BRINE_SPREAD_K: f64 = 3.0;
const MOST_BRINE_STEPS: usize = 40;
/// Then the bounds are halved instead, for boreholes so short that the steps swing back and forth.
const FREE_BRINE_STEPS: usize = 6;
const SETTLED_BRINE_K: f64 = 1e-4;
/// The years before have settled when the brine repeats itself to within this.
const SETTLED_YEAR_K: f64 = 0.01;
const MOST_TURNS: usize = 20;
/// What the heat exchangers of a chiller add to its lift. It holds the lift up in cold weather.
const EVAPORATES_BELOW_WATER_K: f64 = 5.0;
const CONDENSES_ABOVE_OUTDOORS_K: f64 = 10.0;
const SMALLEST_CHILLER_LIFT_K: f64 = 15.0;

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
    /// What the heat pumps took from the ground.
    pub from_ground_w: f64,
    /// The brine that enters the ground heat pumps, when the project tells about the boreholes.
    pub brine_c: Option<f64>,
    pub boiler_heat_w: f64,
    pub boiler_energy_w: f64,
    /// The part of the cooling that needs no compressor, and the electricity of its pumps.
    pub free_cooling_w: f64,
    pub free_cooling_electricity_w: f64,
    pub cooling_energy_w: f64,
    pub fan_electricity_w: f64,
    pub auxiliary_electricity_w: f64,
    pub humidifier_electricity_w: f64,
    pub building_electricity_w: f64,
    pub activity_electricity_w: f64,
    pub solar_cells_w: f64,
    /// Solar electricity used by the building itself, at once or by way of the battery.
    pub solar_cells_used_w: f64,
    /// Used by the activity in the building, and what nobody there needed.
    pub solar_cells_activity_w: f64,
    pub solar_cells_sold_w: f64,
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
            + self.humidifier_electricity_w
            + self.building_electricity_w
            + self.boiler_electricity_w(plant)
            + self.chiller_electricity_w(plant)
            + self.free_cooling_electricity_w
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
    /// `None` when nobody knows how humid it is. Then no water condenses in the heat pump.
    pub vapour_kg_kg: Option<f64>,
}

impl ExhaustAir {
    /// Combine the flows after heat recovery, weighted by exhaust volume.
    pub(crate) fn mix(streams: impl Iterator<Item = Self>) -> Self {
        let (mut flow_l_s, mut heat, mut vapour) = (0.0, 0.0, Some(0.0));
        for stream in streams.filter(|stream| stream.flow_l_s > 0.0) {
            flow_l_s += stream.flow_l_s;
            heat += stream.flow_l_s * stream.temperature_c;
            vapour = vapour
                .zip(stream.vapour_kg_kg)
                .map(|(sum, vapour_kg_kg)| sum + stream.flow_l_s * vapour_kg_kg);
        }
        if flow_l_s <= 0.0 {
            return Self::default();
        }
        Self {
            flow_l_s,
            temperature_c: heat / flow_l_s,
            vapour_kg_kg: vapour.map(|sum| sum / flow_l_s),
        }
    }

    /// The heat that the air gives off when it is cooled to `coldest_c`, with what condenses.
    fn heat_above_w(&self, coldest_c: f64) -> f64 {
        if self.temperature_c <= coldest_c {
            return 0.0;
        }
        let condensed_kg_kg = self
            .vapour_kg_kg
            .map_or(0.0, |vapour| (vapour - saturated_kg_kg(coldest_c)).max(0.0));
        let air_kg_s = self.flow_l_s / 1000.0 * air_density_kg_m3(FAN_AIR_C);
        air_kg_s
            * (AIR_HEAT_J_KGK * (self.temperature_c - coldest_c)
                + condensed_kg_kg * EVAPORATION_J_KG)
    }

    /// Its temperature when so much heat has been taken from it, down to `coldest_c` at most.
    fn cooled_by_c(&self, taken_w: f64, coldest_c: f64) -> f64 {
        let (mut low, mut high) = (coldest_c.min(self.temperature_c), self.temperature_c);
        for _ in 0..30 {
            let middle = f64::midpoint(low, high);
            if self.heat_above_w(middle) > taken_w {
                low = middle;
            } else {
                high = middle;
            }
        }
        high
    }
}

/// What heat pumps can take heat from during an hour.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sources {
    pub outdoor_c: f64,
    pub exhaust: ExhaustAir,
    /// From the boreholes. `None` when nobody has told how they are made, and the temperature
    /// is taken to be steady.
    pub brine_c: Option<f64>,
}

/// What heat pumps gave during an hour, in watts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Delivered {
    pub hot_water_w: f64,
    pub heating_w: f64,
    pub electricity_w: f64,
    /// The heat that came out of the ground, and out of the exhaust air.
    pub from_ground_w: f64,
    pub from_exhaust_w: f64,
}

/// What the pumps before one have left of the exhaust air.
#[derive(Clone, Copy)]
struct AirLeft {
    /// The temperature that the pump cools it from. Pumps that cool it equally far work side by
    /// side, and start from the same.
    starts_c: f64,
    taken_w: f64,
}

/// Runs a heat pump for hot water first and then for the radiators, within its capacity. Both are
/// needs in watts, with the temperature of the water.
fn run_heat_pump(
    pump: &HeatPump,
    sources: &Sources,
    air: AirLeft,
    hot_water: (f64, f64),
    heating: (f64, f64),
) -> Delivered {
    let (source_c, mut available_w) = match pump.source {
        HeatSource::OutdoorAir => (sources.outdoor_c, f64::INFINITY),
        HeatSource::Ground { brine_c } => (sources.brine_c.unwrap_or(brine_c), f64::INFINITY),
        HeatSource::ExhaustAir { coldest_c } => {
            let source_c = f64::midpoint(air.starts_c, coldest_c);
            (
                source_c,
                sources.exhaust.heat_above_w(coldest_c) - air.taken_w,
            )
        }
    };
    let capacity_w = pump.capacity_w(source_c);
    let mut free_share = 1.0;
    let mut electricity_w = 0.0;
    let mut deliver = |(need_w, sink_c): (f64, f64)| -> f64 {
        // The COP floor must not turn a stopped exhaust-air pump into a resistance heater.
        if available_w <= 0.0 {
            return 0.0;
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
        electricity_w += heat_w / cop;
        heat_w
    };
    let hot_water_w = if pump.makes_hot_water {
        deliver(hot_water)
    } else {
        0.0
    };
    let heating_w = deliver(heating);
    let taken_w = hot_water_w + heating_w - electricity_w;
    let taken_from = |is_source: bool| if is_source { taken_w } else { 0.0 };
    Delivered {
        hot_water_w,
        heating_w,
        electricity_w,
        from_ground_w: taken_from(matches!(pump.source, HeatSource::Ground { .. })),
        from_exhaust_w: taken_from(matches!(pump.source, HeatSource::ExhaustAir { .. })),
    }
}

/// Runs the heat pumps in order. Each gets what those before it have left.
pub fn run_heat_pumps(
    pumps: &[HeatPump],
    sources: &Sources,
    (water_w, water_c): (f64, f64),
    (heating_w, supply_c): (f64, f64),
) -> Delivered {
    let mut starts_c = sources.exhaust.temperature_c;
    let mut cooled_to_c: Option<f64> = None;
    pumps.iter().fold(Delivered::default(), |sum, pump| {
        let taken_w = sum.from_exhaust_w;
        if let HeatSource::ExhaustAir { coldest_c } = pump.source {
            if let Some(before_c) = cooled_to_c.filter(|before_c| *before_c != coldest_c) {
                starts_c = sources.exhaust.cooled_by_c(taken_w, before_c);
            }
            cooled_to_c = Some(cooled_to_c.map_or(coldest_c, |c| c.min(coldest_c)));
        }
        let one = run_heat_pump(
            pump,
            sources,
            AirLeft { starts_c, taken_w },
            (water_w - sum.hot_water_w, water_c),
            (heating_w - sum.heating_w, supply_c),
        );
        Delivered {
            hot_water_w: sum.hot_water_w + one.hot_water_w,
            heating_w: sum.heating_w + one.heating_w,
            electricity_w: sum.electricity_w + one.electricity_w,
            from_ground_w: sum.from_ground_w + one.from_ground_w,
            from_exhaust_w: sum.from_exhaust_w + one.from_exhaust_w,
        }
    })
}

/// Cooling for each unit of electricity. The share of the ideal process reached at the rating
/// point is kept in other weather.
fn chiller_cop(cop: f64, rated: Option<ChillerRating>, outdoor_c: f64) -> f64 {
    let Some(rated) = rated else {
        return cop;
    };
    let evaporates_c = rated.water_c - EVAPORATES_BELOW_WATER_K;
    let lift_k = |outdoor_c: f64| {
        (outdoor_c + CONDENSES_ABOVE_OUTDOORS_K - evaporates_c).max(SMALLEST_CHILLER_LIFT_K)
    };
    cop * lift_k(rated.outdoor_c) / lift_k(outdoor_c)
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

/// What an hour asks of the installations, before any of them has run.
struct Asked {
    /// The needs are filled in, and what the sun gives.
    hour: PlantHour,
    /// Hot water and circulation that the sun hasn't covered.
    water_w: f64,
    supply_c: f64,
    sources: Sources,
}

fn asked(project: &Project, climate: &Climate, simulation: &Simulation) -> Vec<Asked> {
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
                sun.irradiance(
                    weather,
                    orientation,
                    project.site.ground_reflectance,
                    &Outlook::OPEN,
                )
                .total_w_m2()
            };
            let from_array = |cells: &SolarCells| {
                cells.peak_power_w * radiation(cells.orientation) / 1000.0 * cells.performance_ratio
            };
            let mut result = PlantHour {
                space_heating_w: sum(ZoneHour::heat_need_w),
                hot_water_w: sum(|z| z.hot_water_w),
                circulation_w: plant.circulation_loss_w,
                cooling_w: sum(ZoneHour::cooling_need_w),
                fan_electricity_w: sum(|z| z.fan_electricity_w),
                auxiliary_electricity_w: plant.auxiliary_electricity_w,
                humidifier_electricity_w: sum(|z| z.steam_w),
                building_electricity_w: sum(|z| z.building_electricity_w),
                activity_electricity_w: sum(|z| z.activity_electricity_w),
                solar_cells_w: plant.solar_cells.iter().map(from_array).sum(),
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
            Asked {
                hour: result,
                water_w,
                supply_c: supply_temperature_c(plant, weather.temperature_c, coldest_c),
                sources: Sources {
                    outdoor_c: weather.temperature_c,
                    exhaust: ExhaustAir::mix(zones.iter().map(|z| ExhaustAir {
                        flow_l_s: z.exhaust_air_l_s,
                        temperature_c: z.exhaust_leaves_c,
                        vapour_kg_kg: z.exhaust_vapour_kg_kg,
                    })),
                    brine_c: None,
                },
            }
        })
        .collect()
}

/// The boreholes during one hour: their fluid when nothing is taken, and how it answers.
#[derive(Clone, Copy)]
struct Ground {
    unloaded_c: f64,
    cooling_k_w: f64,
}

/// What the free cooling gives. Heat led into the ground must not warm the fluid past the limit.
fn free_cooling_w(
    cooling: &FreeCooling,
    need_w: f64,
    outdoor_c: f64,
    ground: Option<Ground>,
) -> f64 {
    let reaches_w = match (cooling.source, ground) {
        (FreeCoolingSource::OutdoorAir, _) if outdoor_c < cooling.warmest_source_c => f64::INFINITY,
        (FreeCoolingSource::Boreholes, Some(ground)) => {
            (cooling.warmest_source_c - ground.unloaded_c) / ground.cooling_k_w
        }
        _ => 0.0,
    };
    need_w.min(cooling.max_power_w).min(reaches_w).max(0.0)
}

/// Runs the heat pumps with the temperature that the ground gets from what they take. Returns the
/// temperature of the brine that enters them too.
fn run_from_boreholes(
    plant: &Plant,
    asked: &Asked,
    ground: Ground,
    led_down_w: f64,
) -> (Delivered, f64) {
    let from_ground = |pump: &&HeatPump| matches!(pump.source, HeatSource::Ground { .. });
    let pumps = plant.heat_pumps.iter().filter(from_ground);
    let rated_w: f64 = pumps
        .map(|pump| pump.rated_heat_w * (1.0 - 1.0 / pump.rated_cop))
        .sum();
    let mut taken_w = 0.0;
    let brine_c = |taken_w: f64| {
        let fluid_c = ground.unloaded_c - ground.cooling_k_w * (taken_w - led_down_w);
        // The fluid is warmest on its way into the pumps.
        let load = if rated_w > 0.0 {
            taken_w / rated_w
        } else {
            0.0
        };
        fluid_c + load * BRINE_SPREAD_K / 2.0
    };
    let mut delivered = Delivered::default();
    // The pumps take less from a colder ground, so the answer lies between what has been tried.
    let (mut least_w, mut most_w) = (0.0, f64::INFINITY);
    for step in 0..MOST_BRINE_STEPS {
        let sources = Sources {
            brine_c: Some(brine_c(taken_w)),
            ..asked.sources
        };
        delivered = run_heat_pumps(
            &plant.heat_pumps,
            &sources,
            (asked.water_w, plant.hot_water_c),
            (asked.hour.space_heating_w, asked.supply_c),
        );
        let next_w = delivered.from_ground_w;
        if (next_w - taken_w).abs() * ground.cooling_k_w < SETTLED_BRINE_K {
            taken_w = next_w;
            break;
        }
        if next_w > taken_w {
            least_w = taken_w;
        } else {
            most_w = taken_w;
        }
        taken_w = if step < FREE_BRINE_STEPS && next_w > least_w && next_w < most_w {
            next_w
        } else if most_w.is_finite() {
            f64::midpoint(least_w, most_w)
        } else {
            next_w
        };
    }
    (delivered, brine_c(taken_w))
}

/// Lets the installations deliver what an hour asks for.
fn deliver(plant: &Plant, asked: &Asked, ground: Option<Ground>) -> PlantHour {
    let mut result = asked.hour;
    let outdoor_c = asked.sources.outdoor_c;
    if let Some(cooling) = &plant.free_cooling {
        result.free_cooling_w = free_cooling_w(cooling, result.cooling_w, outdoor_c, ground);
        result.free_cooling_electricity_w = result.free_cooling_w / cooling.cop;
    }
    let left_w = result.cooling_w - result.free_cooling_w;
    result.cooling_energy_w = match plant.cooling {
        Some(CoolingSource::Chiller { cop, rated }) => left_w / chiller_cop(cop, rated, outdoor_c),
        Some(CoolingSource::DistrictCooling) => left_w,
        // Validation rules out both room cooling and an active cooling coil here.
        None => 0.0,
    };

    let delivered = if let Some(ground) = ground {
        let (delivered, brine_c) =
            run_from_boreholes(plant, asked, ground, led_into_ground_w(plant, &result));
        result.brine_c = Some(brine_c);
        delivered
    } else {
        run_heat_pumps(
            &plant.heat_pumps,
            &asked.sources,
            (asked.water_w, plant.hot_water_c),
            (result.space_heating_w, asked.supply_c),
        )
    };
    result.heat_pump_heat_w = delivered.hot_water_w + delivered.heating_w;
    result.heat_pump_electricity_w = delivered.electricity_w;
    result.from_ground_w = delivered.from_ground_w;
    let heat_left_w = asked.water_w + result.space_heating_w - result.heat_pump_heat_w;
    result.boiler_heat_w = heat_left_w.max(0.0);
    result.boiler_energy_w = result.boiler_heat_w / plant.boiler.efficiency;
    result
}

fn led_into_ground_w(plant: &Plant, hour: &PlantHour) -> f64 {
    let leads_down = |cooling: FreeCooling| cooling.source == FreeCoolingSource::Boreholes;
    if plant.free_cooling.is_some_and(leads_down) {
        hour.free_cooling_w
    } else {
        0.0
    }
}

/// Hands out the solar electricity of every hour: to the building first, then to the activity in
/// it, then to the battery. The rest is sold.
fn use_solar_cells(plant: &Plant, hours: &mut [PlantHour]) {
    let mut stored_wh = 0.0;
    for hour in hours {
        let building_w = hour.building_electricity_need_w(plant);
        let activity_w = hour.activity_electricity_w;
        hour.solar_cells_used_w = hour.solar_cells_w.min(building_w);
        let left_w = hour.solar_cells_w - hour.solar_cells_used_w;
        hour.solar_cells_activity_w = left_w.min(activity_w);
        hour.solar_cells_sold_w = left_w - hour.solar_cells_activity_w;
        let Some(battery) = plant.battery else {
            continue;
        };
        let room_w = (battery.capacity_wh - stored_wh) / battery.efficiency;
        let charged_w = hour.solar_cells_sold_w.min(battery.max_power_w).min(room_w);
        hour.solar_cells_sold_w -= charged_w;
        stored_wh += charged_w * battery.efficiency;
        // There is nothing left to cover in an hour that has electricity to store.
        let mut ready_w = f64::min(battery.max_power_w, stored_wh);
        for (need_w, covered_w) in [
            (building_w, &mut hour.solar_cells_used_w),
            (activity_w, &mut hour.solar_cells_activity_w),
        ] {
            let given_w = ready_w.min(need_w - *covered_w);
            *covered_w += given_w;
            ready_w -= given_w;
            stored_wh -= given_w;
        }
    }
}

pub fn run_plant(project: &Project, climate: &Climate, simulation: &Simulation) -> Vec<PlantHour> {
    let plant = &project.plant;
    let asked = asked(project, climate, simulation);
    let mut hours: Vec<PlantHour> = Vec::new();
    if let Some(boreholes) = &plant.boreholes {
        let mut field = Field::new(boreholes);
        // Every turn takes the one before as last year, until the year repeats itself.
        for _ in 0..MOST_TURNS {
            let turn: Vec<PlantHour> = asked
                .iter()
                .enumerate()
                .map(|(hour, asked)| {
                    let ground = Ground {
                        unloaded_c: field.unloaded_c(hour),
                        cooling_k_w: field.cooling_k_w(),
                    };
                    let result = deliver(plant, asked, Some(ground));
                    field.take(
                        hour,
                        result.from_ground_w - led_into_ground_w(plant, &result),
                    );
                    result
                })
                .collect();
            let moved_k = |(before, after): (&PlantHour, &PlantHour)| {
                before
                    .brine_c
                    .zip(after.brine_c)
                    .map(|(a, b)| (a - b).abs())
            };
            let most_k = hours.iter().zip(&turn).filter_map(moved_k);
            let has_settled = !hours.is_empty() && most_k.fold(0.0, f64::max) < SETTLED_YEAR_K;
            hours = turn;
            if has_settled {
                break;
            }
        }
    } else {
        hours.extend(asked.iter().map(|asked| deliver(plant, asked, None)));
    }
    use_solar_cells(plant, &mut hours);
    hours
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Battery;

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

    fn run(pumps: &[HeatPump], exhaust: ExhaustAir, water_w: f64, heating_w: f64) -> Delivered {
        let sources = Sources {
            exhaust,
            ..Default::default()
        };
        run_heat_pumps(pumps, &sources, (water_w, 55.0), (heating_w, 35.0))
    }

    fn indoor_air(flow_l_s: f64) -> ExhaustAir {
        ExhaustAir {
            flow_l_s,
            temperature_c: 21.0,
            vapour_kg_kg: None,
        }
    }

    #[test]
    fn hot_water_comes_first_and_the_capacity_is_shared() {
        let given = run(&[pump(GROUND)], ExhaustAir::default(), 2000.0, 9000.0);
        assert_eq!(given.hot_water_w, 2000.0);
        assert!((given.heating_w - 4000.0).abs() < 1e-6);
        assert!(given.electricity_w > 6000.0 / 4.0);
        assert!((given.from_ground_w + given.electricity_w - 6000.0).abs() < 1e-6);
        assert_eq!(given.from_exhaust_w, 0.0);
    }

    #[test]
    fn an_exhaust_air_pump_is_limited_by_the_air_it_gets() {
        let pumps = [pump(HeatSource::ExhaustAir { coldest_c: 5.0 })];
        let run = |flow_l_s| run(&pumps, indoor_air(flow_l_s), 0.0, 9000.0);
        assert_eq!(run(0.0).heating_w, 0.0);
        let given = run(50.0);
        let from_air = 0.050 * air_density_kg_m3(FAN_AIR_C) * AIR_HEAT_J_KGK * 16.0;
        assert!((given.heating_w - given.electricity_w - from_air).abs() < 1e-6);
        assert!((given.from_exhaust_w - from_air).abs() < 1e-6);
    }

    #[test]
    fn a_pump_without_hot_water_leaves_it_to_the_boiler() {
        let pump = HeatPump {
            makes_hot_water: false,
            ..pump(GROUND)
        };
        let given = run(&[pump], ExhaustAir::default(), 2000.0, 1000.0);
        assert_eq!((given.hot_water_w, given.heating_w), (0.0, 1000.0));
    }

    #[test]
    fn the_next_pump_starts_where_the_first_ends() {
        let small = HeatPump {
            rated_heat_w: 1000.0,
            ..pump(GROUND)
        };
        let pumps = [pump(GROUND), small];
        let alone = run(&pumps[..1], ExhaustAir::default(), 2000.0, 3000.0);
        assert_eq!(run(&pumps, ExhaustAir::default(), 2000.0, 3000.0), alone);
        let both = run(&pumps, ExhaustAir::default(), 2000.0, 9000.0);
        assert!((both.hot_water_w + both.heating_w - 7000.0).abs() < 1e-6);
        // The larger one first or last gives the same heat, but the first one makes the hot water.
        let turned = run(
            &[pumps[1].clone(), pumps[0].clone()],
            ExhaustAir::default(),
            2000.0,
            9000.0,
        );
        assert!((turned.hot_water_w + turned.heating_w - 7000.0).abs() < 1e-6);
    }

    #[test]
    fn two_exhaust_air_pumps_share_the_air() {
        let pumps = [
            pump(HeatSource::ExhaustAir { coldest_c: 5.0 }),
            pump(HeatSource::ExhaustAir { coldest_c: 5.0 }),
        ];
        let one = run(&pumps[..1], indoor_air(50.0), 0.0, 9000.0);
        let two = run(&pumps, indoor_air(50.0), 0.0, 9000.0);
        assert!((one.from_exhaust_w - two.from_exhaust_w).abs() < 1e-6);
        // The second only gets something when it can cool the air further.
        let colder = [
            pumps[0].clone(),
            pump(HeatSource::ExhaustAir { coldest_c: 0.0 }),
        ];
        let more = run(&colder, indoor_air(50.0), 0.0, 9000.0);
        assert!((more.from_exhaust_w / one.from_exhaust_w - 21.0 / 16.0).abs() < 1e-6);
    }

    #[test]
    fn a_pump_that_cools_the_air_further_starts_with_the_air_it_gets() {
        let pumps = [10.0, 0.0].map(|coldest_c| pump(HeatSource::ExhaustAir { coldest_c }));
        let first = run(&pumps[..1], indoor_air(100.0), 0.0, 9000.0);
        let both = run(&pumps, indoor_air(100.0), 0.0, 9000.0);
        let second_w = both.heating_w - first.heating_w;
        let electricity_w = both.electricity_w - first.electricity_w;
        assert!((second_w / electricity_w - pumps[1].cop(5.0, 35.0)).abs() < 1e-3);
        // When the first has little to do, the air is still warm.
        let small = HeatPump {
            rated_heat_w: 100.0,
            ..pumps[0].clone()
        };
        let both = run(&[small, pumps[1].clone()], indoor_air(100.0), 0.0, 9000.0);
        assert!(both.electricity_w < 9000.0 / pumps[1].cop(9.9, 35.0));
        // Humid air stays warmer, as it gives off the heat of what condenses too.
        let humid = ExhaustAir {
            vapour_kg_kg: Some(0.010),
            ..indoor_air(100.0)
        };
        let dry_c = indoor_air(100.0).cooled_by_c(2000.0, -5.0);
        assert!(humid.cooled_by_c(2000.0, -5.0) > dry_c + 1.0);
        assert!((humid.heat_above_w(humid.cooled_by_c(2000.0, -5.0)) - 2000.0).abs() < 0.1);
    }

    #[test]
    fn boreholes_that_are_far_too_short_still_get_one_answer() {
        let mut plant = crate::library::example_house().plant;
        plant.heat_pumps = vec![HeatPump {
            rated_heat_w: 12_000.0,
            ..pump(GROUND)
        }];
        let asked = Asked {
            hour: PlantHour {
                space_heating_w: 15_000.0,
                ..PlantHour::default()
            },
            water_w: 0.0,
            supply_c: 35.0,
            sources: Sources::default(),
        };
        for cooling_k_w in [0.0005, 0.003, 0.006, 0.012, 0.025] {
            let ground = Ground {
                unloaded_c: 8.0,
                cooling_k_w,
            };
            let (given, brine_c) = run_from_boreholes(&plant, &asked, ground, 0.0);
            let sources = Sources {
                brine_c: Some(brine_c),
                ..asked.sources
            };
            let needs = ((0.0, 55.0), (15_000.0, 35.0));
            let again = run_heat_pumps(&plant.heat_pumps, &sources, needs.0, needs.1);
            let moved_k = (again.from_ground_w - given.from_ground_w).abs() * cooling_k_w;
            assert!(moved_k < 0.01, "{cooling_k_w}: {given:?} {again:?}");
        }
    }

    #[test]
    fn a_chiller_works_better_in_cool_weather() {
        let rated = Some(ChillerRating {
            outdoor_c: 35.0,
            water_c: 7.0,
        });
        assert_eq!(chiller_cop(3.0, None, 10.0), 3.0);
        assert!((chiller_cop(3.0, rated, 35.0) - 3.0).abs() < 1e-9);
        // From 43 K of lift to 28 K.
        assert!((chiller_cop(3.0, rated, 20.0) - 3.0 * 43.0 / 28.0).abs() < 1e-9);
        assert_eq!(chiller_cop(3.0, rated, 0.0), chiller_cop(3.0, rated, -20.0));
    }

    #[test]
    fn free_cooling_stops_at_its_limits() {
        let cooling = |source| FreeCooling {
            source,
            max_power_w: 5000.0,
            warmest_source_c: 14.0,
            cop: 20.0,
        };
        let outdoors = cooling(FreeCoolingSource::OutdoorAir);
        assert_eq!(free_cooling_w(&outdoors, 3000.0, 13.9, None), 3000.0);
        assert_eq!(free_cooling_w(&outdoors, 9000.0, 13.9, None), 5000.0);
        assert_eq!(free_cooling_w(&outdoors, 3000.0, 14.0, None), 0.0);

        let boreholes = cooling(FreeCoolingSource::Boreholes);
        let ground = |unloaded_c| {
            Some(Ground {
                unloaded_c,
                cooling_k_w: 0.001,
            })
        };
        assert_eq!(
            free_cooling_w(&boreholes, 3000.0, 30.0, ground(8.0)),
            3000.0
        );
        // Two degrees are left, which takes 2000 W.
        assert_eq!(
            free_cooling_w(&boreholes, 3000.0, 0.0, ground(12.0)),
            2000.0
        );
        assert_eq!(free_cooling_w(&boreholes, 3000.0, 0.0, ground(15.0)), 0.0);
        assert_eq!(free_cooling_w(&boreholes, 3000.0, 0.0, None), 0.0);
    }

    #[test]
    fn a_battery_moves_solar_electricity_to_the_evening() {
        let mut plant = crate::library::example_house().plant;
        let hour = |solar_cells_w, building_electricity_w, activity_electricity_w| PlantHour {
            solar_cells_w,
            building_electricity_w,
            activity_electricity_w,
            ..PlantHour::default()
        };
        // Two sunny hours, and then two dark ones.
        let day = [
            hour(4000.0, 500.0, 500.0),
            hour(4000.0, 500.0, 500.0),
            hour(0.0, 1500.0, 1000.0),
            hour(0.0, 1500.0, 1000.0),
        ];
        let run = |plant: &Plant| {
            let mut hours = day;
            use_solar_cells(plant, &mut hours);
            hours.map(|h| {
                [
                    h.solar_cells_used_w,
                    h.solar_cells_activity_w,
                    h.solar_cells_sold_w,
                ]
            })
        };
        let sunny = [500.0, 500.0, 3000.0];
        assert_eq!(run(&plant), [sunny, sunny, [0.0; 3], [0.0; 3]]);

        plant.battery = Some(Battery {
            capacity_wh: 3000.0,
            max_power_w: 2000.0,
            efficiency: 0.8,
        });
        // 2000 W goes in and 1600 Wh is kept. Then there is room for 1400 Wh, which takes 1750 W.
        assert_eq!(
            run(&plant),
            [
                [500.0, 500.0, 1000.0],
                [500.0, 500.0, 1250.0],
                [1500.0, 500.0, 0.0],
                [1000.0, 0.0, 0.0],
            ]
        );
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
