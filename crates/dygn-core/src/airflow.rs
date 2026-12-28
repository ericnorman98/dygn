//! Air that leaks through the envelope, driven by wind, temperature and unbalanced ventilation.
//!
//! The indoor pressure settles where as much air enters as leaves. Each opening follows
//! `q = c * dp^0.65`, with `c` from its leakage at 50 Pa.

const FLOW_EXPONENT: f64 = 0.65;
const TEST_PRESSURE_PA: f64 = 50.0;
const GRAVITY_M_S2: f64 = 9.81;
const MAX_ITERATIONS: usize = 60;
const PRECISION_L_S: f64 = 1e-4;

pub fn air_density_kg_m3(temperature_c: f64) -> f64 {
    353.0 / (273.15 + temperature_c)
}

/// A part of the envelope that lets air through.
#[derive(Clone, Copy, Debug)]
pub struct Opening {
    pub leakage_50pa_l_s: f64,
    pub height_m: f64,
    /// `None` for a roof or floor, where the wind always pulls.
    pub facing_deg: Option<f64>,
}

/// Mean wind pressure on a side of a low building, as a share of the wind's dynamic pressure.
fn wind_coefficient(facing_deg: Option<f64>, wind_from_deg: f64) -> f64 {
    let Some(facing_deg) = facing_deg else {
        return -0.5;
    };
    let angle = (facing_deg - wind_from_deg).rem_euclid(360.0);
    let angle = angle.min(360.0 - angle);
    // From the windward side round to the lee: known at 0, 90 and 180 degrees.
    if angle <= 90.0 {
        0.6 + (-0.4 - 0.6) * angle / 90.0
    } else {
        -0.4 + (-0.3 + 0.4) * (angle - 90.0) / 90.0
    }
}

/// The openings of one zone, and its temperature.
#[derive(Clone, Copy, Debug)]
pub struct Leaking<'a> {
    pub openings: &'a [Opening],
    pub indoor_c: f64,
}

/// Air through the openings of one zone, in l/s of outdoor air.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Leakage {
    pub in_l_s: f64,
    pub out_l_s: f64,
}

