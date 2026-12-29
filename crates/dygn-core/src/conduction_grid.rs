//! Steady heat flow in two and three dimensions through a detail built of boxes (SS-EN ISO 10211).
//!
//! The boxes are cut into cells, finest where materials meet. Each cell has one temperature, and the
//! flow between two neighbours passes through half of each. What isn't covered by any box is a cut
//! plane that no heat passes.

/// What fills a box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Medium {
    Solid {
        conductivity_w_mk: f64,
    },
    /// Air that keeps its temperature, and the resistance of the surfaces against it.
    Air {
        temperature_c: f64,
        surface_m2k_w: f64,
    },
}

/// A box between two corners. A detail in two dimensions is one metre deep.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Block {
    pub from_m: [f64; 3],
    pub to_m: [f64; 3],
    pub medium: Medium,
}

/// How finely the detail is cut.
#[derive(Clone, Copy, Debug)]
struct Fineness {
    /// The cells beside a boundary between boxes, at most.
    smallest_m: f64,
    /// How much larger each cell may be than the one before, away from the boundaries.
    growth: f64,
    /// The cells of a thin box, at most, as a share of half its width.
    share_of_thin: f64,
}

pub struct Solution {
    /// The boundaries of the cells along each axis.
    pub edges_m: [Vec<f64>; 3],
    cells: Cells,
    temperatures_c: Vec<f64>,
}

const LARGEST_GROWTH: f64 = 1.6;
/// Points closer than this are the same.
const SAME_M: f64 = 1e-7;
const RESIDUAL: f64 = 1e-9;
const MOST_STEPS: usize = 20_000;

/// Cuts a length into cells that grow from both ends towards the middle.
fn cut(from_m: f64, to_m: f64, fineness: Fineness) -> Vec<f64> {
    let half_m = (to_m - from_m) / 2.0;
    let mut sizes = Vec::new();
    let (mut size_m, mut sum_m) = (fineness.smallest_m, 0.0);
    while sum_m + size_m < half_m {
        sizes.push(size_m);
        sum_m += size_m;
        size_m *= fineness.growth;
    }
    sizes.push(size_m);
    // Stretched to end exactly in the middle.
    let scale = half_m / (sum_m + size_m);
    let mut edges = Vec::with_capacity(2 * sizes.len());
    let mut at_m = from_m;
    for size_m in sizes.iter().chain(sizes.iter().rev()) {
        at_m += size_m * scale;
        edges.push(at_m);
    }
    if let Some(last) = edges.last_mut() {
        *last = to_m;
    }
    edges
}

fn edges(blocks: &[Block], axis: usize, fineness: Fineness) -> Vec<f64> {
    let mut corners: Vec<f64> = blocks
        .iter()
        .flat_map(|b| [b.from_m[axis], b.to_m[axis]])
        .collect();
    corners.sort_by(f64::total_cmp);
    corners.dedup_by(|a, b| (*a - *b).abs() < SAME_M);
    let mut smallest_m: Vec<f64> = corners
        .windows(2)
        .map(|pair| (pair[1] - pair[0]) / 2.0 * fineness.share_of_thin)
        .map(|thin_m| thin_m.min(fineness.smallest_m))
        .collect();
    // What is beside a thin box is cut nearly as finely where they meet.
    for i in 1..smallest_m.len() {
        smallest_m[i] = smallest_m[i].min(smallest_m[i - 1] * fineness.growth);
    }
    for i in (1..smallest_m.len()).rev() {
        smallest_m[i - 1] = smallest_m[i - 1].min(smallest_m[i] * fineness.growth);
    }
    let mut edges: Vec<f64> = corners.first().copied().into_iter().collect();
    for (pair, smallest_m) in corners.windows(2).zip(smallest_m) {
        let fineness = Fineness {
            smallest_m,
            ..fineness
        };
        edges.extend(cut(pair[0], pair[1], fineness));
    }
    edges
}

struct Cells {
    counts: [usize; 3],
    media: Vec<Option<Medium>>,
}

