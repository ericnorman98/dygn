//! Where the sun is, and how much of its radiation reaches a surface.

use std::f64::consts::PI;

use serde::{Deserialize, Serialize};

use crate::climate::{Climate, Weather};

const SOLAR_CONSTANT_W_M2: f64 = 1361.0;
/// Below this height the direct beam is weak and its angle badly known.
const LOWEST_USED_ALTITUDE_RAD: f64 = 0.01;

/// Which way a surface faces.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Orientation {
    /// Clockwise from north: 90 is east, 180 south.
    pub azimuth_deg: f64,
    /// 0 is a flat roof, 90 a wall, 180 a floor over open air.
    pub tilt_deg: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct SunPosition {
    pub altitude_rad: f64,
    /// Clockwise from north.
    pub azimuth_rad: f64,
    extraterrestrial_normal_w_m2: f64,
}

/// Radiation on a surface, split by where it comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Irradiance {
    pub beam_w_m2: f64,
    pub diffuse_w_m2: f64,
    pub cos_incidence: f64,
}

impl Irradiance {
    pub fn total_w_m2(&self) -> f64 {
        self.beam_w_m2 + self.diffuse_w_m2
    }
}

impl SunPosition {
    pub fn at(climate: &Climate, hour_of_year: usize) -> Self {
        let day = (hour_of_year / 24) as f64;
        let clock_h = (hour_of_year % 24) as f64;
        // Spencer's series for the declination and the equation of time.
        let g = 2.0 * PI * (day + (clock_h - 12.0) / 24.0) / 365.0;
        let declination = 0.006_918 - 0.399_912 * g.cos() + 0.070_257 * g.sin()
            - 0.006_758 * (2.0 * g).cos()
            + 0.000_907 * (2.0 * g).sin()
            - 0.002_697 * (3.0 * g).cos()
            + 0.001_48 * (3.0 * g).sin();
        let equation_of_time_h = 229.18 / 60.0
            * (0.000_075 + 0.001_868 * g.cos()
                - 0.032_077 * g.sin()
                - 0.014_615 * (2.0 * g).cos()
                - 0.040_849 * (2.0 * g).sin());
        let solar_h =
            clock_h - climate.utc_offset_h + climate.longitude_deg / 15.0 + equation_of_time_h;
        let hour_angle = (solar_h - 12.0) * PI / 12.0;
        let latitude = climate.latitude_deg.to_radians();

        let sin_altitude = latitude.sin() * declination.sin()
            + latitude.cos() * declination.cos() * hour_angle.cos();
        let azimuth_from_south = hour_angle
            .sin()
            .atan2(hour_angle.cos() * latitude.sin() - declination.tan() * latitude.cos());
        Self {
            altitude_rad: sin_altitude.clamp(-1.0, 1.0).asin(),
            azimuth_rad: azimuth_from_south + PI,
            extraterrestrial_normal_w_m2: SOLAR_CONSTANT_W_M2 * (1.0 + 0.033 * g.cos()),
        }
    }

    pub fn is_up(&self) -> bool {
        self.altitude_rad > LOWEST_USED_ALTITUDE_RAD
    }

    fn cos_incidence(&self, surface: Orientation) -> f64 {
        let tilt = surface.tilt_deg.to_radians();
        let azimuth = surface.azimuth_deg.to_radians();
        self.altitude_rad.sin() * tilt.cos()
            + self.altitude_rad.cos() * tilt.sin() * (self.azimuth_rad - azimuth).cos()
    }