/// Leakage of each zone. Air moves freely between the zones, so they share one pressure at the
/// ground: air can enter through one of them and leave through another.
pub fn leakage(
    zones: &[Leaking],
    outdoor_c: f64,
    wind_speed_m_s: f64,
    wind_from_deg: f64,
    mechanical_surplus_l_s: f64,
) -> Vec<Leakage> {
    let outdoor_density = air_density_kg_m3(outdoor_c);
    let dynamic_pa = 0.5 * outdoor_density * wind_speed_m_s * wind_speed_m_s;
    // The zone, the flow coefficient and the outdoor pressure of each opening.
    let drives: Vec<(usize, f64, f64)> = zones
        .iter()
        .enumerate()
        .flat_map(|(zone, leaking)| {
            let buoyancy_pa_m =
                (outdoor_density - air_density_kg_m3(leaking.indoor_c)) * GRAVITY_M_S2;
            leaking
                .openings
                .iter()
                .filter(|o| o.leakage_50pa_l_s > 0.0)
                .map(move |o| {
                    let outside_pa = wind_coefficient(o.facing_deg, wind_from_deg) * dynamic_pa
                        - buoyancy_pa_m * o.height_m;
                    let coefficient = o.leakage_50pa_l_s / TEST_PRESSURE_PA.powf(FLOW_EXPONENT);
                    (zone, coefficient, outside_pa)
                })
        })
        .collect();
    let mut result = vec![Leakage::default(); zones.len()];
    if drives.is_empty() {
        return result;
    }
    let flow = |coefficient: f64, dp: f64| coefficient * dp.abs().powf(FLOW_EXPONENT) * dp.signum();
    let net_in = |indoor_pa: f64| -> f64 {
        mechanical_surplus_l_s
            + drives
                .iter()
                .map(|(_, c, out)| flow(*c, out - indoor_pa))
                .sum::<f64>()
    };

    // The net flow falls steadily with the indoor pressure, so halving an interval always ends.
    let total: f64 = drives.iter().map(|(_, c, _)| c).sum();
    let reach = (mechanical_surplus_l_s.abs() / total).powf(1.0 / FLOW_EXPONENT) + 1.0;
    let mut low = drives.iter().map(|d| d.2).fold(f64::INFINITY, f64::min) - reach;
    let mut high = drives.iter().map(|d| d.2).fold(f64::NEG_INFINITY, f64::max) + reach;
    let mut indoor_pa = f64::midpoint(low, high);
    for _ in 0..MAX_ITERATIONS {
        let surplus = net_in(indoor_pa);
        if surplus.abs() < PRECISION_L_S {
            break;
        }
        if surplus > 0.0 {
            low = indoor_pa;
        } else {
            high = indoor_pa;
        }
        indoor_pa = f64::midpoint(low, high);
    }
    for (zone, coefficient, outside_pa) in drives {
        let entering = flow(coefficient, outside_pa - indoor_pa);
        result[zone].in_l_s += entering.max(0.0);
        result[zone].out_l_s += (-entering).max(0.0);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn infiltration_l_s(
        openings: &[Opening],
        indoor_c: f64,
        outdoor_c: f64,
        wind_speed_m_s: f64,
        wind_from_deg: f64,
        mechanical_surplus_l_s: f64,
    ) -> f64 {
        let zone = Leaking { openings, indoor_c };
        let wind = (wind_speed_m_s, wind_from_deg);
        leakage(&[zone], outdoor_c, wind.0, wind.1, mechanical_surplus_l_s)[0].in_l_s
    }

    fn openings() -> Vec<Opening> {
        let side = |facing: f64, height_m: f64| Opening {
            leakage_50pa_l_s: 20.0,
            height_m,
            facing_deg: Some(facing),
        };
        vec![
            side(0.0, 1.0),
            side(90.0, 1.0),
            side(180.0, 5.0),
            side(270.0, 5.0),
        ]
    }

    #[test]
    fn still_air_at_the_same_temperature_does_not_move() {
        assert!(infiltration_l_s(&openings(), 20.0, 20.0, 0.0, 0.0, 0.0) < 0.05);
    }

    #[test]
    fn cold_and_wind_each_drive_air_in() {
        let cold = infiltration_l_s(&openings(), 20.0, -10.0, 0.0, 0.0, 0.0);
        let colder = infiltration_l_s(&openings(), 20.0, -20.0, 0.0, 0.0, 0.0);
        let windy = infiltration_l_s(&openings(), 20.0, 20.0, 5.0, 45.0, 0.0);
        assert!(cold > 1.0 && colder > cold, "{cold} {colder}");
        assert!(windy > 1.0, "{windy}");
    }

    #[test]
    fn two_openings_match_the_solution_by_hand() {
        // Equal openings 4 m apart: half the buoyancy pressure falls over each.
        let pair = [1.0, 5.0].map(|height_m| Opening {
            leakage_50pa_l_s: 50.0,
            height_m,
            facing_deg: Some(0.0),
        });
        let dp = (air_density_kg_m3(0.0) - air_density_kg_m3(20.0)) * GRAVITY_M_S2 * 4.0 / 2.0;
        let expected = 50.0 * (dp / 50.0).powf(0.65);
        let result = infiltration_l_s(&pair, 20.0, 0.0, 0.0, 0.0, 0.0);
        assert!((result - expected).abs() < 0.01, "{result} {expected}");
    }

    #[test]
    fn extraction_pulls_in_what_it_removes() {
        let result = infiltration_l_s(&openings(), 20.0, 20.0, 0.0, 0.0, -30.0);
        assert!((result - 30.0).abs() < 0.01, "{result}");
    }

    #[test]
    fn a_surplus_of_supply_air_keeps_outdoor_air_out() {
        assert_eq!(
            infiltration_l_s(&openings(), 20.0, 0.0, 2.0, 0.0, 200.0),
            0.0
        );
    }

    #[test]
    fn an_airtight_building_has_none() {
        assert_eq!(infiltration_l_s(&[], 20.0, -10.0, 8.0, 0.0, -30.0), 0.0);
    }

    #[test]
    fn a_building_leaks_as_much_however_it_is_divided_into_zones() {
        let all = openings();
        let whole = infiltration_l_s(&all, 20.0, -5.0, 4.0, 30.0, -10.0);
        let zones: Vec<Leaking> = all
            .iter()
            .map(|opening| Leaking {
                openings: std::slice::from_ref(opening),
                indoor_c: 20.0,
            })
            .collect();
        let parts = leakage(&zones, -5.0, 4.0, 30.0, -10.0);
        let entering: f64 = parts.iter().map(|p| p.in_l_s).sum();
        let leaving: f64 = parts.iter().map(|p| p.out_l_s).sum();
        assert!((entering - whole).abs() < 1e-9, "{entering} {whole}");
        assert!((entering - leaving - 10.0).abs() < 1e-3);
    }
}
