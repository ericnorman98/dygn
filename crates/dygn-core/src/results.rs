//! The year's energy balance and key figures, added up from the hours.

use crate::climate::Climate;
use crate::comfort::{SolarLoad, dissatisfied, solar_load};
use crate::costs::{Costs, costs};
use crate::model::{CoolingSource, EnergyCarrier, Plant, Project};
use crate::resolve::resolved;
use crate::simulate::{Simulation, SimulationError, ZoneHour, simulate};
use crate::systems::{PlantHour, run_plant};

pub use crate::MONTH_DAYS;

/// Energy during a month or a year, in kWh.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Balance {
    pub transmission: f64,
    pub window_transmission: f64,
    pub ground: f64,
    pub infiltration: f64,
    pub airing: f64,
    pub ventilation: f64,
    pub hot_water: f64,
    pub circulation_loss: f64,
    pub cooling: f64,
    /// Heat that evaporated the water of the humidifiers.
    pub humidification: f64,

    pub solar: f64,
    pub people: f64,
    pub activity_electricity: f64,
    pub building_electricity: f64,
    pub recovered: f64,
    pub fan_heat: f64,
    pub space_heating: f64,
    pub solar_heat: f64,
    pub heat_pump_heat: f64,
    pub boiler_heat: f64,
    /// Heat that left the building's mass since the period began.
    pub from_storage: f64,
    /// Heat that vapour gave off when it turned to water in the cooling.
    pub condensation: f64,

    pub heat_pump_electricity: f64,
    pub boiler_electricity: f64,
    pub chiller_electricity: f64,
    /// Pumps and fans of the cooling that needs no compressor.
    pub free_cooling_electricity: f64,
    pub fan_electricity: f64,
    pub auxiliary_electricity: f64,
    pub humidifier_electricity: f64,
    pub solar_cells: f64,
    /// By the building itself, by the activity in it, and by others.
    pub solar_cells_used: f64,
    pub solar_cells_activity: f64,
    pub solar_cells_sold: f64,
}

/// Bought energy per carrier, in kWh.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bought {
    /// Energy for the building, sorted by carrier.
    pub building: Vec<(EnergyCarrier, f64)>,
    /// Without what the solar cells gave.
    pub activity_electricity: f64,
}

impl Bought {
    pub fn carrier(&self, carrier: EnergyCarrier) -> f64 {
        self.building
            .iter()
            .filter(|(c, _)| *c == carrier)
            .map(|(_, energy)| energy)
            .sum()
    }

    pub fn total(&self) -> f64 {
        self.building.iter().map(|(_, energy)| energy).sum()
    }
}

#[derive(Clone, Debug)]
pub struct Results {
    pub simulation: Simulation,
    pub plant: Vec<PlantHour>,
    pub months: [Balance; 12],
    pub year: Balance,
    pub bought: Bought,
    pub floor_area_m2: f64,
    /// For each zone, the share of people who are dissatisfied with the climate each hour. See
    /// `comfort::dissatisfied`.
    pub dissatisfied: Vec<Vec<Option<f64>>>,
    pub solar_loads: Vec<SolarLoad>,
    /// `None` without prices in the project.
    pub costs: Option<Costs>,
}

impl Results {
    /// How many hours more than this share of the people in a zone are dissatisfied with the
    /// climate. `None` when nobody's experience has been judged.
    pub fn hours_dissatisfied(&self, zone: usize, above: f64) -> Option<usize> {
        let judged = || self.dissatisfied[zone].iter().flatten();
        judged().next()?;
        Some(judged().filter(|share| **share > above).count())
    }

    /// The coldest that the brine enters the heat pumps. `None` without boreholes in the project.
    pub fn coldest_brine_c(&self) -> Option<f64> {
        self.plant
            .iter()
            .filter_map(|hour| hour.brine_c)
            .min_by(f64::total_cmp)
    }
}

impl Balance {
    fn add_zone(&mut self, z: &ZoneHour) {
        for (total, power_w) in [
            (&mut self.transmission, z.transmission_w),
            (&mut self.window_transmission, z.window_transmission_w),
            (&mut self.ground, z.ground_w),
            (&mut self.infiltration, z.infiltration_w),
            (&mut self.airing, z.airing_w),
            (&mut self.ventilation, z.ventilation_w),
            (&mut self.cooling, z.cooling_need_w()),
            (&mut self.humidification, z.steam_w + z.evaporated_w),
            (&mut self.condensation, z.condensed_w),
            (&mut self.solar, z.solar_w),
            (&mut self.people, z.people_w),
            (&mut self.activity_electricity, z.activity_electricity_w),
            (&mut self.building_electricity, z.building_electricity_w),
            (&mut self.recovered, z.recovered_w),
            (&mut self.fan_heat, z.supply_fan_heat_w),
            (&mut self.space_heating, z.heat_need_w()),
            (&mut self.from_storage, -z.stored_w),
        ] {
            *total += power_w / 1000.0;
        }
    }

