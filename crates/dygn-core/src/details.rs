//! Thermal bridges worked out from how a detail is built, instead of taken from a table.
//!
//! What passes through the detail, less what the building parts in it let through on their own, is
//! the thermal bridge (SS-EN ISO 10211). The parts are found where the drawing is cut off, so that
//! their U-values are exactly those of the drawing.

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};

use crate::conduction_grid::{Block, Medium, Settled, Solution, solve};
use crate::model::{Detail, Fill};

pub use crate::conduction_grid::Unsolved;

const INDOORS_C: f64 = 20.0;
const OUTDOORS_C: f64 = 0.0;
/// U-values closer than this, as a share, belong to the same building part.
const SAME_U: f64 = 1e-6;
/// Details whose answers are kept, so that only one that changes is solved again.
const MOST_KEPT: usize = 64;

/// A building part that the detail is cut from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flank {
    pub u_w_m2k: f64,
    /// Its length in the drawing, or its area in three dimensions, measured on the inside.
    pub size: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    /// All heat that passes for each degree: W/mK along a line, W/K for a point.
    pub coupling_w_k: f64,
    pub flanks: Vec<Flank>,
    /// The length of what else parts indoors from outdoors, such as a window frame or a post
    /// between two walls. Its heat is in the thermal bridge.
    pub left_out_m: f64,
    /// Whether every part that is cut off has been deducted. Ground has no other side to find.
    pub is_closed: bool,
    /// The thermal bridge: ψ in W/mK along a line, χ in W/K for a point.
    pub value_w_k: f64,
    /// The coldest surface indoors: 0 when it is as cold as outdoors and 1 when as warm as indoors.
    pub temperature_factor: f64,
    pub picture: Picture,
}

/// The detail cut through its middle, seen from the front.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    x_m: Vec<f64>,
    y_m: Vec<f64>,
    cells: Vec<Seen>,
}

/// What can be seen at a point. Temperatures are shares of the way from outdoors to indoors.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seen {
    Nothing,
    Air(f64),
    Solid(f64),
}

fn share(temperature_c: f64) -> f64 {
    (temperature_c - OUTDOORS_C) / (INDOORS_C - OUTDOORS_C)
}

fn is_solid(medium: Option<Medium>) -> bool {
    matches!(medium, Some(Medium::Solid { .. }))
}

fn air(medium: Option<Medium>) -> Option<(f64, f64)> {
    match medium {
        Some(Medium::Air {
            temperature_c,
            surface_m2k_w,
        }) => Some((temperature_c, surface_m2k_w)),
        _ => None,
    }
}

/// A row of solid cells between indoors and outdoors.
#[derive(Clone, Copy, Debug)]
struct Crossing {
    u_w_m2k: f64,
    /// The last cell of the room and the first of the solid, along the row.
    room: usize,
    surface: usize,
    /// The first cell of the air outdoors.
    outside: usize,
}

impl Crossing {
    /// Whether it starts and ends where another does.
    fn is_in_line_with(&self, other: &Self) -> bool {
        self.room == other.room && self.surface == other.surface && self.outside == other.outside
    }

    /// Whether it goes through the same building part as another, at the same place.
    fn continues_in(&self, other: &Self) -> bool {
        self.is_in_line_with(other) && (self.u_w_m2k / other.u_w_m2k - 1.0).abs() < SAME_U
    }
}

/// A building part and the columns of the drawing that it goes on over.
struct Reach {
    crossing: Crossing,
    columns: Range<usize>,
}

struct Row<'a> {
    solution: &'a Solution,
    along: usize,
    /// The place of the row. What it has along the row isn't used.
    at: [usize; 3],
}