    /// Radiation on a surface with the Hay-Davies sky. `horizon_deg` is the height of what stands
    /// in front of the surface: it hides the sun below it and that part of the sky.
    pub fn irradiance(
        &self,
        weather: &Weather,
        surface: Orientation,
        ground_reflectance: f64,
        horizon_deg: f64,
    ) -> Irradiance {
        let global = weather.global_horizontal_w_m2.max(0.0);
        let sin_altitude = self.altitude_rad.sin();
        let beam_normal = if self.is_up() {
            weather.direct_normal_w_m2.clamp(0.0, global / sin_altitude)
        } else {
            0.0
        };
        let diffuse_horizontal = (global - beam_normal * sin_altitude).max(0.0);
        let sunlit = self.altitude_rad.to_degrees() > horizon_deg;
        let cos_incidence = if self.is_up() {
            self.cos_incidence(surface).max(0.0)
        } else {
            0.0
        };

        let around_sun_share = beam_normal / self.extraterrestrial_normal_w_m2;
        let around_sun = if self.is_up() && sunlit {
            diffuse_horizontal * around_sun_share * cos_incidence / sin_altitude.max(0.05)
        } else {
            0.0
        };
        let cos_tilt = surface.tilt_deg.to_radians().cos();
        let hidden_sky = horizon_deg.max(0.0).to_radians().sin();
        let sky = diffuse_horizontal
            * (1.0 - around_sun_share)
            * f64::midpoint(1.0, cos_tilt)
            * (1.0 - hidden_sky);
        let ground = global * ground_reflectance * f64::midpoint(1.0, -cos_tilt);
        Irradiance {
            beam_w_m2: if sunlit {
                beam_normal * cos_incidence
            } else {
                0.0
            },
            diffuse_w_m2: around_sun + sky + ground,
            cos_incidence,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FLAT: Orientation = Orientation {
        azimuth_deg: 180.0,
        tilt_deg: 0.0,
    };
    const SOUTH: Orientation = Orientation {
        azimuth_deg: 180.0,
        tilt_deg: 90.0,
    };
    const NORTH: Orientation = Orientation {
        azimuth_deg: 0.0,
        tilt_deg: 90.0,
    };

    /// On the time zone's own meridian the clock shows solar time, but for the equation of time.
    fn climate(latitude_deg: f64) -> Climate {
        Climate {
            name: String::new(),
            source: String::new(),
            latitude_deg,
            longitude_deg: 15.0,
            utc_offset_h: 1.0,
            actual_year: None,
            hours: Vec::new(),
        }
    }

    fn weather(global: f64, direct: f64) -> Weather {
        Weather {
            temperature_c: 0.0,
            wind_speed_m_s: 0.0,
            wind_direction_deg: 0.0,
            global_horizontal_w_m2: global,
            direct_normal_w_m2: direct,
            relative_humidity: None,
        }
    }

    const MIDSUMMER_NOON: usize = 171 * 24 + 12;
    const MIDWINTER_NOON: usize = 354 * 24 + 12;

    #[test]
    fn noon_height_follows_latitude_and_season() {
        let summer = SunPosition::at(&climate(60.0), MIDSUMMER_NOON);
        assert!((summer.altitude_rad.to_degrees() - 53.4).abs() < 0.2);
        assert!((summer.azimuth_rad.to_degrees() - 180.0).abs() < 2.0);
        let winter = SunPosition::at(&climate(60.0), MIDWINTER_NOON);
        assert!((winter.altitude_rad.to_degrees() - 6.6).abs() < 0.2);
    }

    #[test]
    fn the_sun_rises_in_the_east_and_is_down_at_midnight() {
        let morning = SunPosition::at(&climate(57.0), 80 * 24 + 7);
        assert!((90.0..110.0).contains(&morning.azimuth_rad.to_degrees()));
        assert!(!SunPosition::at(&climate(57.0), MIDSUMMER_NOON - 12).is_up());
        // North of the polar circle it stays up at midsummer.
        assert!(SunPosition::at(&climate(67.8), MIDSUMMER_NOON - 12).is_up());
    }

    #[test]
    fn a_flat_surface_gets_the_measured_global_radiation() {
        let sun = SunPosition::at(&climate(57.0), MIDSUMMER_NOON);
        for (global, direct) in [(800.0, 700.0), (300.0, 0.0)] {
            let total = sun
                .irradiance(&weather(global, direct), FLAT, 0.2, 0.0)
                .total_w_m2();
            assert!((total - global).abs() < 1e-6, "{total}");
        }
    }

    #[test]
    fn a_north_wall_gets_no_beam_at_noon_and_a_south_wall_does() {
        let sun = SunPosition::at(&climate(57.0), MIDWINTER_NOON);
        let clear = weather(120.0, 500.0);
        assert_eq!(sun.irradiance(&clear, NORTH, 0.2, 0.0).beam_w_m2, 0.0);
        assert!(sun.irradiance(&clear, SOUTH, 0.2, 0.0).beam_w_m2 > 450.0);
    }

    #[test]
    fn a_high_horizon_hides_the_low_sun_and_part_of_the_sky() {
        let sun = SunPosition::at(&climate(57.0), MIDWINTER_NOON);
        let clear = weather(120.0, 500.0);
        let open = sun.irradiance(&clear, SOUTH, 0.2, 0.0);
        let hidden = sun.irradiance(&clear, SOUTH, 0.2, 20.0);
        assert_eq!(hidden.beam_w_m2, 0.0);
        assert!(hidden.diffuse_w_m2 < open.diffuse_w_m2);
    }

    #[test]
    fn a_beam_stronger_than_the_global_radiation_is_not_believed() {
        let sun = SunPosition::at(&climate(57.0), MIDWINTER_NOON);
        let total = sun
            .irradiance(&weather(50.0, 900.0), FLAT, 0.0, 0.0)
            .total_w_m2();
        assert!((total - 50.0).abs() < 1e-6);
    }
}
