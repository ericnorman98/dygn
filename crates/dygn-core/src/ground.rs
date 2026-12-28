//! Heat loss from a slab on ground, after SS-EN ISO 13370.

use std::f64::consts::PI;

const OUTER_WALL_THICKNESS_M: f64 = 0.3;
/// How deep the yearly temperature swing reaches in clay, sand or rock, roughly.
const PENETRATION_DEPTH_M: f64 = 3.2;
/// The ground is coldest about a month after the air.
const DELAY_H: f64 = 730.0;
const HOURS: f64 = 8760.0;

#[derive(Clone, Copy, Debug)]
pub struct GroundFloor {
    pub u_w_m2k: f64,
    /// Swing of the ground temperature as a share of the swing in the air.
    swing_share: f64,
}

/// The yearly swing of the outdoor temperature.
#[derive(Clone, Copy, Debug)]
pub struct YearlySwing {
    pub mean_c: f64,
    pub amplitude_k: f64,
    pub coldest_hour: f64,
}

impl YearlySwing {
    /// Fits one sine wave to the hourly temperatures.
    pub fn fit(temperatures_c: impl ExactSizeIterator<Item = f64>) -> Self {
        let count = temperatures_c.len() as f64;
        let (mut sum, mut cosine, mut sine) = (0.0, 0.0, 0.0);
        for (hour, temperature) in temperatures_c.enumerate() {
            let angle = 2.0 * PI * hour as f64 / count;
            sum += temperature;
            cosine += temperature * angle.cos();
            sine += temperature * angle.sin();
        }
        let (cosine, sine) = (2.0 * cosine / count, 2.0 * sine / count);
        Self {
            mean_c: sum / count,
            amplitude_k: cosine.hypot(sine),
            coldest_hour: (-sine).atan2(-cosine).rem_euclid(2.0 * PI) / (2.0 * PI) * HOURS,
        }
    }
}

impl GroundFloor {
    pub fn new(
        area_m2: f64,
        perimeter_m: f64,
        floor_resistance_m2k_w: f64,
        surface_resistances_m2k_w: f64,
        ground_conductivity_w_mk: f64,
    ) -> Self {
        let width = area_m2 / (0.5 * perimeter_m);
        let equivalent = OUTER_WALL_THICKNESS_M
            + ground_conductivity_w_mk * (floor_resistance_m2k_w + surface_resistances_m2k_w);
        let u_w_m2k = if equivalent < width {
            2.0 * ground_conductivity_w_mk / (PI * width + equivalent)
                * (PI * width / equivalent + 1.0).ln()
        } else {
            ground_conductivity_w_mk / (0.457 * width + equivalent)
        };
        let periodic_w_k = 0.37
            * perimeter_m
            * ground_conductivity_w_mk
            * (PENETRATION_DEPTH_M / equivalent + 1.0).ln();
        Self {
            u_w_m2k,
            // The standard's edge term has no limit for a narrow floor, but the ground never swings
            // more than the air above it.
            swing_share: (periodic_w_k / (u_w_m2k * area_m2)).min(1.0),
        }
    }

    /// The temperature that drives the heat through the floor.
    pub fn temperature_c(&self, swing: &YearlySwing, hour_of_year: usize) -> f64 {
        let angle = 2.0 * PI * (hour_of_year as f64 - swing.coldest_hour - DELAY_H) / HOURS;
        swing.mean_c - self.swing_share * swing.amplitude_k * angle.cos()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_swing_of_a_known_wave() {
        let coldest = 500.0;
        let wave: Vec<f64> = (0..8760)
            .map(|h| 7.0 - 9.0 * (2.0 * PI * (f64::from(h) - coldest) / HOURS).cos())
            .collect();
        let swing = YearlySwing::fit(wave.into_iter());
        assert!((swing.mean_c - 7.0).abs() < 1e-6);
        assert!((swing.amplitude_k - 9.0).abs() < 1e-6);
        assert!((swing.coldest_hour - coldest).abs() < 1e-3);
    }

    #[test]
    fn follows_the_formulas_of_the_standard() {
        // 10 x 10 m, poorly insulated: B' = 5 m, dt = 0.3 + 2.0 * (0.3 + 0.21) = 1.32 m.
        let poor = GroundFloor::new(100.0, 40.0, 0.3, 0.21, 2.0);
        let expected = 4.0 / (PI * 5.0 + 1.32) * (PI * 5.0 / 1.32 + 1.0).ln();
        assert!((poor.u_w_m2k - expected).abs() < 1e-9);
        // Well insulated: dt = 0.3 + 2.0 * (8.0 + 0.21) = 16.72 m, wider than the floor.
        let good = GroundFloor::new(100.0, 40.0, 8.0, 0.21, 2.0);
        assert!((good.u_w_m2k - 2.0 / (0.457 * 5.0 + 16.72)).abs() < 1e-9);
    }

    #[test]
    fn the_ground_is_coldest_after_the_air_and_swings_less() {
        let floor = GroundFloor::new(100.0, 40.0, 4.0, 0.21, 2.0);
        let swing = YearlySwing {
            mean_c: 7.0,
            amplitude_k: 9.0,
            coldest_hour: 400.0,
        };
        let coldest = floor.temperature_c(&swing, 1130);
        assert!(coldest < floor.temperature_c(&swing, 400));
        assert!(coldest > 7.0 - 9.0);
    }

    #[test]
    fn the_ground_never_swings_more_than_the_air() {
        let swing = YearlySwing {
            mean_c: 7.0,
            amplitude_k: 9.0,
            coldest_hour: 400.0,
        };
        // A strip along a facade, and an edge typed with two zeros too many.
        for (area_m2, perimeter_m) in [(20.0, 22.0), (80.0, 3600.0)] {
            let floor = GroundFloor::new(area_m2, perimeter_m, 8.0, 0.21, 2.0);
            for hour in 0..8760 {
                let ground = floor.temperature_c(&swing, hour);
                assert!((-2.001..=16.001).contains(&ground), "{ground}");
            }
        }
    }
}
