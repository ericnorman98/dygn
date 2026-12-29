//! Water vapour in air, at normal air pressure.

const AIR_PRESSURE_PA: f64 = 101_325.0;
/// Vapour never takes up more of the air than this, as it does when saturated at 82 °C. Hotter
/// rooms are mistakes in the project, and must not give impossible amounts of water.
const MOST_VAPOUR_PA: f64 = AIR_PRESSURE_PA / 2.0;
/// Molar mass of water over that of dry air.
const MASS_RATIO: f64 = 0.622;
/// Heat to evaporate water at room temperature (SS-EN ISO 52016-1).
pub const EVAPORATION_J_KG: f64 = 2.466e6;

/// Vapour pressure of saturated air over water (SS-EN ISO 13788, annex E). Weather stations also
/// count humidity over water when it freezes.
pub fn saturation_pa(temperature_c: f64) -> f64 {
    610.5 * (17.269 * temperature_c / (237.3 + temperature_c)).exp()
}

/// Mass of vapour per mass of dry air.
pub fn vapour_kg_kg(vapour_pa: f64) -> f64 {
    let vapour_pa = vapour_pa.min(MOST_VAPOUR_PA);
    MASS_RATIO * vapour_pa / (AIR_PRESSURE_PA - vapour_pa)
}

/// The most vapour that air can hold.
pub fn saturated_kg_kg(temperature_c: f64) -> f64 {
    vapour_kg_kg(saturation_pa(temperature_c))
}

/// Vapour in air of a certain relative humidity, as a share from 0 to 1.
pub fn at_relative_humidity_kg_kg(temperature_c: f64, relative_humidity: f64) -> f64 {
    vapour_kg_kg(relative_humidity * saturation_pa(temperature_c))
}

pub fn relative_humidity(temperature_c: f64, vapour_kg_kg: f64) -> f64 {
    let vapour_pa = AIR_PRESSURE_PA * vapour_kg_kg / (MASS_RATIO + vapour_kg_kg);
    vapour_pa / saturation_pa(temperature_c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saturated_air_matches_the_tables() {
        // Vapour pressure in Pa from SS-EN ISO 13788, table E.1.
        for (temperature_c, expected) in [(0.0, 611.0), (10.0, 1228.0), (20.0, 2337.0)] {
            let pressure = saturation_pa(temperature_c);
            assert!((pressure - expected).abs() < 1.5, "{pressure} {expected}");
        }
        // 14.7 g/kg at 20 °C in a psychrometric chart.
        assert!((saturated_kg_kg(20.0) * 1000.0 - 14.7).abs() < 0.05);
    }

    #[test]
    fn relative_humidity_goes_there_and_back() {
        for (temperature_c, share) in [(-15.0, 0.9), (5.0, 0.3), (28.0, 1.0)] {
            let vapour = at_relative_humidity_kg_kg(temperature_c, share);
            assert!((relative_humidity(temperature_c, vapour) - share).abs() < 1e-12);
        }
        assert_eq!(relative_humidity(20.0, 0.0), 0.0);
    }

    #[test]
    fn air_that_boils_holds_no_more_than_air_just_below() {
        let mut before = 0.0;
        for temperature_c in [60.0, 81.0, 99.0, 101.0, 150.0] {
            let most = saturated_kg_kg(temperature_c);
            assert!(most >= before && most < 0.7, "{temperature_c}: {most}");
            assert!((0.0..=1.0 + 1e-12).contains(&relative_humidity(temperature_c, most)));
            before = most;
        }
    }
}