impl Cells {
    /// How far apart neighbours along an axis are in the lists.
    fn stride(&self, axis: usize) -> usize {
        self.counts[..axis].iter().product()
    }

    fn place(&self, cell: usize) -> [usize; 3] {
        let [x, y, _] = self.counts;
        [cell % x, cell / x % y, cell / (x * y)]
    }

    fn neighbours(&self, cell: usize) -> impl Iterator<Item = usize> + '_ {
        let place = self.place(cell);
        (0..3).flat_map(move |axis| {
            let stride = self.stride(axis);
            let before = (place[axis] > 0).then(|| cell - stride);
            let after = (place[axis] + 1 < self.counts[axis]).then_some(cell + stride);
            before.into_iter().chain(after)
        })
    }

    /// Whether every solid part touches air, as it has no temperature otherwise, and heat can pass
    /// through some part from warm air to cold.
    fn check(&self) -> Result<(), Unsolved> {
        let is_solid = |cell: usize| matches!(self.media[cell], Some(Medium::Solid { .. }));
        let mut is_reached = vec![false; self.media.len()];
        let mut is_joined = Err(Unsolved::Loose);
        for start in (0..self.media.len()).filter(|cell| is_solid(*cell)) {
            if is_reached[start] {
                continue;
            }
            is_reached[start] = true;
            let mut waiting = vec![start];
            let (mut coldest_c, mut warmest_c) = (f64::INFINITY, f64::NEG_INFINITY);
            while let Some(cell) = waiting.pop() {
                for next in self.neighbours(cell) {
                    if let Some(Medium::Air { temperature_c, .. }) = self.media[next] {
                        coldest_c = coldest_c.min(temperature_c);
                        warmest_c = warmest_c.max(temperature_c);
                    } else if is_solid(next) && !is_reached[next] {
                        is_reached[next] = true;
                        waiting.push(next);
                    }
                }
            }
            if coldest_c > warmest_c {
                return Err(Unsolved::Loose);
            }
            if coldest_c < warmest_c {
                is_joined = Ok(());
            } else if is_joined.is_err() {
                is_joined = Err(Unsolved::Apart);
            }
        }
        is_joined
    }
}

/// Heat that passes a face for each degree of difference, W/K. Between two solids, or a solid and
/// the air against it.
fn conductance(a: Medium, a_m: f64, b: Medium, b_m: f64, area_m2: f64) -> f64 {
    let resistance = |medium: Medium, size_m: f64| match medium {
        Medium::Solid { conductivity_w_mk } => size_m / 2.0 / conductivity_w_mk,
        Medium::Air { surface_m2k_w, .. } => surface_m2k_w,
    };
    match (a, b) {
        // Air beside air isn't part of the detail.
        (Medium::Air { .. }, Medium::Air { .. }) => 0.0,
        _ => area_m2 / (resistance(a, a_m) + resistance(b, b_m)),
    }
}

/// A linear system for the temperatures of the solid cells. Air cells keep theirs.
struct System {
    /// The conductance to the next cell along each axis.
    to_next: [Vec<f64>; 3],
    diagonal: Vec<f64>,
    source: Vec<f64>,
    strides: [usize; 3],
}

impl System {
    fn new(edges_m: &[Vec<f64>; 3], cells: &Cells) -> Self {
        let total = cells.media.len();
        let mut system = Self {
            to_next: [vec![0.0; total], vec![0.0; total], vec![0.0; total]],
            diagonal: vec![0.0; total],
            source: vec![0.0; total],
            strides: [0, 1, 2].map(|axis| cells.stride(axis)),
        };
        let size = |axis: usize, index: usize| edges_m[axis][index + 1] - edges_m[axis][index];
        for (cell, medium) in cells.media.iter().enumerate() {
            let Some(medium) = medium else { continue };
            let place = cells.place(cell);
            for axis in 0..3 {
                if place[axis] + 1 == cells.counts[axis] {
                    continue;
                }
                let next = cell + system.strides[axis];
                let Some(other) = cells.media[next] else {
                    continue;
                };
                let [across, along] = [(axis + 1) % 3, (axis + 2) % 3];
                let area_m2 = size(across, place[across]) * size(along, place[along]);
                let [here_m, there_m] = [0, 1].map(|step| size(axis, place[axis] + step));
                let w_k = conductance(*medium, here_m, other, there_m, area_m2);
                system.connect(axis, (cell, *medium), (next, other), w_k);
            }
        }
        system
    }

