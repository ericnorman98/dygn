//! Dynamic heat flow through a layered building part.
//!
//! Each layer is cut into slices with their own heat capacity and solved with an implicit step of
//! one hour. The solution is linear in the indoor temperature, so the zone can find its own
//! temperature exactly instead of by iteration.

use crate::SECONDS_PER_HOUR;

const MAX_SLICES_PER_LAYER: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slab {
    pub thickness_m: f64,
    pub conductivity_w_mk: f64,
    pub density_kg_m3: f64,
    pub specific_heat_j_kgk: f64,
}

impl Slab {
    pub fn resistance_m2k_w(&self) -> f64 {
        self.thickness_m / self.conductivity_w_mk
    }

    fn heat_capacity_j_m2k(&self) -> f64 {
        self.thickness_m * self.density_kg_m3 * self.specific_heat_j_kgk
    }

    /// Slices no thicker than the depth a temperature change reaches in one hour.
    fn slices(&self) -> usize {
        let volumetric = self.density_kg_m3 * self.specific_heat_j_kgk;
        if volumetric <= 0.0 {
            return 1;
        }
        let depth = (self.conductivity_w_mk / volumetric * SECONDS_PER_HOUR).sqrt();
        ((self.thickness_m / depth).ceil() as usize).clamp(1, MAX_SLICES_PER_LAYER)
    }
}

/// How a part answers to the zone during one step, per square metre:
/// heat from the zone into the part = `conductance * indoor temperature + offset`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Response {
    pub conductance_w_m2k: f64,
    pub offset_w_m2: f64,
}

#[derive(Clone, Debug)]
pub struct Wall {
    capacity_w_m2k: Vec<f64>,
    /// Between slice `i` and `i + 1`, from the outside in.
    between_w_m2k: Vec<f64>,
    outer_w_m2k: f64,
    inner_w_m2k: f64,
    inner_surface_m2k_w: f64,
    temperatures_c: Vec<f64>,
    /// Slice temperatures caused by one degree indoors, with everything else at zero.
    per_indoor_degree: Vec<f64>,
    /// Slice temperatures of the current step with the indoor temperature at zero.
    without_indoor: Vec<f64>,
}

/// What surrounds a part during one step.
#[derive(Clone, Copy, Debug, Default)]
pub struct Surroundings {
    /// Outdoor temperature including the sun absorbed by the outer surface.
    pub outer_c: f64,
    /// Sun and radiant heat absorbed by the inner surface.
    pub absorbed_inside_w_m2: f64,
}

impl Wall {
    /// `slabs` go from the outside in. Returns `None` for a part without any layer.
    pub fn new(
        slabs: &[Slab],
        outer_surface_m2k_w: f64,
        inner_surface_m2k_w: f64,
        start_c: f64,
    ) -> Option<Self> {
        let mut half_resistance = Vec::new();
        let mut capacity_w_m2k = Vec::new();
        for slab in slabs {
            let count = slab.slices();
            let share = 1.0 / count as f64;
            for _ in 0..count {
                half_resistance.push(slab.resistance_m2k_w() * share / 2.0);
                capacity_w_m2k.push(slab.heat_capacity_j_m2k() * share / SECONDS_PER_HOUR);
            }
        }
        let (first, last) = (*half_resistance.first()?, *half_resistance.last()?);
        let mut wall = Self {
            between_w_m2k: half_resistance
                .windows(2)
                .map(|r| 1.0 / (r[0] + r[1]))
                .collect(),
            outer_w_m2k: 1.0 / (outer_surface_m2k_w + first),
            inner_w_m2k: 1.0 / (inner_surface_m2k_w + last),
            inner_surface_m2k_w,
            temperatures_c: vec![start_c; capacity_w_m2k.len()],
            per_indoor_degree: Vec::new(),
            without_indoor: Vec::new(),
            capacity_w_m2k,
        };
        let mut unit = vec![0.0; wall.capacity_w_m2k.len()];
        if let Some(innermost) = unit.last_mut() {
            *innermost = wall.inner_w_m2k;
        }
        wall.per_indoor_degree = wall.solve(unit);
        Some(wall)
    }

    /// Solves the slice temperatures for the given sources (Thomas algorithm).
    fn solve(&self, mut sources: Vec<f64>) -> Vec<f64> {
        let n = sources.len();
        let below = |i: usize| {
            if i == 0 {
                self.outer_w_m2k
            } else {
                self.between_w_m2k[i - 1]
            }
        };
        let above = |i: usize| {
            if i + 1 == n {
                self.inner_w_m2k
            } else {
                self.between_w_m2k[i]
            }
        };
        let mut factors = vec![0.0; n];
        for i in 0..n {
            let mut diagonal = self.capacity_w_m2k[i] + below(i) + above(i);
            if i > 0 {
                diagonal -= below(i) * factors[i - 1];
                sources[i] += below(i) * sources[i - 1];
            }
            factors[i] = above(i) / diagonal;
            sources[i] /= diagonal;
        }
        for i in (0..n.saturating_sub(1)).rev() {
            sources[i] += factors[i] * sources[i + 1];
        }
        sources
    }