impl Row<'_> {
    fn medium(&self, index: usize) -> Option<Medium> {
        let mut place = self.at;
        place[self.along] = index;
        self.solution.medium_at(place)
    }

    fn resistance_m2k_w(&self, cells: Range<usize>) -> f64 {
        let edges_m = &self.solution.edges_m[self.along];
        cells
            .filter_map(|index| match self.medium(index)? {
                Medium::Solid { conductivity_w_mk } => {
                    Some((edges_m[index + 1] - edges_m[index]) / conductivity_w_mk)
                }
                Medium::Air { .. } => None,
            })
            .sum()
    }

    /// The solids that separate indoors from outdoors, and whether some solid with the room on one
    /// side has nothing on the other.
    fn crossings(&self) -> (Vec<Crossing>, bool) {
        let count = self.solution.counts()[self.along];
        let mut crossings = Vec::new();
        let mut has_open = false;
        let mut index = 0;
        while index < count {
            if !is_solid(self.medium(index)) {
                index += 1;
                continue;
            }
            let start = index;
            while index < count && is_solid(self.medium(index)) {
                index += 1;
            }
            let before = start.checked_sub(1).and_then(|i| air(self.medium(i)));
            let after = (index < count).then(|| air(self.medium(index))).flatten();
            match (before, after) {
                (Some((a_c, a)), Some((b_c, b))) if a_c != b_c => {
                    let (room, surface, outside) = if a_c > b_c {
                        (start - 1, start, index)
                    } else {
                        (index, index - 1, start - 1)
                    };
                    let u_w_m2k = 1.0 / (a + self.resistance_m2k_w(start..index) + b);
                    crossings.push(Crossing {
                        u_w_m2k,
                        room,
                        surface,
                        outside,
                    });
                }
                (Some((air_c, _)), None) | (None, Some((air_c, _))) if air_c == INDOORS_C => {
                    has_open = true;
                }
                _ => {}
            }
        }
        (crossings, has_open)
    }
}

/// Finds the building parts of a drawing in two dimensions.
struct Edges<'a> {
    solution: &'a Solution,
    passes_partitions: bool,
}

impl Edges<'_> {
    fn row(&self, along: usize, column: usize) -> Row<'_> {
        let mut at = [0; 3];
        at[1 - along] = column;
        Row {
            solution: self.solution,
            along,
            at,
        }
    }

    fn count(&self, across: usize) -> usize {
        self.solution.counts()[across]
    }

    fn length_m(&self, across: usize, columns: &Range<usize>) -> f64 {
        let edges_m = &self.solution.edges_m[across];
        edges_m[columns.end] - edges_m[columns.start]
    }

    /// The columns where something holds, from one side of the drawing and inwards.
    fn columns(
        &self,
        across: usize,
        from_end: bool,
        holds: impl Fn(usize) -> bool,
    ) -> Range<usize> {
        let count = self.count(across);
        if from_end {
            (0..count).rev().find(|c| !holds(*c)).map_or(0, |c| c + 1)..count
        } else {
            0..(0..count).find(|c| !holds(*c)).unwrap_or(count)
        }
    }

    /// The parts that the drawing is cut through at both ends of an axis.
    fn across(&self, across: usize) -> Found {
        let along = 1 - across;
        let count = self.count(across);
        let (first, first_open) = self.row(along, 0).crossings();
        let (mut last, last_open) = self.row(along, count - 1).crossings();
        let mut reaches = Vec::new();
        let mut rest = Vec::new();
        for crossing in first {
            let same = last.iter().position(|other| crossing.continues_in(other));
            let surface = self.surface(&crossing, across, false);
            match same {
                // The same wall on both sides, past a stud or the end of a floor.
                Some(place) if surface.len() == count || self.passes_partitions => {
                    last.remove(place);
                    reaches.push(Reach {
                        crossing,
                        columns: 0..count,
                    });
                }
                _ => rest.push(self.reach(crossing, across, false)),
            }
        }
        let mut last: Vec<Reach> = last
            .into_iter()
            .map(|crossing| self.reach(crossing, across, true))
            .collect();
        let mut shared_m = 0.0;
        if let ([a], [b]) = (&rest[..], &last[..])
            && self.passes_partitions
            && self.is_partition(across, a, b)
        {
            // Two walls meet at it, and each is measured to its middle.
            shared_m = self.length_m(across, &(a.columns.end..b.columns.start)) / 2.0;
        }
        rest.append(&mut last);
        let flank = |reach: &Reach, more_m: f64| Flank {
            u_w_m2k: reach.crossing.u_w_m2k,
            size: self.length_m(across, &reach.columns) + more_m,
        };
        let flanks = reaches.iter().map(|reach| flank(reach, 0.0));
        let flanks = flanks.chain(rest.iter().map(|reach| flank(reach, shared_m)));
        let flanks = flanks.collect();
        reaches.append(&mut rest);
        Found {
            flanks,
            is_open: first_open || last_open,
            left_out_m: if shared_m > 0.0 {
                0.0
            } else {
                self.left_out_m(across, &reaches)
            },
        }
    }

    /// How far a part goes on: as long as the surface towards the room does, or as the layers
    /// behind it stay the same when the surface goes all the way.
    fn reach(&self, crossing: Crossing, across: usize, from_end: bool) -> Reach {
        let surface = self.surface(&crossing, across, from_end);
        let columns = if surface.len() == self.count(across) {
            self.columns(across, from_end, |column| {
                let (crossings, _) = self.row(1 - across, column).crossings();
                crossings.iter().any(|other| crossing.continues_in(other))
            })
        } else {
            surface
        };
        Reach { crossing, columns }
    }

    /// Where the surface towards the room goes on.
    fn surface(&self, crossing: &Crossing, across: usize, from_end: bool) -> Range<usize> {
        self.columns(across, from_end, |column| {
            let row = self.row(1 - across, column);
            air(row.medium(crossing.room)).is_some() && is_solid(row.medium(crossing.surface))
        })
    }

    /// Whether what stands between two parts only parts them: a floor or an inner wall that goes
    /// on into the building, or a post in a wall that is in line on both sides of it. A window
    /// frame is neither, and has a U-value of its own.
    fn is_partition(&self, across: usize, a: &Reach, b: &Reach) -> bool {
        let mut between = a.columns.end..b.columns.start;
        let has_crossing = |column| !self.row(1 - across, column).crossings().0.is_empty();
        a.crossing.is_in_line_with(&b.crossing) || !between.any(has_crossing)
    }

    /// The length where solids part indoors from outdoors without belonging to a part that the
    /// drawing is cut through.
    fn left_out_m(&self, across: usize, reaches: &[Reach]) -> f64 {
        (0..self.count(across))
            .filter(|column| {
                let (crossings, _) = self.row(1 - across, *column).crossings();
                let is_in = |reach: &&Reach| reach.columns.contains(column);
                crossings.len() > reaches.iter().filter(is_in).count()
            })
            .map(|column| self.length_m(across, &(column..column + 1)))
            .sum()
    }
}

