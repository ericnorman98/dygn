//! What the bought energy costs during a year.

use crate::MONTH_DAYS;
use crate::model::{EnergyCarrier, Plant, Prices};
use crate::results::{bought_w, carriers};
use crate::systems::PlantHour;

#[derive(Clone, Debug, PartialEq)]
pub struct Cost {
    pub carrier: EnergyCarrier,
    pub energy_kwh: f64,
    /// `None` when the project doesn't tell what the carrier costs.
    pub price: Option<Charges>,
}

/// In kronor during the year.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Charges {
    pub energy_kr: f64,
    pub power_kr: f64,
    pub fixed_kr: f64,
}

impl Charges {
    pub fn total_kr(&self) -> f64 {
        self.energy_kr + self.power_kr + self.fixed_kr
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Costs {
    /// What is bought, also for the activity in the building.
    pub carriers: Vec<Cost>,
    /// Income from the electricity of the solar cells that is sold.
    pub sold_kr: f64,
}

impl Costs {
    /// `None` when something is bought whose price isn't known.
    pub fn total_kr(&self) -> Option<f64> {
        let costs = self.carriers.iter();
        let bought: Option<f64> = costs.map(|cost| Some(cost.price?.total_kr())).sum();
        Some(bought? - self.sold_kr)
    }
}

/// The highest power of each month, added up.
fn monthly_peaks_kw(plant: &Plant, hours: &[PlantHour], carrier: EnergyCarrier) -> f64 {
    let mut start = 0;
    let peaks = MONTH_DAYS.map(|days| {
        let month = start..start + days * 24;
        start = month.end;
        let powers = hours[month]
            .iter()
            .map(|hour| bought_w(plant, hour, carrier));
        powers.fold(0.0, f64::max)
    });
    peaks.iter().sum::<f64>() / 1000.0
}

pub(crate) fn costs(plant: &Plant, prices: &Prices, hours: &[PlantHour]) -> Costs {
    let carriers = carriers(plant).into_iter().map(|carrier| {
        let bought = hours.iter().map(|hour| bought_w(plant, hour, carrier));
        let energy_kwh = bought.sum::<f64>() / 1000.0;
        let price = prices
            .carriers
            .iter()
            .find(|price| price.carrier == carrier);
        Cost {
            carrier,
            energy_kwh,
            price: price.map(|price| Charges {
                energy_kr: energy_kwh * price.energy_kr_kwh,
                power_kr: monthly_peaks_kw(plant, hours, carrier) * price.power_kr_kw_month,
                fixed_kr: price.fixed_kr_year,
            }),
        }
    });
    let sold_kwh = hours
        .iter()
        .map(|hour| hour.solar_cells_sold_w)
        .sum::<f64>()
        / 1000.0;
    Costs {
        carriers: carriers.collect(),
        sold_kr: sold_kwh * prices.sold_electricity_kr_kwh,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::climate::Climate;
    use crate::library::example_house;
    use crate::model::{CoolingSource, Price, SolarCells};
    use crate::results::calculate;
    use crate::solar::Orientation;

    fn price(carrier: EnergyCarrier) -> Price {
        Price {
            carrier,
            energy_kr_kwh: 1.5,
            power_kr_kw_month: 0.0,
            fixed_kr_year: 0.0,
        }
    }

    #[test]
    fn the_cost_follows_what_is_bought_and_sold() {
        let climate = Climate::from_library("goteborg").unwrap();
        let mut project = example_house();
        assert_eq!(calculate(&project, &climate).unwrap().costs, None);
        project.plant.solar_cells.push(SolarCells {
            peak_power_w: 5000.0,
            orientation: Orientation {
                azimuth_deg: 180.0,
                tilt_deg: 30.0,
            },
            performance_ratio: 0.85,
        });
        project.prices = Some(Prices {
            carriers: vec![Price {
                power_kr_kw_month: 50.0,
                fixed_kr_year: 3000.0,
                ..price(EnergyCarrier::Electricity)
            }],
            sold_electricity_kr_kwh: 0.5,
        });
        let results = calculate(&project, &climate).unwrap();
        let costs = results.costs.unwrap();
        let bought = results.bought.carrier(EnergyCarrier::Electricity)
            + results.bought.activity_electricity;
        assert_eq!(costs.carriers.len(), 1);
        let charges = costs.carriers[0].price.unwrap();
        assert!((charges.energy_kr - 1.5 * bought).abs() < 1e-6);
        assert_eq!(charges.fixed_kr, 3000.0);
        assert!((costs.sold_kr - 0.5 * results.year.solar_cells_sold).abs() < 1e-6);
        // Each month has a peak between its mean power and the highest of the year.
        let hourly = results.plant.iter();
        let highest = hourly
            .map(|hour| bought_w(&project.plant, hour, EnergyCarrier::Electricity))
            .fold(0.0, f64::max);
        let mean_kw = bought / crate::HOURS_PER_YEAR as f64;
        assert!(charges.power_kr > 50.0 * 12.0 * mean_kw);
        assert!(charges.power_kr <= 50.0 * 12.0 * highest / 1000.0);
        let total = charges.total_kr() - costs.sold_kr;
        assert!((costs.total_kr().unwrap() - total).abs() < 1e-9);
    }

    #[test]
    fn a_missing_price_leaves_the_total_open() {
        let climate = Climate::from_library("goteborg").unwrap();
        let mut project = example_house();
        project.operating_cases[0].cool_to_c = Some(24.0);
        project.plant.cooling = Some(CoolingSource::DistrictCooling);
        let mut prices = Prices {
            carriers: vec![price(EnergyCarrier::Electricity)],
            sold_electricity_kr_kwh: 0.0,
        };
        project.prices = Some(prices.clone());
        let costs = calculate(&project, &climate).unwrap().costs.unwrap();
        assert_eq!(costs.carriers.len(), 2);
        assert_eq!(costs.total_kr(), None);
        prices.carriers.push(price(EnergyCarrier::DistrictCooling));
        project.prices = Some(prices);
        let costs = calculate(&project, &climate).unwrap().costs.unwrap();
        assert!(costs.total_kr().is_some());
    }
}