    fn add_plant(&mut self, p: &PlantHour, plant: &Plant) {
        for (total, power_w) in [
            (&mut self.hot_water, p.hot_water_w),
            (
                &mut self.circulation_loss,
                p.circulation_w * (1.0 - plant.circulation_loss_useful_share),
            ),
            (&mut self.solar_heat, p.solar_heat_w),
            (&mut self.heat_pump_heat, p.heat_pump_heat_w),
            (&mut self.boiler_heat, p.boiler_heat_w),
            (&mut self.heat_pump_electricity, p.heat_pump_electricity_w),
            (&mut self.boiler_electricity, p.boiler_electricity_w(plant)),
            (
                &mut self.chiller_electricity,
                p.chiller_electricity_w(plant),
            ),
            (
                &mut self.free_cooling_electricity,
                p.free_cooling_electricity_w,
            ),
            (&mut self.fan_electricity, p.fan_electricity_w),
            (&mut self.auxiliary_electricity, p.auxiliary_electricity_w),
            (&mut self.humidifier_electricity, p.humidifier_electricity_w),
            (&mut self.solar_cells, p.solar_cells_w),
            (&mut self.solar_cells_used, p.solar_cells_used_w),
            (&mut self.solar_cells_activity, p.solar_cells_activity_w),
            (&mut self.solar_cells_sold, p.solar_cells_sold_w),
        ] {
            *total += power_w / 1000.0;
        }
    }

    /// Everything that carries heat out of the building.
    pub fn emitted(&self) -> f64 {
        self.transmission
            + self.window_transmission
            + self.ground
            + self.infiltration
            + self.airing
            + self.ventilation
            + self.hot_water
            + self.circulation_loss
            + self.cooling
            + self.humidification
    }

    /// Everything that brings heat in. Equal to `emitted` when nothing has gone missing.
    pub fn supplied(&self) -> f64 {
        self.solar
            + self.people
            + self.activity_electricity
            + self.building_electricity
            + self.recovered
            + self.fan_heat
            + self.solar_heat
            + self.heat_pump_heat
            + self.boiler_heat
            + self.from_storage
            + self.condensation
            + self.humidifier_electricity
    }
}

/// The energy carriers that the building uses.
pub(crate) fn carriers(plant: &Plant) -> Vec<EnergyCarrier> {
    let mut carriers = vec![EnergyCarrier::Electricity];
    if plant.boiler.carrier != EnergyCarrier::Electricity {
        carriers.push(plant.boiler.carrier);
    }
    if plant.cooling == Some(CoolingSource::DistrictCooling) {
        carriers.push(EnergyCarrier::DistrictCooling);
    }
    carriers.sort();
    carriers
}

/// What is bought of a carrier for the building itself.
fn bought_for_building_w(plant: &Plant, hour: &PlantHour, carrier: EnergyCarrier) -> f64 {
    if carrier == EnergyCarrier::Electricity {
        hour.building_electricity_need_w(plant) - hour.solar_cells_used_w
    } else if carrier == plant.boiler.carrier {
        hour.boiler_energy_w
    } else {
        hour.cooling_energy_w
    }
}

fn bought_for_activity_w(hour: &PlantHour) -> f64 {
    hour.activity_electricity_w - hour.solar_cells_activity_w
}

/// What is bought of a carrier, whoever uses it.
pub(crate) fn bought_w(plant: &Plant, hour: &PlantHour, carrier: EnergyCarrier) -> f64 {
    let activity_w = if carrier == EnergyCarrier::Electricity {
        bought_for_activity_w(hour)
    } else {
        0.0
    };
    bought_for_building_w(plant, hour, carrier) + activity_w
}

fn bought(plant: &Plant, hours: &[PlantHour]) -> Bought {
    let kwh = |value: &dyn Fn(&PlantHour) -> f64| hours.iter().map(value).sum::<f64>() / 1000.0;
    let building = carriers(plant).into_iter().map(|carrier| {
        let energy_kwh = kwh(&|hour| bought_for_building_w(plant, hour, carrier));
        (carrier, energy_kwh)
    });
    Bought {
        building: building.collect(),
        activity_electricity: kwh(&bought_for_activity_w),
    }
}

/// Simulates the building and its installations and adds up the year.
pub fn calculate(project: &Project, climate: &Climate) -> Result<Results, SimulationError> {
    let project = &resolved(project)?;
    let simulation = simulate(project, climate)?;
    Ok(add_up(project, climate, simulation))
}

/// Runs the installations for zones that have been simulated, and adds up the year.
pub(crate) fn add_up(project: &Project, climate: &Climate, simulation: Simulation) -> Results {
    let plant = run_plant(project, climate, &simulation);

    let mut months = [Balance::default(); 12];
    let mut year = Balance::default();
    let mut start = 0;
    for (month, days) in months.iter_mut().zip(MONTH_DAYS) {
        let hours = start..start + days * 24;
        start = hours.end;
        for balance in [month, &mut year] {
            for zone in &simulation.zones {
                zone[hours.clone()]
                    .iter()
                    .for_each(|hour| balance.add_zone(hour));
            }
            plant[hours.clone()]
                .iter()
                .for_each(|p| balance.add_plant(p, &project.plant));
        }
    }
    let zones = || project.zones.iter().zip(&simulation.zones);
    Results {
        bought: bought(&project.plant, &plant),
        dissatisfied: zones()
            .map(|(zone, hours)| dissatisfied(project, climate, zone, hours))
            .collect(),
        solar_loads: zones()
            .map(|(zone, hours)| solar_load(project, zone, hours))
            .collect(),
        costs: project
            .prices
            .as_ref()
            .map(|prices| costs(&project.plant, prices, &plant)),
        floor_area_m2: project.floor_area_m2(),
        simulation,
        plant,
        months,
        year,
    }
}