/// What the drawing is cut through.
struct Found {
    flanks: Vec<Flank>,
    /// Whether some part can't be found, as it has nothing on its other side.
    is_open: bool,
    left_out_m: f64,
}

/// The plane building part that a point sits in: the same at all four corners of the drawing.
fn plane_part(solution: &Solution) -> Option<Flank> {
    (0..3).find_map(|along| {
        let [a, b] = [(along + 1) % 3, (along + 2) % 3];
        let last = solution.counts().map(|count| count - 1);
        let corners = [(0, 0), (0, last[b]), (last[a], 0), (last[a], last[b])];
        let mut parts = corners.into_iter().map(|(in_a, in_b)| {
            let mut at = [0; 3];
            (at[a], at[b]) = (in_a, in_b);
            let row = Row {
                solution,
                along,
                at,
            };
            match row.crossings().0[..] {
                [only] => Some(only),
                _ => None,
            }
        });
        let first = parts.next()??;
        let is_plane = parts.all(|part| part.is_some_and(|part| first.continues_in(&part)));
        let length_m = |axis: usize| {
            let edges_m = &solution.edges_m[axis];
            edges_m[edges_m.len() - 1] - edges_m[0]
        };
        is_plane.then(|| Flank {
            u_w_m2k: first.u_w_m2k,
            size: length_m(a) * length_m(b),
        })
    })
}

fn found(detail: &Detail, solution: &Solution) -> Found {
    if detail.is_point {
        let part = plane_part(solution);
        return Found {
            flanks: part.into_iter().collect(),
            is_open: part.is_none(),
            left_out_m: 0.0,
        };
    }
    let edges = Edges {
        solution,
        passes_partitions: detail.passes_partitions,
    };
    let [mut one, other] = [0, 1].map(|across| edges.across(across));
    one.flanks.extend(other.flanks);
    Found {
        is_open: one.flanks.is_empty() || one.is_open || other.is_open,
        left_out_m: one.left_out_m + other.left_out_m,
        flanks: one.flanks,
    }
}

/// Heat that passes the parts on their own for each degree.
fn own_w_k(flanks: &[Flank]) -> f64 {
    flanks.iter().map(|flank| flank.u_w_m2k * flank.size).sum()
}