    fn connect(&mut self, axis: usize, a: (usize, Medium), b: (usize, Medium), w_k: f64) {
        match (a.1, b.1) {
            (Medium::Solid { .. }, Medium::Solid { .. }) => {
                self.to_next[axis][a.0] = w_k;
                self.diagonal[a.0] += w_k;
                self.diagonal[b.0] += w_k;
            }
            (Medium::Solid { .. }, Medium::Air { temperature_c, .. }) => {
                self.diagonal[a.0] += w_k;
                self.source[a.0] += w_k * temperature_c;
            }
            (Medium::Air { temperature_c, .. }, Medium::Solid { .. }) => {
                self.diagonal[b.0] += w_k;
                self.source[b.0] += w_k * temperature_c;
            }
            (Medium::Air { .. }, Medium::Air { .. }) => {}
        }
    }

    fn apply(&self, x: &[f64], result: &mut [f64]) {
        for (value, (x, diagonal)) in result.iter_mut().zip(x.iter().zip(&self.diagonal)) {
            *value = x * diagonal;
        }
        for (to_next, stride) in self.to_next.iter().zip(self.strides) {
            for cell in 0..x.len().saturating_sub(stride) {
                let w_k = to_next[cell];
                if w_k > 0.0 {
                    result[cell] -= w_k * x[cell + stride];
                    result[cell + stride] -= w_k * x[cell];
                }
            }
        }
    }

    /// The pivots of an incomplete factorization, which make the steps below few.
    fn pivots(&self) -> Vec<f64> {
        let mut pivots = self.diagonal.clone();
        for cell in 0..pivots.len() {
            if pivots[cell] <= 0.0 {
                continue;
            }
            for (to_next, stride) in self.to_next.iter().zip(self.strides) {
                let w_k = to_next[cell];
                if w_k > 0.0 {
                    pivots[cell + stride] -= w_k * w_k / pivots[cell];
                }
            }
        }
        pivots
    }

    /// Solves the factorized system: once forwards and once backwards.
    fn precondition(&self, pivots: &[f64], residual: &[f64], result: &mut [f64]) {
        result.copy_from_slice(residual);
        for cell in 0..result.len() {
            if pivots[cell] <= 0.0 {
                continue;
            }
            result[cell] /= pivots[cell];
            for (to_next, stride) in self.to_next.iter().zip(self.strides) {
                let w_k = to_next[cell];
                if w_k > 0.0 {
                    result[cell + stride] += w_k * result[cell];
                }
            }
        }
        for cell in (0..result.len()).rev() {
            if pivots[cell] <= 0.0 {
                continue;
            }
            for (to_next, stride) in self.to_next.iter().zip(self.strides) {
                let w_k = to_next[cell];
                if w_k > 0.0 {
                    result[cell] += w_k * result[cell + stride] / pivots[cell];
                }
            }
        }
    }

    /// Conjugate gradients. `None` when it doesn't settle.
    fn solve(&self) -> Option<Vec<f64>> {
        let dot = |a: &[f64], b: &[f64]| -> f64 { a.iter().zip(b).map(|(a, b)| a * b).sum() };
        let total = self.diagonal.len();
        let pivots = self.pivots();
        let mut x = vec![0.0; total];
        let mut residual = self.source.clone();
        let mut improved = vec![0.0; total];
        self.precondition(&pivots, &residual, &mut improved);
        let mut direction = improved.clone();
        let mut applied = vec![0.0; total];
        let mut size = dot(&residual, &improved);
        let goal = size * RESIDUAL * RESIDUAL;
        for _ in 0..MOST_STEPS {
            if size <= goal {
                return Some(x);
            }
            self.apply(&direction, &mut applied);
            let step = size / dot(&direction, &applied);
            for cell in 0..total {
                x[cell] += step * direction[cell];
                residual[cell] -= step * applied[cell];
            }
            self.precondition(&pivots, &residual, &mut improved);
            let new_size = dot(&residual, &improved);
            let share = new_size / size;
            for cell in 0..total {
                direction[cell] = improved[cell] + share * direction[cell];
            }
            size = new_size;
            if !size.is_finite() {
                return None;
            }
        }
        None
    }
}

