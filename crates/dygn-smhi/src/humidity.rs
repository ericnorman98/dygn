//! Vapour in the air at a place, from the dew point at the nearest station that has measured it.
//!
//! Few stations have measured it for as long as temperature, so each month can come from another
//! station. The vapour pressure is what is moved: it varies much less between two places than the
//! relative humidity, which follows the temperature of each.

use dygn_core::moist_air::saturation_pa;

use crate::client::{Client, Observation, Position, SmhiError};
use crate::series::interpolated;
use crate::stations::Measured;

pub struct Vapour<'a> {
    dew_point: Measured<'a>,
}

impl<'a> Vapour<'a> {
    pub fn new(client: &'a Client) -> Result<Self, SmhiError> {
        Ok(Self {
            dew_point: Measured::new(client, Observation::DewPoint)?,
        })
    }

    /// Vapour pressure in every hour of a month, in Pa, and the station it was measured at.
    pub fn month_pa(
        &self,
        place: Position,
        year: i32,
        month: u32,
    ) -> Result<(Vec<f64>, u32), SmhiError> {
        let (dew_points_c, station) = self.dew_point.month(place, year, month, interpolated)?;
        Ok((
            dew_points_c.into_iter().map(saturation_pa).collect(),
            station,
        ))
    }
}

/// Relative humidity from 0 to 1 at a place with this temperature. Never above saturation.
pub fn relative_humidity(vapour_pa: f64, temperature_c: f64) -> f64 {
    (vapour_pa / saturation_pa(temperature_c)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn air_at_its_dew_point_is_saturated_and_warmer_air_is_drier() {
        assert!((relative_humidity(saturation_pa(5.0), 5.0) - 1.0).abs() < 1e-12);
        assert!((relative_humidity(saturation_pa(5.0), 20.0) - 0.373).abs() < 0.001);
        // The place can be colder than the station that measured.
        assert_eq!(relative_humidity(saturation_pa(5.0), 3.0), 1.0);
    }
}
