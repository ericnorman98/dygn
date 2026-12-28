//! The year's energy balance and key figures, added up from the hours.

use crate::climate::Climate;
use crate::model::{CoolingSource, EnergyCarrier, Plant, Project};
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

    pub heat_pump_electricity: f64,
    pub boiler_electricity: f64,
    pub chiller_electricity: f64,
    pub fan_electricity: f64,
    pub auxiliary_electricity: f64,
    pub solar_cells: f64,
    pub solar_cells_used: f64,
}

/// Bought energy per carrier, in kWh.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bought {
    /// Energy for the building, sorted by carrier.
    pub building: Vec<(EnergyCarrier, f64)>,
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
            (&mut self.cooling, z.cooling_w + z.coil_cooling_w),
            (&mut self.solar, z.solar_w),
            (&mut self.people, z.people_w),
            (&mut self.activity_electricity, z.activity_electricity_w),
            (&mut self.building_electricity, z.building_electricity_w),
            (&mut self.recovered, z.recovered_w),
            (&mut self.fan_heat, z.supply_fan_heat_w),
            (&mut self.space_heating, z.heating_w + z.coil_heating_w),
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
            (&mut self.fan_electricity, p.fan_electricity_w),
            (&mut self.auxiliary_electricity, p.auxiliary_electricity_w),
            (&mut self.solar_cells, p.solar_cells_w),
            (&mut self.solar_cells_used, p.solar_cells_used_w),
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
    }
}

fn bought(project: &Project, hours: &[PlantHour]) -> Bought {
    let plant = &project.plant;
    let kwh = |value: &dyn Fn(&PlantHour) -> f64| hours.iter().map(value).sum::<f64>() / 1000.0;
    let mut building = vec![(
        EnergyCarrier::Electricity,
        kwh(&|p| p.building_electricity_need_w(plant) - p.solar_cells_used_w),
    )];
    if plant.boiler.carrier != EnergyCarrier::Electricity {
        building.push((plant.boiler.carrier, kwh(&|p| p.boiler_energy_w)));
    }
    if plant.cooling == Some(CoolingSource::DistrictCooling) {
        building.push((EnergyCarrier::DistrictCooling, kwh(&|p| p.cooling_energy_w)));
    }
    building.sort_by_key(|(carrier, _)| *carrier);
    Bought {
        building,
        activity_electricity: kwh(&|p| p.activity_electricity_w),
    }
}

/// Simulates the building and its installations and adds up the year.
pub fn calculate(project: &Project, climate: &Climate) -> Result<Results, SimulationError> {
    let simulation = simulate(project, climate)?;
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
    Ok(Results {
        bought: bought(project, &plant),
        floor_area_m2: project.floor_area_m2(),
        simulation,
        plant,
        months,
        year,
    })
}