impl Solution {
    fn new(blocks: &[Block], fineness: [Fineness; 3]) -> Result<Self, Unsolved> {
        let edges_m = [0, 1, 2].map(|axis| edges(blocks, axis, fineness[axis]));
        let counts = edges_m
            .each_ref()
            .map(|edges| edges.len().saturating_sub(1));
        let total = counts.iter().product();
        let mut cells = Cells {
            counts,
            media: vec![None; total],
        };
        let middle = |axis: usize, index: usize| {
            f64::midpoint(edges_m[axis][index], edges_m[axis][index + 1])
        };
        for cell in 0..total {
            let place = cells.place(cell);
            let at_m = [0, 1, 2].map(|axis| middle(axis, place[axis]));
            // The last box that covers a point fills it, so that details can be put into a wall.
            let block = blocks.iter().rev().find(|block| {
                (0..3).all(|axis| (block.from_m[axis]..block.to_m[axis]).contains(&at_m[axis]))
            });
            cells.media[cell] = block.map(|block| block.medium);
        }
        cells.check()?;
        let system = System::new(&edges_m, &cells);
        let mut temperatures_c = system.solve().ok_or(Unsolved::TooLarge)?;
        for (value, medium) in temperatures_c.iter_mut().zip(&cells.media) {
            if let Some(Medium::Air { temperature_c, .. }) = medium {
                *value = *temperature_c;
            }
        }
        Ok(Self {
            edges_m,
            cells,
            temperatures_c,
        })
    }

    fn cell(&self, place: [usize; 3]) -> usize {
        (0..3)
            .map(|axis| place[axis] * self.cells.stride(axis))
            .sum()
    }

    pub fn medium_at(&self, place: [usize; 3]) -> Option<Medium> {
        self.cells.media[self.cell(place)]
    }

    pub fn temperature_c(&self, place: [usize; 3]) -> f64 {
        self.temperatures_c[self.cell(place)]
    }

    pub fn counts(&self) -> [usize; 3] {
        self.cells.counts
    }

    /// Every face where a solid meets air: the temperature of the air, of the surface, and the heat
    /// that enters the solid there, W.
    pub fn surfaces(&self) -> impl Iterator<Item = Surface> + '_ {
        let size =
            |axis: usize, index: usize| self.edges_m[axis][index + 1] - self.edges_m[axis][index];
        (0..self.cells.media.len()).flat_map(move |cell| {
            let place = self.cells.place(cell);
            (0..3).filter_map(move |axis| {
                if place[axis] + 1 >= self.cells.counts[axis] {
                    return None;
                }
                let next = cell + self.cells.stride(axis);
                let [across, along] = [(axis + 1) % 3, (axis + 2) % 3];
                let area_m2 = size(across, place[across]) * size(along, place[along]);
                let (here, there) = (
                    (cell, self.cells.media[cell]?, size(axis, place[axis])),
                    (next, self.cells.media[next]?, size(axis, place[axis] + 1)),
                );
                let (solid, air) = match (here.1, there.1) {
                    (Medium::Solid { .. }, Medium::Air { .. }) => (here, there),
                    (Medium::Air { .. }, Medium::Solid { .. }) => (there, here),
                    _ => return None,
                };
                let Medium::Air {
                    temperature_c,
                    surface_m2k_w,
                } = air.1
                else {
                    return None;
                };
                let w_k = conductance(solid.1, solid.2, air.1, air.2, area_m2);
                let heat_w = w_k * (temperature_c - self.temperatures_c[solid.0]);
                Some(Surface {
                    air_c: temperature_c,
                    surface_c: temperature_c - heat_w / area_m2 * surface_m2k_w,
                    heat_w,
                })
            })
        })
    }

    /// The heat that enters the detail from air of this temperature, W.
    pub fn heat_from_w(&self, air_c: f64) -> f64 {
        self.surfaces()
            .filter(|s| s.air_c == air_c)
            .map(|s| s.heat_w)
            .sum()
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Surface {
    pub air_c: f64,
    pub surface_c: f64,
    pub heat_w: f64,
}

/// Why a detail has no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsolved {
    /// Some solid part touches no air, or there is no solid.
    Loose,
    /// No solid part joins warm air with cold, as when there is a gap through a whole wall.
    Apart,
    /// More cells than there is time for were needed to get an exact answer.
    TooLarge,
}