fn blocks(detail: &Detail) -> Vec<Block> {
    detail
        .blocks
        .iter()
        .map(|block| {
            let (z_m, depth_m) = if detail.is_point {
                (block.z_m, block.depth_m)
            } else {
                (0.0, 1.0)
            };
            Block {
                from_m: [block.x_m, block.y_m, z_m],
                to_m: [
                    block.x_m + block.width_m,
                    block.y_m + block.height_m,
                    z_m + depth_m,
                ],
                medium: match &block.fill {
                    Fill::Solid(material) => Medium::Solid {
                        conductivity_w_mk: material.conductivity_w_mk,
                    },
                    Fill::Indoors { surface_m2k_w } => Medium::Air {
                        temperature_c: INDOORS_C,
                        surface_m2k_w: *surface_m2k_w,
                    },
                    Fill::Outdoors { surface_m2k_w } => Medium::Air {
                        temperature_c: OUTDOORS_C,
                        surface_m2k_w: *surface_m2k_w,
                    },
                },
            }
        })
        .collect()
}

fn picture(solution: &Solution) -> Picture {
    let [columns, rows, slices] = solution.counts();
    let mut cells = Vec::with_capacity(columns * rows);
    for row in 0..rows {
        for column in 0..columns {
            let place = [column, row, slices / 2];
            cells.push(match solution.medium_at(place) {
                None => Seen::Nothing,
                Some(Medium::Air { temperature_c, .. }) => Seen::Air(share(temperature_c)),
                Some(Medium::Solid { .. }) => Seen::Solid(share(solution.temperature_c(place))),
            });
        }
    }
    let [x_m, y_m, _] = solution.edges_m.clone();
    Picture { x_m, y_m, cells }
}

impl Picture {
    /// From the lower left corner of the drawing to the upper right.
    pub fn corners_m(&self) -> [[f64; 2]; 2] {
        let ends = |edges: &[f64]| (edges[0], edges[edges.len() - 1]);
        let ((left, right), (bottom, top)) = (ends(&self.x_m), ends(&self.y_m));
        [[left, bottom], [right, top]]
    }

    /// What there is at a point, with even temperatures between the cells.
    pub fn at(&self, x_m: f64, y_m: f64) -> Seen {
        let columns = self.x_m.len() - 1;
        let place = |edges: &[f64], at: f64| {
            (edges.partition_point(|edge| *edge <= at)).clamp(1, edges.len() - 1) - 1
        };
        let (column, row) = (place(&self.x_m, x_m), place(&self.y_m, y_m));
        let seen = |column: usize, row: usize| self.cells[row * columns + column];
        let Seen::Solid(here) = seen(column, row) else {
            return seen(column, row);
        };
        let middle = |edges: &[f64], i: usize| f64::midpoint(edges[i], edges[i + 1]);
        // The way towards the neighbour that the point leans to.
        let slope = |edges: &[f64], i: usize, at: f64, of: &dyn Fn(usize) -> Seen| {
            let next = if at < middle(edges, i) {
                i.checked_sub(1)
            } else {
                Some(i + 1).filter(|next| *next < edges.len() - 1)
            };
            match next.map(|next| (next, of(next))) {
                Some((next, Seen::Solid(there))) => {
                    let way = (at - middle(edges, i)) / (middle(edges, next) - middle(edges, i));
                    (there - here) * way
                }
                _ => 0.0,
            }
        };
        let sideways = slope(&self.x_m, column, x_m, &|column| seen(column, row));
        let upwards = slope(&self.y_m, row, y_m, &|row| seen(column, row));
        Seen::Solid((here + sideways + upwards).clamp(0.0, 1.0))
    }
}

fn work_out(detail: &Detail) -> Result<Outcome, Unsolved> {
    let given: f64 = detail
        .deductions
        .iter()
        .map(|deduction| deduction.value * deduction.size)
        .sum();
    let between_k = INDOORS_C - OUTDOORS_C;
    let Settled { solution, heat_w } = solve(&blocks(detail), |solution| {
        (own_w_k(&found(detail, solution).flanks) + given) * between_k
    })?;
    let coupling_w_k = heat_w / between_k;
    let Found {
        flanks,
        is_open,
        left_out_m,
    } = found(detail, &solution);
    let coldest_c = solution
        .surfaces()
        .filter(|surface| surface.air_c == INDOORS_C)
        .map(|surface| surface.surface_c)
        .fold(INDOORS_C, f64::min);
    Ok(Outcome {
        coupling_w_k,
        value_w_k: coupling_w_k - own_w_k(&flanks) - given,
        flanks,
        left_out_m,
        is_closed: !is_open || !detail.deductions.is_empty(),
        temperature_factor: share(coldest_c),
        picture: picture(&solution),
    })
}