    /// Starts a step: how the part will answer to whatever the indoor temperature becomes.
    pub fn prepare(&mut self, around: Surroundings) -> Response {
        let mut sources: Vec<f64> = self
            .capacity_w_m2k
            .iter()
            .zip(&self.temperatures_c)
            .map(|(c, t)| c * t)
            .collect();
        // Heat absorbed on the surface acts like a warmer room seen through the surface resistance.
        let absorbed_c = around.absorbed_inside_w_m2 * self.inner_surface_m2k_w;
        if let Some(outermost) = sources.first_mut() {
            *outermost += self.outer_w_m2k * around.outer_c;
        }
        if let Some(innermost) = sources.last_mut() {
            *innermost += self.inner_w_m2k * absorbed_c;
        }
        self.without_indoor = self.solve(sources);
        let last = |values: &[f64]| values.last().copied().unwrap_or_default();
        Response {
            conductance_w_m2k: self.inner_w_m2k * (1.0 - last(&self.per_indoor_degree)),
            offset_w_m2: self.inner_w_m2k * (absorbed_c - last(&self.without_indoor))
                - around.absorbed_inside_w_m2,
        }
    }

    /// Ends the step with the indoor temperature it got.
    pub fn finish(&mut self, indoor_c: f64) {
        for ((temperature, base), unit) in self
            .temperatures_c
            .iter_mut()
            .zip(&self.without_indoor)
            .zip(&self.per_indoor_degree)
        {
            *temperature = base + unit * indoor_c;
        }
    }

    pub fn stored_heat_wh_m2(&self) -> f64 {
        self.capacity_w_m2k
            .iter()
            .zip(&self.temperatures_c)
            .map(|(c, t)| c * t)
            .sum()
    }
}

/// Heat transfer coefficient without heat storage, W/m²K.
pub fn u_value(slabs: &[Slab], outer_surface_m2k_w: f64, inner_surface_m2k_w: f64) -> f64 {
    let layers: f64 = slabs.iter().map(Slab::resistance_m2k_w).sum();
    1.0 / (outer_surface_m2k_w + layers + inner_surface_m2k_w)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONCRETE: Slab = Slab {
        thickness_m: 0.2,
        conductivity_w_mk: 1.7,
        density_kg_m3: 2300.0,
        specific_heat_j_kgk: 1000.0,
    };
    const WOOL: Slab = Slab {
        thickness_m: 0.2,
        conductivity_w_mk: 0.036,
        density_kg_m3: 30.0,
        specific_heat_j_kgk: 1030.0,
    };
    const AIR_GAP: Slab = Slab {
        thickness_m: 0.028,
        conductivity_w_mk: 0.156,
        density_kg_m3: 0.0,
        specific_heat_j_kgk: 0.0,
    };

    fn flow(response: Response, indoor_c: f64) -> f64 {
        response.conductance_w_m2k * indoor_c + response.offset_w_m2
    }

    #[test]
    fn settles_at_the_u_value() {
        let slabs = [CONCRETE, WOOL, AIR_GAP, CONCRETE];
        let mut wall = Wall::new(&slabs, 0.04, 0.13, 20.0).unwrap();
        let mut heat = 0.0;
        for _ in 0..5000 {
            heat = flow(
                wall.prepare(Surroundings {
                    outer_c: -10.0,
                    ..Default::default()
                }),
                20.0,
            );
            wall.finish(20.0);
        }
        let expected = u_value(&slabs, 0.04, 0.13) * 30.0;
        assert!((heat - expected).abs() < 1e-6, "{heat} {expected}");
    }

    #[test]
    fn neither_creates_nor_loses_heat() {
        // Nothing passes the outer surface when its resistance is enormous.
        let mut wall = Wall::new(&[WOOL, CONCRETE], 1e12, 0.13, 20.0).unwrap();
        let before = wall.stored_heat_wh_m2();
        let mut supplied = 0.0;
        for hour in 0..200 {
            let indoor_c = 20.0 + f64::from(hour % 7);
            let absorbed_inside_w_m2 = f64::from(hour % 5) * 10.0;
            let response = wall.prepare(Surroundings {
                outer_c: 0.0,
                absorbed_inside_w_m2,
            });
            supplied += flow(response, indoor_c) + absorbed_inside_w_m2;
            wall.finish(indoor_c);
        }
        assert!((wall.stored_heat_wh_m2() - before - supplied).abs() < 1e-6);
    }

    #[test]
    fn a_thick_solid_warms_like_the_exact_solution() {
        // Semi-infinite solid with a sudden surface temperature: q = k dT / sqrt(pi a t).
        let deep = Slab {
            thickness_m: 1.0,
            ..CONCRETE
        };
        let mut wall = Wall::new(&[deep; 2], 1e12, 1e-6, 0.0).unwrap();
        let mut heat_wh_m2 = 0.0;
        let hours = 24.0;
        for _ in 0..24 {
            heat_wh_m2 += flow(wall.prepare(Surroundings::default()), 10.0);
            wall.finish(10.0);
        }
        let diffusivity = CONCRETE.conductivity_w_mk / (2300.0 * 1000.0);
        let seconds = hours * SECONDS_PER_HOUR;
        let exact = 2.0
            * CONCRETE.conductivity_w_mk
            * 10.0
            * (seconds / (std::f64::consts::PI * diffusivity)).sqrt()
            / SECONDS_PER_HOUR;
        assert!(
            (heat_wh_m2 / exact - 1.0).abs() < 0.03,
            "{heat_wh_m2} {exact}"
        );
    }

    #[test]
    fn a_part_without_layers_is_refused() {
        assert!(Wall::new(&[], 0.04, 0.13, 20.0).is_none());
    }
}