/// SS-EN ISO 10211 accepts a cutting when twice as many cells change the flow by less than this.
const LARGEST_CHANGE: f64 = 0.01;
/// The same for the thermal bridge, which is a small part of the flow through a large wall.
const LARGEST_BRIDGE_CHANGE: f64 = 0.02;
/// In three dimensions another cutting takes more than ten times as long. The cells beside thin
/// fasteners decide the error, and it halves with their size. So a change of this much tells what
/// is left with a few percent of the thermal bridge.
const LARGEST_EXTRAPOLATED_CHANGE: f64 = 0.1;
/// Thermal bridges smaller than this share of the flow need not be known any better.
const SMALLEST_BRIDGE: f64 = 0.005;
const MOST_CELLS: usize = 1_500_000;

pub struct Settled {
    pub solution: Solution,
    /// The heat that enters the detail from the warmest air, W.
    pub heat_w: f64,
}

/// Solves a detail with cells that get finer until the heat flow from the warmest air has settled,
/// and what is left of it when `parts_w` has been deducted.
pub fn solve(blocks: &[Block], parts_w: impl Fn(&Solution) -> f64) -> Result<Settled, Unsolved> {
    // One cell is enough along an axis where nothing changes.
    let whole = Fineness {
        smallest_m: f64::MAX,
        growth: LARGEST_GROWTH,
        share_of_thin: 1.0,
    };
    let is_flat = edges(blocks, 2, whole).len() <= 3;
    let warmest_c = blocks
        .iter()
        .filter_map(|block| match block.medium {
            Medium::Air { temperature_c, .. } => Some(temperature_c),
            Medium::Solid { .. } => None,
        })
        .fold(f64::NEG_INFINITY, f64::max);
    let mut before_w: Option<f64> = None;
    let mut fine = Fineness {
        smallest_m: if is_flat { 0.004 } else { 0.016 },
        growth: LARGEST_GROWTH,
        share_of_thin: 1.0,
    };
    loop {
        let fineness = [fine, fine, if is_flat { whole } else { fine }];
        let count: usize = (0..3)
            .map(|axis| edges(blocks, axis, fineness[axis]).len().saturating_sub(1))
            .product();
        if count > MOST_CELLS {
            return Err(Unsolved::TooLarge);
        }
        let solution = Solution::new(blocks, fineness)?;
        let heat_w = solution.heat_from_w(warmest_c);
        if let Some(before_w) = before_w {
            let change_w = heat_w - before_w;
            let bridge_w = (heat_w - parts_w(&solution)).abs();
            let bridge_w = bridge_w.max(SMALLEST_BRIDGE * heat_w.abs());
            if change_w.abs() <= LARGEST_CHANGE * heat_w.abs() {
                if change_w.abs() <= LARGEST_BRIDGE_CHANGE * bridge_w {
                    return Ok(Settled { solution, heat_w });
                }
                if !is_flat && change_w.abs() <= LARGEST_EXTRAPOLATED_CHANGE * bridge_w {
                    return Ok(Settled {
                        solution,
                        heat_w: heat_w + change_w,
                    });
                }
            }
        }
        before_w = Some(heat_w);
        // Twice as many cells along each axis.
        fine = Fineness {
            smallest_m: fine.smallest_m / 2.0,
            growth: fine.growth.sqrt(),
            share_of_thin: fine.share_of_thin / 2.0,
        };
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test may stop where it fails")]
mod tests {
    use std::f64::consts::PI;

    use super::*;

    fn solid(from_m: [f64; 3], to_m: [f64; 3], conductivity_w_mk: f64) -> Block {
        Block {
            from_m,
            to_m,
            medium: Medium::Solid { conductivity_w_mk },
        }
    }

    fn air(from_m: [f64; 3], to_m: [f64; 3], temperature_c: f64, surface_m2k_w: f64) -> Block {
        Block {
            from_m,
            to_m,
            medium: Medium::Air {
                temperature_c,
                surface_m2k_w,
            },
        }
    }

    impl Solution {
        /// The temperature at a point on the boundary between two rows, between the columns on
        /// both sides of it.
        fn at(&self, x_m: f64, y_m: f64) -> f64 {
            let row = self.edges_m[1]
                .iter()
                .filter(|y| **y < y_m - SAME_M)
                .count()
                - 1;
            let part = |column: usize, row: usize| {
                let cell = column + row * self.cells.stride(1);
                let size_m = self.edges_m[1][row + 1] - self.edges_m[1][row];
                let resistance = match self.cells.media[cell].unwrap() {
                    Medium::Solid { conductivity_w_mk } => size_m / 2.0 / conductivity_w_mk,
                    Medium::Air { surface_m2k_w, .. } => surface_m2k_w,
                };
                (self.temperatures_c[cell], 1.0 / resistance)
            };
            let x = &self.edges_m[0];
            let middle_m = |column: usize| f64::midpoint(x[column], x[column + 1]);
            let after = (0..x.len() - 1).filter(|c| middle_m(*c) < x_m).count();
            // What conducts well, and is near, decides more of the temperature.
            let near = [after.checked_sub(1), (after < x.len() - 1).then_some(after)];
            let (heat, weight) = near
                .into_iter()
                .flatten()
                .flat_map(|column| [(column, row), (column, row + 1)])
                .map(|(column, row)| {
                    let (temperature_c, conductance) = part(column, row);
                    let weight = conductance / (middle_m(column) - x_m).abs();
                    (temperature_c * weight, weight)
                })
                .fold((0.0, 0.0), |sum, one| (sum.0 + one.0, sum.1 + one.1));
            heat / weight
        }
    }

    #[test]
    fn a_layered_wall_gives_its_u_value() {
        let blocks = [
            air([-0.1, 0.0, 0.0], [0.0, 1.0, 1.0], 0.0, 0.04),
            solid([0.0, 0.0, 0.0], [0.2, 1.0, 1.0], 0.036),
            solid([0.2, 0.0, 0.0], [0.35, 1.0, 1.0], 1.7),
            air([0.35, 0.0, 0.0], [0.45, 1.0, 1.0], 20.0, 0.13),
        ];
        let u = 1.0 / (0.04 + 0.2 / 0.036 + 0.15 / 1.7 + 0.13);
        let Settled { solution, heat_w } = solve(&blocks, |_| 20.0 * u).unwrap();
        assert!((heat_w / 20.0 - u).abs() < 1e-9);
        assert!((solution.heat_from_w(20.0) / 20.0 - u).abs() < 1e-9);
        // As much leaves on the cold side.
        assert!((solution.heat_from_w(0.0) + 20.0 * u).abs() < 1e-6);
        for surface in solution.surfaces().filter(|s| s.air_c == 20.0) {
            assert!((surface.surface_c - (20.0 - 20.0 * u * 0.13)).abs() < 1e-6);
        }
    }

    /// A square column with one warm side, which has a known series for its temperatures. This is
    /// the first reference case of the standard: every point within 0.1 K.
    #[test]
    fn a_column_with_known_surfaces_follows_the_exact_answer() {
        let (width, height) = (1.0, 2.0);
        let zero = 1e-9;
        let blocks = [
            solid([0.0, 0.0, 0.0], [width, height, 1.0], 1.0),
            air([-0.1, 0.0, 0.0], [0.0, height, 1.0], 0.0, zero),
            air([width, 0.0, 0.0], [width + 0.1, height, 1.0], 0.0, zero),
            air([0.0, -0.1, 0.0], [width, 0.0, 1.0], 0.0, zero),
            air([0.0, height, 0.0], [width, height + 0.1, 1.0], 20.0, zero),
        ];
        let exact = |x: f64, y: f64| -> f64 {
            (0..60)
                .map(|n| f64::from(2 * n + 1) * PI)
                .map(|k| {
                    let share = (k * (y - height)).exp() * (1.0 - (-2.0 * k * y).exp())
                        / (1.0 - (-2.0 * k * height).exp());
                    80.0 / k * (k * x).sin() * share
                })
                .sum()
        };
        let solution = Solution::new(
            &blocks,
            [
                Fineness {
                    smallest_m: 0.01,
                    growth: 1.0,
                    share_of_thin: 1.0,
                },
                Fineness {
                    smallest_m: 0.01,
                    growth: 1.0,
                    share_of_thin: 1.0,
                },
                Fineness {
                    smallest_m: f64::MAX,
                    growth: 1.5,
                    share_of_thin: 1.0,
                },
            ],
        )
        .unwrap();
        for (cell, temperature_c) in solution.temperatures_c.iter().enumerate() {
            let [x, y, _] = solution.cells.place(cell);
            let middle = |axis: usize, i: usize| {
                f64::midpoint(solution.edges_m[axis][i], solution.edges_m[axis][i + 1])
            };
            let (x, y) = (middle(0, x), middle(1, y));
            // The corners, where 20 °C meets 0 °C, have no single temperature.
            if (0.05..0.95).contains(&x) && (0.05..1.95).contains(&y) {
                let difference = (temperature_c - exact(x, y)).abs();
                assert!(difference < 0.1, "{x} {y}: {difference}");
            }
        }
    }

    /// Millimetres, for the reference cases below.
    fn flat(from: [f64; 2], to: [f64; 2], conductivity_w_mk: f64) -> Block {
        solid(
            [from[0] / 1000.0, from[1] / 1000.0, 0.0],
            [to[0] / 1000.0, to[1] / 1000.0, 1.0],
            conductivity_w_mk,
        )
    }

    /// The second reference case: an insulated panel with an aluminium edge, 500 x 47.5 mm.
    #[test]
    fn a_panel_with_a_metal_edge_gives_the_temperatures_of_the_standard() {
        let aluminium = 230.0;
        let blocks = [
            flat([0.0, 0.0], [500.0, 6.0], 1.15),
            flat([0.0, 6.0], [500.0, 46.0], 0.029),
            flat([0.0, 6.0], [15.0, 11.0], 0.12),
            flat([0.0, 11.0], [15.0, 12.5], aluminium),
            flat([0.0, 12.5], [1.5, 46.0], aluminium),
            flat([0.0, 46.0], [500.0, 47.5], aluminium),
            air([0.0, -0.01, 0.0], [0.5, 0.0, 1.0], 0.0, 0.06),
            air([0.0, 0.0475, 0.0], [0.5, 0.0575, 1.0], 20.0, 0.11),
        ];
        let heat_w = solve(&blocks, |_| 0.0).unwrap().heat_w;
        assert!((heat_w - 9.5).abs() < 0.1, "{heat_w}");
        // The points lie where materials meet, so they need cells close to them.
        let close = Fineness {
            smallest_m: 0.0002,
            growth: 1.3,
            share_of_thin: 1.0,
        };
        let whole = Fineness {
            smallest_m: f64::MAX,
            ..close
        };
        let solution = Solution::new(&blocks, [close, close, whole]).unwrap();
        for ([x, y], expected) in [
            ([0.0, 0.0], 7.1),
            ([500.0, 0.0], 0.8),
            ([0.0, 6.0], 7.9),
            ([15.0, 6.0], 6.3),
            ([500.0, 6.0], 0.8),
            ([0.0, 11.0], 16.4),
            ([15.0, 11.0], 16.3),
            ([0.0, 47.5], 16.8),
            ([500.0, 47.5], 18.3),
        ] {
            let found = solution.at(x / 1000.0, y / 1000.0);
            assert!(
                (found - expected).abs() < 0.11,
                "{x} {y}: {found} {expected}"
            );
        }
    }

    /// The fourth reference case: an iron bar through an insulating layer, in three dimensions.
    #[test]
    fn an_iron_bar_through_insulation_gives_the_answer_of_the_standard() {
        let blocks = [
            air([0.0, 0.0, -0.1], [1.0, 1.0, 0.0], 0.0, 0.1),
            solid([0.0, 0.0, 0.0], [1.0, 1.0, 0.2], 0.1),
            air([0.0, 0.0, 0.2], [1.0, 1.0, 0.7], 1.0, 0.1),
            solid([0.45, 0.475, 0.0], [0.55, 0.525, 0.6], 50.0),
        ];
        let Settled { solution, heat_w } = solve(&blocks, |_| 0.0).unwrap();
        assert!((heat_w / 0.540 - 1.0).abs() < 0.01, "{heat_w}");
        let outside = solution.surfaces().filter(|s| s.air_c == 0.0);
        let warmest_c = outside.map(|s| s.surface_c).fold(0.0, f64::max);
        assert!((warmest_c - 0.805).abs() < 0.005, "{warmest_c}");
    }

    #[test]
    fn what_cannot_be_solved_says_why() {
        let wall = [
            air([-0.1, 0.0, 0.0], [0.0, 1.0, 1.0], 0.0, 0.04),
            solid([0.0, 0.0, 0.0], [0.2, 1.0, 1.0], 0.036),
            air([0.2, 0.0, 0.0], [0.3, 1.0, 1.0], 20.0, 0.13),
        ];
        let solve = |blocks: &[Block]| solve(blocks, |_| 0.0).map(|_| ()).unwrap_err();
        let mut blocks = wall.to_vec();
        blocks.push(solid([5.0, 0.0, 0.0], [6.0, 1.0, 1.0], 1.0));
        assert_eq!(solve(&blocks), Unsolved::Loose);
        assert_eq!(solve(&[]), Unsolved::Loose);
        // Half a millimetre that nobody has filled, between the wall and what is inside it.
        let gap = [
            wall[0],
            wall[1],
            solid([0.2005, 0.0, 0.0], [0.35, 1.0, 1.0], 1.7),
            air([0.35, 0.0, 0.0], [0.45, 1.0, 1.0], 20.0, 0.13),
        ];
        assert_eq!(solve(&gap), Unsolved::Apart);
    }

    /// Steel through 200 mm of insulation and 50 mm into concrete. The answers were worked out with
    /// another program, with cells down to a quarter of a millimetre.
    #[test]
    fn thin_fasteners_are_solved_as_exactly_as_thick_ones() {
        for (thick_m, conductivity_w_mk, wide_m, expected) in
            [(0.010, 50.0, 0.6, 0.00645), (0.005, 17.0, 1.0, 0.00134)]
        {
            let (from, to) = ((wide_m - thick_m) / 2.0, f64::midpoint(wide_m, thick_m));
            let blocks = [
                air([0.0, 0.0, -0.1], [wide_m, wide_m, 0.0], 0.0, 0.04),
                solid([0.0, 0.0, 0.0], [wide_m, wide_m, 0.2], 0.036),
                solid([0.0, 0.0, 0.2], [wide_m, wide_m, 0.35], 1.7),
                air([0.0, 0.0, 0.35], [wide_m, wide_m, 0.45], 20.0, 0.13),
                solid([from, from, 0.0], [to, to, 0.25], conductivity_w_mk),
            ];
            let u = 1.0 / (0.04 + 0.2 / 0.036 + 0.15 / 1.7 + 0.13);
            let wall_w = 20.0 * u * wide_m * wide_m;
            let heat_w = solve(&blocks, |_| wall_w).unwrap().heat_w;
            let found = (heat_w - wall_w) / 20.0;
            assert!((found / expected - 1.0).abs() < 0.02, "{found} {expected}");
        }
    }
}