pub type Answer = Result<Arc<Outcome>, Unsolved>;

/// Answers to details that have been solved, newest last.
static KEPT: Mutex<VecDeque<(Detail, Answer)>> = Mutex::new(VecDeque::new());

/// The name changes nothing.
fn nameless(detail: &Detail) -> Detail {
    Detail {
        id: 0,
        name: String::new(),
        ..detail.clone()
    }
}

/// The answer for a detail, when it has been worked out already.
pub fn known(detail: &Detail) -> Option<Answer> {
    let detail = nameless(detail);
    let kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    let found = kept.iter().find(|(other, _)| *other == detail);
    found.map(|(_, answer)| answer.clone())
}

/// Works out the thermal bridge of a detail that has passed validation.
pub fn outcome(detail: &Detail) -> Answer {
    if let Some(answer) = known(detail) {
        return answer;
    }
    let answer = work_out(detail).map(Arc::new);
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    let detail = nameless(detail);
    // Somebody else may have solved the same detail meanwhile.
    kept.retain(|(other, _)| *other != detail);
    if kept.len() == MOST_KEPT {
        kept.pop_front();
    }
    kept.push_back((detail, answer.clone()));
    answer
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library;
    use crate::model::{Deduction, DetailBlock, Material};

    fn solid(conductivity_w_mk: f64) -> Fill {
        Fill::Solid(Material {
            conductivity_w_mk,
            ..library::materials().remove(0)
        })
    }

    /// Millimetres: left, bottom, width and height.
    fn block(fill: Fill, [x, y, width, height]: [f64; 4]) -> DetailBlock {
        DetailBlock {
            fill,
            x_m: x / 1000.0,
            width_m: width / 1000.0,
            y_m: y / 1000.0,
            height_m: height / 1000.0,
            z_m: 0.0,
            depth_m: 1.0,
        }
    }

    const ROOM: Fill = Fill::Indoors {
        surface_m2k_w: 0.13,
    };
    const YARD: Fill = Fill::Outdoors {
        surface_m2k_w: 0.04,
    };

    fn detail(blocks: Vec<DetailBlock>) -> Detail {
        Detail {
            id: 1,
            name: "Detail".to_owned(),
            is_point: false,
            passes_partitions: true,
            blocks,
            deductions: Vec::new(),
        }
    }

    fn close(value: f64, expected: f64) -> bool {
        (value - expected).abs() < 1e-3 * expected.abs().max(0.1)
    }

    #[test]
    fn a_plain_wall_has_no_thermal_bridge() {
        let wall = detail(vec![
            block(YARD, [0.0, 0.0, 100.0, 1000.0]),
            block(solid(0.036), [100.0, 0.0, 200.0, 1000.0]),
            block(ROOM, [300.0, 0.0, 100.0, 1000.0]),
        ]);
        let outcome = outcome(&wall).unwrap();
        let u = 1.0 / (0.04 + 0.2 / 0.036 + 0.13);
        assert!(outcome.value_w_k.abs() < 1e-9 && outcome.is_closed);
        assert_eq!(outcome.flanks.len(), 1);
        assert!(close(outcome.flanks[0].u_w_m2k, u) && close(outcome.flanks[0].size, 1.0));
        assert!(close(outcome.temperature_factor, 1.0 - u * 0.13));
    }

    /// The corner of an even wall with known surface temperatures lets through 0.559 times its
    /// conductivity more than its inner lengths do, which is known exactly.
    #[test]
    fn a_corner_follows_the_exact_shape_factor() {
        let zero = 1e-6;
        let corner = detail(vec![
            block(solid(1.0), [0.0, 0.0, 1500.0, 1500.0]),
            block(
                Fill::Indoors {
                    surface_m2k_w: zero,
                },
                [300.0, 300.0, 1200.0, 1200.0],
            ),
            block(
                Fill::Outdoors {
                    surface_m2k_w: zero,
                },
                [-100.0, -100.0, 100.0, 1600.0],
            ),
            block(
                Fill::Outdoors {
                    surface_m2k_w: zero,
                },
                [-100.0, -100.0, 1600.0, 100.0],
            ),
        ]);
        let outcome = outcome(&corner).unwrap();
        assert_eq!(outcome.flanks.len(), 2);
        assert!(outcome.flanks.iter().all(|flank| close(flank.size, 1.2)));
        assert!(
            (outcome.value_w_k - 0.559).abs() < 0.01,
            "{}",
            outcome.value_w_k
        );
    }

    /// A concrete floor that goes through the insulation of the wall.
    fn floor_end(passes_partitions: bool) -> Detail {
        Detail {
            passes_partitions,
            ..detail(vec![
                block(YARD, [0.0, 0.0, 100.0, 2200.0]),
                block(solid(0.036), [100.0, 0.0, 200.0, 2200.0]),
                block(ROOM, [300.0, 0.0, 1000.0, 2200.0]),
                block(solid(1.7), [100.0, 1000.0, 1200.0, 200.0]),
            ])
        }
    }

    #[test]
    fn a_wall_is_measured_past_a_floor_or_up_to_it() {
        let u = 1.0 / (0.04 + 0.2 / 0.036 + 0.13);
        let past = outcome(&floor_end(true)).unwrap();
        let up_to = outcome(&floor_end(false)).unwrap();
        assert!(past.is_closed && up_to.is_closed);
        let sizes = |o: &Outcome| o.flanks.iter().map(|f| f.size).collect::<Vec<_>>();
        assert!(close(sizes(&past)[0], 2.2) && sizes(&past).len() == 1);
        assert!(close(sizes(&up_to)[0], 1.0) && close(sizes(&up_to)[1], 1.0));
        assert!(close(up_to.value_w_k - past.value_w_k, 0.2 * u));
        // Concrete straight through is one of the worst thermal bridges there are.
        assert!((0.5..1.2).contains(&past.value_w_k), "{}", past.value_w_k);
        assert!(past.temperature_factor < 0.95);
    }

    #[test]
    fn a_wall_that_changes_is_divided_where_it_changes() {
        let wall = detail(vec![
            block(YARD, [0.0, 0.0, 100.0, 2000.0]),
            block(solid(0.036), [100.0, 0.0, 200.0, 1200.0]),
            block(solid(0.18), [100.0, 1200.0, 200.0, 800.0]),
            block(ROOM, [300.0, 0.0, 100.0, 2000.0]),
        ]);
        let outcome = outcome(&wall).unwrap();
        let mut sizes: Vec<f64> = outcome.flanks.iter().map(|flank| flank.size).collect();
        sizes.sort_by(f64::total_cmp);
        assert!(close(sizes[0], 0.8) && close(sizes[1], 1.2) && sizes.len() == 2);
    }

    /// A wall with something 200 mm wide in the middle, and another wall above it.
    fn two_walls(upper_w_mk: f64, middle: DetailBlock) -> Detail {
        detail(vec![
            block(YARD, [0.0, 0.0, 100.0, 2000.0]),
            block(solid(0.036), [100.0, 0.0, 200.0, 1000.0]),
            block(solid(upper_w_mk), [100.0, 1000.0, 200.0, 1000.0]),
            block(ROOM, [300.0, 0.0, 1000.0, 2000.0]),
            middle,
        ])
    }

    #[test]
    fn what_parts_two_walls_is_shared_by_them_even_when_they_differ() {
        let post = block(solid(0.13), [100.0, 900.0, 200.0, 200.0]);
        let floor = block(solid(1.7), [150.0, 900.0, 1150.0, 200.0]);
        for middle in [post, floor] {
            let same = outcome(&two_walls(0.036, middle.clone())).unwrap();
            let nearly = outcome(&two_walls(0.0361, middle.clone())).unwrap();
            assert_eq!((same.flanks.len(), nearly.flanks.len()), (1, 2));
            assert!(nearly.flanks.iter().all(|flank| close(flank.size, 1.0)));
            assert!((nearly.value_w_k / same.value_w_k - 1.0).abs() < 0.01);
            assert_eq!((same.left_out_m, nearly.left_out_m), (0.0, 0.0));
            let up_to = outcome(&Detail {
                passes_partitions: false,
                ..two_walls(0.0361, middle)
            });
            assert!(up_to.unwrap().flanks.iter().all(|f| close(f.size, 0.9)));
        }
    }

    #[test]
    fn a_window_frame_is_left_for_the_user_to_deduct() {
        let pane = |y: f64, height: f64| block(solid(0.03), [200.0, y, 30.0, height]);
        let mut window = detail(vec![
            block(YARD, [0.0, 0.0, 200.0, 2000.0]),
            block(ROOM, [200.0, 0.0, 200.0, 2000.0]),
            block(solid(0.036), [100.0, 0.0, 200.0, 1000.0]),
            pane(1100.0, 900.0),
            block(solid(0.13), [180.0, 1000.0, 70.0, 100.0]),
        ]);
        let found = outcome(&window).unwrap();
        assert!(found.is_closed && close(found.left_out_m, 0.1));
        let sizes: Vec<f64> = found.flanks.iter().map(|flank| flank.size).collect();
        assert!(close(sizes[0], 1.0) && close(sizes[1], 0.9), "{sizes:?}");
        // Without a frame there is nothing to tell about.
        window.blocks.truncate(3);
        window.blocks.push(pane(1000.0, 1000.0));
        assert_eq!(outcome(&window).unwrap().left_out_m, 0.0);
    }

    #[test]
    fn a_floor_on_the_ground_asks_for_its_own_deduction() {
        let mut ground = detail(vec![
            block(solid(2.0), [0.0, 0.0, 6000.0, 3000.0]),
            block(YARD, [0.0, 3000.0, 2000.0, 1000.0]),
            block(solid(0.036), [2000.0, 2900.0, 4000.0, 300.0]),
            block(solid(0.036), [2000.0, 3000.0, 300.0, 1000.0]),
            block(ROOM, [2300.0, 3200.0, 3700.0, 800.0]),
        ]);
        let open = outcome(&ground).unwrap();
        // The wall is found, but not where the floor ends.
        assert_eq!(open.flanks.len(), 1);
        assert!(!open.is_closed);
        ground.deductions.push(Deduction {
            name: "Golv".to_owned(),
            value: 0.1,
            size: 3.7,
        });
        let closed = outcome(&ground).unwrap();
        assert!(closed.is_closed);
        assert!(close(open.value_w_k - closed.value_w_k, 0.37));
    }

    #[test]
    fn a_fastener_through_a_wall_is_a_point() {
        let plate = |fill: Fill, z: f64, depth: f64| DetailBlock {
            z_m: z,
            depth_m: depth,
            ..block(fill, [0.0, 0.0, 600.0, 600.0])
        };
        let mut wall = Detail {
            is_point: true,
            ..detail(vec![
                plate(YARD, -0.1, 0.1),
                plate(solid(0.036), 0.0, 0.2),
                plate(ROOM, 0.2, 0.1),
            ])
        };
        let plain = outcome(&wall).unwrap();
        assert!(plain.value_w_k.abs() < 1e-9 && plain.is_closed);
        assert!(close(plain.flanks[0].size, 0.36));
        wall.blocks.push(DetailBlock {
            z_m: 0.0,
            depth_m: 0.2,
            ..block(solid(50.0), [290.0, 290.0, 20.0, 20.0])
        });
        let fastened = outcome(&wall).unwrap();
        // At most the rod with free access to heat at both ends.
        let rod = 50.0 * 0.0004 / 0.2;
        assert!(
            (0.05 * rod..rod).contains(&fastened.value_w_k),
            "{}",
            fastened.value_w_k
        );
    }

    #[test]
    fn the_picture_goes_from_cold_to_warm() {
        let outcome = outcome(&floor_end(true)).unwrap();
        let picture = &outcome.picture;
        assert_eq!(picture.corners_m()[0], [0.0, 0.0]);
        let [right, top] = picture.corners_m()[1];
        assert!(close(right, 1.3) && close(top, 2.2));
        assert_eq!(picture.at(0.05, 0.5), Seen::Air(0.0));
        assert_eq!(picture.at(0.8, 0.5), Seen::Air(1.0));
        let mut before = 0.0;
        for step in 1..20 {
            let Seen::Solid(share) = picture.at(0.1 + f64::from(step) * 0.01, 0.3) else {
                panic!("the wall is solid");
            };
            assert!(share > before);
            before = share;
        }
    }

    #[test]
    fn a_solved_detail_is_remembered_whatever_it_is_called() {
        let mut wall = floor_end(true);
        wall.blocks[1].width_m = 0.2123;
        assert!(known(&wall).is_none());
        let first = outcome(&wall).unwrap();
        wall.name = "Annat namn".to_owned();
        assert!(Arc::ptr_eq(&first, &known(&wall).unwrap().unwrap()));
        wall.blocks[1].width_m = 0.2124;
        assert!(known(&wall).is_none());
    }
}
