//! Dynamic heat flow through a layered building part.
//!
//! Each layer is cut into slices with their own heat capacity and solved with an implicit step of
//! one hour. The solution is linear in the indoor temperature and in the heat released inside the
//! layers, so the zone can find both exactly instead of by iteration.

use crate::SECONDS_PER_HOUR;

const MAX_SLICES_PER_LAYER: usize = 10;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Slab {
    pub thickness_m: f64,
    pub conductivity_w_mk: f64,
    pub density_kg_m3: f64,
    pub specific_heat_j_kgk: f64,
    /// The most that pipes or cables release in it, spread evenly.
    pub full_heat_w_m2: f64,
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
/// heat from the zone into the part = `conductance * indoor temperature + offset - share * heat`,
/// where the share is how far the heating inside the part is turned up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Response {
    pub conductance_w_m2k: f64,
    pub offset_w_m2: f64,
    /// What reaches the zone within the hour when the heating inside the part is fully on.
    pub heat_w_m2: f64,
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
    /// What each slice gets when the heating inside the part is fully on.
    full_heat_w_m2: Vec<f64>,
    /// Slice temperatures caused by one degree indoors, with everything else at zero.
    per_indoor_degree: Vec<f64>,
    /// Slice temperatures caused by the heating when it is fully on, with everything else at zero.
    per_full_heat: Vec<f64>,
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
        let mut full_heat_w_m2 = Vec::new();
        for slab in slabs {
            let count = slab.slices();
            let share = 1.0 / count as f64;
            for _ in 0..count {
                half_resistance.push(slab.resistance_m2k_w() * share / 2.0);
                capacity_w_m2k.push(slab.heat_capacity_j_m2k() * share / SECONDS_PER_HOUR);
                full_heat_w_m2.push(slab.full_heat_w_m2 * share);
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
            per_full_heat: Vec::new(),
            without_indoor: Vec::new(),
            capacity_w_m2k,
            full_heat_w_m2,
        };
        let mut unit = vec![0.0; wall.capacity_w_m2k.len()];
        if let Some(innermost) = unit.last_mut() {
            *innermost = wall.inner_w_m2k;
        }
        wall.per_indoor_degree = wall.solve(unit);
        wall.per_full_heat = wall.solve(wall.full_heat_w_m2.clone());
        Some(wall)
    }

    /// The most that is released inside the part.
    pub fn full_heat_w_m2(&self) -> f64 {
        self.full_heat_w_m2.iter().sum()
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
            heat_w_m2: self.inner_w_m2k * last(&self.per_full_heat),
        }
    }

    /// Ends the step with the indoor temperature it got, and how far the heating was turned up.
    pub fn finish(&mut self, indoor_c: f64, heat_share: f64) {
        let causes = self.per_indoor_degree.iter().zip(&self.per_full_heat);
        for ((temperature, base), (per_degree, per_full_heat)) in self
            .temperatures_c
            .iter_mut()
            .zip(&self.without_indoor)
            .zip(causes)
        {
            *temperature = base + per_degree * indoor_c + per_full_heat * heat_share;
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

/// A wall between two rooms that each have their own temperature. "Inner" is the room that the
/// slabs are built towards, "outer" the other one.
#[derive(Clone, Debug)]
pub struct Partition {
    wall: Wall,
    /// Slice temperatures caused by one degree in the outer room, with everything else at zero.
    per_outer_degree: Vec<f64>,
    /// The last slice of the half that belongs to the outer room.
    middle: usize,
}

/// How a partition answers to its two rooms during one step, per square metre: heat from a room
/// into its face = `conductance * own temperature - across * the other's temperature + offset`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PartitionResponse {
    pub inner: Response,
    pub outer: Response,
    pub across_w_m2k: f64,
}

impl Partition {
    /// Both faces have the same surface resistance. Returns `None` for a part without any layer.
    pub fn new(slabs: &[Slab], surface_m2k_w: f64, start_c: f64) -> Option<Self> {
        let halves = cut_in_middle(slabs);
        let slices_outside: usize = halves[0].iter().map(Slab::slices).sum();
        let wall = Wall::new(&halves.concat(), surface_m2k_w, surface_m2k_w, start_c)?;
        let mut unit = vec![0.0; wall.capacity_w_m2k.len()];
        if let Some(outermost) = unit.first_mut() {
            *outermost = wall.outer_w_m2k;
        }
        Some(Self {
            per_outer_degree: wall.solve(unit),
            middle: slices_outside.checked_sub(1)?,
            wall,
        })
    }

    /// Starts a step, with the sun and radiant heat that each face absorbs.
    pub fn prepare(&mut self, inner_w_m2: f64, outer_w_m2: f64) -> PartitionResponse {
        let wall = &mut self.wall;
        // Both faces have the same surface resistance, see `new`.
        let absorbed_c = outer_w_m2 * wall.inner_surface_m2k_w;
        let inner = wall.prepare(Surroundings {
            outer_c: absorbed_c,
            absorbed_inside_w_m2: inner_w_m2,
        });
        let first = |values: &[f64]| values.first().copied().unwrap_or_default();
        PartitionResponse {
            inner,
            outer: Response {
                conductance_w_m2k: wall.outer_w_m2k * (1.0 - first(&self.per_outer_degree)),
                offset_w_m2: wall.outer_w_m2k * (absorbed_c - first(&wall.without_indoor))
                    - outer_w_m2,
                heat_w_m2: wall.outer_w_m2k * first(&wall.per_full_heat),
            },
            across_w_m2k: wall.outer_w_m2k * first(&wall.per_indoor_degree),
        }
    }

    /// The most that is released inside the part.
    pub fn full_heat_w_m2(&self) -> f64 {
        self.wall.full_heat_w_m2()
    }

    /// Ends the step with the temperatures the rooms got, and how far the heating was turned up.
    /// Returns the heat that the inner room gave the outer half of the wall, W/m²: what passed the
    /// middle and what the heating, which belongs to the inner room, released on the other side.
    pub fn finish(&mut self, inner_c: f64, outer_c: f64, heat_share: f64) -> f64 {
        self.wall.finish(inner_c, heat_share);
        let temperatures = &mut self.wall.temperatures_c;
        for (temperature, unit) in temperatures.iter_mut().zip(&self.per_outer_degree) {
            *temperature += unit * outer_c;
        }
        let released_outside: f64 = self.wall.full_heat_w_m2[..=self.middle].iter().sum();
        self.wall.between_w_m2k[self.middle]
            * (temperatures[self.middle + 1] - temperatures[self.middle])
            + released_outside * heat_share
    }
}

/// Cuts a part in the middle. The outer half comes first, and the slabs keep their order.
pub fn cut_in_middle(slabs: &[Slab]) -> [Vec<Slab>; 2] {
    let middle = slabs.iter().map(|s| s.thickness_m).sum::<f64>() / 2.0;
    let (mut outer, mut inner) = (Vec::new(), Vec::new());
    let mut depth = 0.0;
    for slab in slabs {
        let before = (middle - depth).clamp(0.0, slab.thickness_m);
        depth += slab.thickness_m;
        let piece = |thickness_m: f64| Slab {
            thickness_m,
            full_heat_w_m2: slab.full_heat_w_m2 * thickness_m / slab.thickness_m,
            ..*slab
        };
        if before > 0.0 {
            outer.push(piece(before));
        }
        if before < slab.thickness_m {
            inner.push(piece(slab.thickness_m - before));
        }
    }
    [outer, inner]
}

/// Heat transfer coefficient without heat storage, W/m²K.
pub fn u_value(slabs: &[Slab], outer_surface_m2k_w: f64, inner_surface_m2k_w: f64) -> f64 {
    let layers: f64 = slabs.iter().map(Slab::resistance_m2k_w).sum();
    1.0 / (outer_surface_m2k_w + layers + inner_surface_m2k_w)
}

/// The share of the heat released inside a part that comes out on its outer side when nothing
/// changes: the resistance on the way in, as a share of the whole. 0 without any heating.
pub fn outward_share(slabs: &[Slab], outer_m2k_w: f64, inner_m2k_w: f64) -> f64 {
    let full_w_m2: f64 = slabs.iter().map(|slab| slab.full_heat_w_m2).sum();
    if full_w_m2 <= 0.0 {
        return 0.0;
    }
    let mut inwards_m2k_w = inner_m2k_w;
    let mut weighted = 0.0;
    for slab in slabs.iter().rev() {
        let through_m2k_w = slab.resistance_m2k_w();
        weighted += slab.full_heat_w_m2 * (inwards_m2k_w + through_m2k_w / 2.0);
        inwards_m2k_w += through_m2k_w;
    }
    weighted / full_w_m2 / (inwards_m2k_w + outer_m2k_w)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONCRETE: Slab = Slab {
        thickness_m: 0.2,
        conductivity_w_mk: 1.7,
        density_kg_m3: 2300.0,
        specific_heat_j_kgk: 1000.0,
        full_heat_w_m2: 0.0,
    };
    const WOOL: Slab = Slab {
        thickness_m: 0.2,
        conductivity_w_mk: 0.036,
        density_kg_m3: 30.0,
        specific_heat_j_kgk: 1030.0,
        full_heat_w_m2: 0.0,
    };
    const AIR_GAP: Slab = Slab {
        thickness_m: 0.028,
        conductivity_w_mk: 0.156,
        density_kg_m3: 0.0,
        specific_heat_j_kgk: 0.0,
        full_heat_w_m2: 0.0,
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
            wall.finish(20.0, 0.0);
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
            wall.finish(indoor_c, 0.0);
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
            wall.finish(10.0, 0.0);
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

    /// A floor with pipes in the concrete nearest the room.
    fn heated_floor() -> [Slab; 2] {
        let screed = Slab {
            thickness_m: 0.06,
            full_heat_w_m2: 50.0,
            ..CONCRETE
        };
        [WOOL, screed]
    }

    #[test]
    fn heat_released_inside_a_floor_ends_up_on_both_sides_of_it() {
        // At rest, the heat divides itself by the resistances from the middle of the heated layer.
        let slabs = heated_floor();
        let mut floor = Wall::new(&slabs, 0.04, 0.17, 20.0).unwrap();
        let mut into_floor = 0.0;
        for _ in 0..5000 {
            let response = floor.prepare(Surroundings::default());
            into_floor = flow(response, 0.0) - 0.5 * response.heat_w_m2;
            floor.finish(0.0, 0.5);
        }
        let to_room = 0.17 + slabs[1].resistance_m2k_w() / 2.0;
        let whole = 1.0 / u_value(&slabs, 0.04, 0.17);
        let expected = 25.0 * (1.0 - to_room / whole);
        assert!(
            (into_floor + expected).abs() < 1e-3,
            "{into_floor} {expected}"
        );
    }

    #[test]
    fn a_heated_floor_answers_slowly_and_keeps_every_watt() {
        let mut floor = Wall::new(&heated_floor(), 1e12, 0.17, 20.0).unwrap();
        let before = floor.stored_heat_wh_m2();
        let mut reached = Vec::new();
        for hour in 0..48 {
            let share = if hour < 24 { 1.0 } else { 0.0 };
            let response = floor.prepare(Surroundings::default());
            reached.push(share * response.heat_w_m2 - flow(response, 20.0));
            floor.finish(20.0, share);
        }
        assert!(reached[0] < 10.0 && reached[23] > 35.0, "{reached:?}");
        assert!(reached[25] > 20.0, "still warm: {reached:?}");
        let released = 24.0 * floor.full_heat_w_m2();
        let kept = floor.stored_heat_wh_m2() - before;
        assert!((released - kept - reached.iter().sum::<f64>()).abs() < 1e-6);
    }

    #[test]
    fn cutting_a_heated_part_keeps_its_heat() {
        let [outer, inner] = cut_in_middle(&[heated_floor()[1]; 1]);
        assert!((outer[0].full_heat_w_m2 - 25.0).abs() < 1e-9);
        assert!((inner[0].full_heat_w_m2 - 25.0).abs() < 1e-9);
    }

    #[test]
    fn a_heated_partition_neither_creates_nor_loses_heat() {
        // Turned round, so that the heat is released in the half that belongs to the outer room.
        let [wool, screed] = heated_floor();
        for slabs in [[wool, screed], [screed, wool]] {
            let mut wall = Partition::new(&slabs, 0.13, 20.0).unwrap();
            let (mut stored, mut passed, mut from_outer) = (0.0, 0.0, 0.0);
            let before = wall.wall.stored_heat_wh_m2();
            for hour in 0..200 {
                let share = f64::from(hour % 3) / 2.0;
                let r = wall.prepare(0.0, 0.0);
                let inner = flow(r.inner, 21.0) - r.across_w_m2k * 18.0 - share * r.inner.heat_w_m2;
                let outer = flow(r.outer, 18.0) - r.across_w_m2k * 21.0 - share * r.outer.heat_w_m2;
                stored += inner + outer + share * wall.full_heat_w_m2();
                from_outer += outer;
                passed += wall.finish(21.0, 18.0, share);
            }
            assert!((wall.wall.stored_heat_wh_m2() - before - stored).abs() < 1e-6);
            // What the outer half got from both sides is what it stores.
            let outer_half = |wall: &Partition| -> f64 {
                let slices = wall
                    .wall
                    .capacity_w_m2k
                    .iter()
                    .zip(&wall.wall.temperatures_c);
                slices.take(wall.middle + 1).map(|(c, t)| c * t).sum()
            };
            let start = Partition::new(&slabs, 0.13, 20.0).unwrap();
            let gained = outer_half(&wall) - outer_half(&start);
            assert!((gained - passed - from_outer).abs() < 1e-6);
        }
    }

    #[test]
    fn a_part_without_layers_is_refused() {
        assert!(Wall::new(&[], 0.04, 0.13, 20.0).is_none());
        assert!(Partition::new(&[], 0.13, 20.0).is_none());
    }

    /// Runs a partition with fixed room temperatures and nothing absorbed, and returns the heat
    /// into the inner face, into the outer face and past the middle.
    fn between_rooms(slabs: &[Slab], inner_c: f64, outer_c: f64, hours: usize) -> [f64; 3] {
        let mut wall = Partition::new(slabs, 0.13, 20.0).unwrap();
        let mut heat = [0.0; 3];
        for _ in 0..hours {
            let r = wall.prepare(0.0, 0.0);
            heat = [
                flow(r.inner, inner_c) - r.across_w_m2k * outer_c,
                flow(r.outer, outer_c) - r.across_w_m2k * inner_c,
                wall.finish(inner_c, outer_c, 0.0),
            ];
        }
        heat
    }

    #[test]
    fn a_partition_settles_at_the_u_value_between_its_rooms() {
        // One thin layer has a single slice, which still has to be cut in the middle.
        for slabs in [&[AIR_GAP][..], &[CONCRETE, WOOL, AIR_GAP]] {
            let [inner, outer, middle] = between_rooms(slabs, 22.0, 15.0, 5000);
            let expected = u_value(slabs, 0.13, 0.13) * 7.0;
            assert!((inner - expected).abs() < 1e-6, "{inner} {expected}");
            assert!((outer + expected).abs() < 1e-6, "{outer} {expected}");
            assert!((middle - expected).abs() < 1e-6, "{middle} {expected}");
        }
    }

    #[test]
    fn a_partition_neither_creates_nor_loses_heat() {
        let mut wall = Partition::new(&[CONCRETE, WOOL], 0.13, 20.0).unwrap();
        let before = wall.wall.stored_heat_wh_m2();
        let mut supplied = 0.0;
        for hour in 0..200 {
            let (inner_c, outer_c) = (20.0 + f64::from(hour % 7), 15.0 - f64::from(hour % 3));
            let (inner_w_m2, outer_w_m2) = (f64::from(hour % 5) * 10.0, f64::from(hour % 4) * 5.0);
            let r = wall.prepare(inner_w_m2, outer_w_m2);
            supplied += flow(r.inner, inner_c) - r.across_w_m2k * outer_c + inner_w_m2;
            supplied += flow(r.outer, outer_c) - r.across_w_m2k * inner_c + outer_w_m2;
            wall.finish(inner_c, outer_c, 0.0);
        }
        assert!((wall.wall.stored_heat_wh_m2() - before - supplied).abs() < 1e-6);
    }

    #[test]
    fn a_partition_seen_from_the_other_room_is_the_same_wall() {
        let reversed = [AIR_GAP, WOOL, CONCRETE];
        let [inner, outer, middle] = between_rooms(&[CONCRETE, WOOL, AIR_GAP], 24.0, 18.0, 5);
        let [inner_2, outer_2, middle_2] = between_rooms(&reversed, 18.0, 24.0, 5);
        assert!((inner - outer_2).abs() < 1e-9 && (outer - inner_2).abs() < 1e-9);
        assert!((middle + middle_2).abs() < 1e-9);
    }
}
