//! A detail with a thermal bridge: how it is drawn, and what is worked out from it.

use std::time::Duration;

use dygn_core::details::{Answer, Outcome, Picture, Seen, Unsolved, known, outcome};
use dygn_core::model::{Detail, DetailBlock, Fill, Id, Project};
use dygn_core::validate::{Place, validate};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    App, AppContext as _, Bounds, Context, Entity, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, Task, Window, canvas, div, fill, point, px, rgb,
};
use rust_i18n::t;

use crate::fields::label;
use crate::format::{exact, number};
use crate::session::Session;
use crate::text::tr;
use crate::theme::palette;

/// Waits for a pause in the typing before solving.
const PAUSE: Duration = Duration::from_millis(250);
const LONGEST_SIDE: f32 = 420.0;
/// How finely a drawing is cut along its longest side.
const STEPS: usize = 210;
/// One color for each kelvin between 0 °C outdoors and 20 °C indoors.
const COLORS: usize = 20;
const COLD: [f64; 3] = [47.0, 111.0, 134.0];
const BETWEEN: [f64; 3] = [240.0, 232.0, 214.0];
const WARM: [f64; 3] = [200.0, 105.0, 26.0];
const OUTDOORS: u32 = 0x00E3_ECEF;
const INDOORS: u32 = 0x00FB_F1E4;
const NOTHING: u32 = 0x00FF_FFFF;
pub const LINE: u32 = 0x001D_2433;

/// A rectangle, as shares of the width and height from the upper left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Patch {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

/// The temperatures in a detail, and the lines between its materials.
pub struct Drawing {
    /// Width divided by height.
    pub shape: f64,
    pub areas: Vec<(Patch, u32)>,
    pub lines: Vec<Patch>,
}

fn blend(cold: [f64; 3], warm: [f64; 3], share: f64) -> u32 {
    cold.iter().zip(warm).fold(0, |color, (cold, warm)| {
        color << 8 | (cold + (warm - cold) * share).round() as u32
    })
}

fn color(seen: Seen) -> u32 {
    match seen {
        Seen::Nothing => NOTHING,
        Seen::Air(share) if share < 0.5 => OUTDOORS,
        Seen::Air(_) => INDOORS,
        Seen::Solid(share) => {
            let step = ((share * COLORS as f64) as usize).min(COLORS - 1);
            let share = step as f64 / (COLORS - 1) as f64;
            if share < 0.5 {
                blend(COLD, BETWEEN, share * 2.0)
            } else {
                blend(BETWEEN, WARM, share * 2.0 - 1.0)
            }
        }
    }
}

/// The lengths of the runs of equal values.
fn runs<T: PartialEq + Copy>(values: impl Iterator<Item = T>) -> Vec<(usize, usize, T)> {
    let mut runs: Vec<(usize, usize, T)> = Vec::new();
    for (index, value) in values.enumerate() {
        match runs.last_mut() {
            Some((_, length, same)) if *same == value => *length += 1,
            _ => runs.push((index, 1, value)),
        }
    }
    runs
}

fn is_same_fill(a: Option<&DetailBlock>, b: Option<&DetailBlock>) -> bool {
    match (a.map(|block| &block.fill), b.map(|block| &block.fill)) {
        (Some(Fill::Solid(a)), Some(Fill::Solid(b))) => a == b,
        (a, b) => a.map(std::mem::discriminant) == b.map(std::mem::discriminant),
    }
}

impl Drawing {
    pub fn new(detail: &Detail, picture: &Picture) -> Self {
        let [[left, bottom], [right, top]] = picture.corners_m();
        let (width_m, height_m) = (right - left, top - bottom);
        let step_m = width_m.max(height_m) / STEPS as f64;
        let steps = |length_m: f64| ((length_m / step_m).round() as usize).max(1);
        let (columns, rows) = (steps(width_m), steps(height_m));
        let at = |column: usize, row: usize| {
            (
                left + (column as f64 + 0.5) / columns as f64 * width_m,
                top - (row as f64 + 0.5) / rows as f64 * height_m,
            )
        };
        let patch = |column: f64, row: f64, width: f64, height: f64| Patch {
            left: column / columns as f64,
            top: row / rows as f64,
            width: width / columns as f64,
            height: height / rows as f64,
        };
        let mut areas = Vec::new();
        for row in 0..rows {
            let colors = (0..columns).map(|column| {
                let (x_m, y_m) = at(column, row);
                color(picture.at(x_m, y_m))
            });
            for (column, length, color) in runs(colors) {
                let area = patch(column as f64, row as f64, length as f64, 1.0);
                areas.push((area, color));
            }
        }

        // The cut through the middle of a point goes through the blocks that reach it.
        let ends_m = |far: bool| {
            let ends = detail
                .blocks
                .iter()
                .map(|b| b.z_m + if far { b.depth_m } else { 0.0 });
            if far {
                ends.fold(f64::NEG_INFINITY, f64::max)
            } else {
                ends.fold(f64::INFINITY, f64::min)
            }
        };
        let middle_m = f64::midpoint(ends_m(false), ends_m(true));
        let block = |column: usize, row: usize| {
            let (x_m, y_m) = at(column, row);
            detail.blocks.iter().rev().find(|block| {
                (block.x_m..block.x_m + block.width_m).contains(&x_m)
                    && (block.y_m..block.y_m + block.height_m).contains(&y_m)
                    && (!detail.is_point
                        || (block.z_m..block.z_m + block.depth_m).contains(&middle_m))
            })
        };
        const THIN: f64 = 0.5;
        let mut lines = Vec::new();
        for column in 1..columns {
            let changes = (0..rows).map(|r| !is_same_fill(block(column - 1, r), block(column, r)));
            for (row, length, _) in runs(changes).into_iter().filter(|(_, _, changes)| *changes) {
                lines.push(patch(column as f64, row as f64, THIN, length as f64));
            }
        }
        for row in 1..rows {
            let changes = (0..columns).map(|c| !is_same_fill(block(c, row - 1), block(c, row)));
            for (column, length, _) in runs(changes).into_iter().filter(|(_, _, c)| *c) {
                lines.push(patch(column as f64, row as f64, length as f64, THIN));
            }
        }
        Self {
            shape: width_m / height_m,
            areas,
            lines,
        }
    }
}

/// What has been worked out, one line for each figure: what, and its value.
pub fn figures(detail: &Detail, outcome: &Outcome) -> Vec<(SharedString, String)> {
    let (bridge, unit, size) = if detail.is_point {
        ("figure.chi", "W/K", "m²")
    } else {
        ("figure.psi", "W/mK", "m")
    };
    let mut figures = vec![
        (
            tr(bridge),
            format!("{} {unit}", number(outcome.value_w_k, 3)),
        ),
        (
            tr("figure.temperature_factor"),
            number(outcome.temperature_factor, 2),
        ),
        (
            tr("figure.coupling"),
            format!("{} {unit}", number(outcome.coupling_w_k, 3)),
        ),
    ];
    figures.extend(outcome.flanks.iter().map(|flank| {
        let what = format!(
            "U {} W/m²K × {} {size}",
            number(flank.u_w_m2k, 3),
            number(flank.size, 2)
        );
        let value = format!("−{} {unit}", number(flank.u_w_m2k * flank.size, 3));
        (what.into(), value)
    }));
    figures.extend(detail.deductions.iter().map(|deduction| {
        let what = format!(
            "{}: {} × {}",
            deduction.name,
            exact(deduction.value),
            exact(deduction.size)
        );
        let value = format!("{} {unit}", number(-deduction.value * deduction.size, 3));
        (what.into(), value)
    }));
    figures
}

/// What the user should know about the figures of a detail.
pub fn note(detail: &Detail, outcome: &Outcome) -> Option<SharedString> {
    if !outcome.is_closed {
        return Some(tr("detail.not_closed"));
    }
    // Whoever has deducted something has thought of it.
    (outcome.left_out_m > 0.0 && detail.deductions.is_empty()).then(|| {
        let length_mm = number(outcome.left_out_m * 1000.0, 0);
        t!("detail.left_out", length = length_mm)
            .into_owned()
            .into()
    })
}

/// Why nothing can be worked out from a detail.
pub fn unsolved(why: Unsolved) -> SharedString {
    tr(match why {
        Unsolved::Loose => "detail.loose",
        Unsolved::TooLarge => "detail.too_large",
        Unsolved::Apart => "detail.apart",
    })
}

/// The thermal bridge of a detail, once it has been worked out.
pub fn value(project: &Project, id: Id) -> Option<f64> {
    let outcome = known(project.detail(id)?)?.ok()?;
    outcome.is_closed.then_some(outcome.value_w_k)
}

/// Draws a detail and shows what it gives. Solves it anew when it has changed.
pub struct DetailView {
    session: Entity<Session>,
    id: Id,
    /// The latest answer, with the detail as it was then. Kept while a new one is worked out.
    latest: Option<(Detail, Answer)>,
    solving: Option<Task<()>>,
    _changes: Subscription,
}

impl DetailView {
    pub fn new(session: Entity<Session>, id: Id, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            let mut view = Self {
                _changes: cx.observe(&session, |view: &mut Self, _, cx| view.follow(cx)),
                session,
                id,
                latest: None,
                solving: None,
            };
            view.follow(cx);
            view
        })
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let project = self.session.read(cx).project();
        let Some(detail) = project.detail(self.id).cloned() else {
            return;
        };
        let is_here =
            |finding: &dygn_core::validate::Finding| finding.place == Place::Detail(self.id);
        if validate(project).iter().any(is_here) {
            self.latest = None;
            self.solving = None;
            return;
        }
        if let Some(answer) = known(&detail) {
            self.latest = Some((detail, answer));
            self.solving = None;
            return;
        }
        // Replacing the task drops the one before it.
        self.solving = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            let answer = cx.background_spawn(async move {
                let answer = outcome(&detail);
                (detail, answer)
            });
            let answer = answer.await;
            // The page can have been left in the meantime.
            let _ = this.update(cx, |view, cx| {
                view.latest = Some(answer);
                view.solving = None;
                cx.notify();
            });
        }));
    }
}

fn picture(drawing: Drawing) -> impl IntoElement {
    let shape = drawing.shape as f32;
    let (width, height) = if shape > 1.0 {
        (LONGEST_SIDE, LONGEST_SIDE / shape)
    } else {
        (LONGEST_SIDE * shape, LONGEST_SIDE)
    };
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let place = |patch: &Patch| {
                let at = |left: f64, top: f64| {
                    point(
                        bounds.left() + bounds.size.width * left as f32,
                        bounds.top() + bounds.size.height * top as f32,
                    )
                };
                let from = at(patch.left, patch.top);
                let to = at(patch.left + patch.width, patch.top + patch.height);
                Bounds::from_corners(from, to)
            };
            for (patch, color) in &drawing.areas {
                window.paint_quad(fill(place(patch), rgb(*color)));
            }
            for patch in &drawing.lines {
                window.paint_quad(fill(place(patch), rgb(LINE)));
            }
        },
    )
    .w(px(width))
    .h(px(height))
}

/// Which color is which temperature.
fn scale(cx: &App) -> impl IntoElement {
    let step = |i: usize| {
        let share = (i as f64 + 0.5) / COLORS as f64;
        div()
            .w(px(8.0))
            .h(px(10.0))
            .bg(rgb(color(Seen::Solid(share))))
    };
    h_flex()
        .gap_2()
        .child(label(tr("detail.outdoors"), cx))
        .child(h_flex().children((0..COLORS).map(step)))
        .child(label(tr("detail.indoors"), cx))
}

impl Render for DetailView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let Some((detail, answer)) = &self.latest else {
            let text = if self.solving.is_some() {
                "status.calculating"
            } else {
                "status.invalid"
            };
            return div().child(label(tr(text), cx));
        };
        let outcome = match answer {
            Ok(outcome) => outcome,
            Err(why) => return div().child(unsolved(*why)),
        };
        let rows = figures(detail, outcome)
            .into_iter()
            .enumerate()
            .map(|(i, (what, value))| {
                h_flex()
                    .justify_between()
                    .gap_4()
                    .py_1()
                    .border_b_1()
                    .border_color(p.line)
                    .text_size(px(if i == 0 { 16.0 } else { 13.0 }))
                    .child(what)
                    .child(SharedString::from(value))
            });
        let note = note(detail, outcome)
            .map(|text| div().p_3().rounded(px(4.0)).bg(p.accent_soft).child(text));
        // The figures belong to the drawing as it was before the latest change.
        let solving = self
            .solving
            .is_some()
            .then(|| label(tr("status.calculating"), cx));
        let drawing = Drawing::new(detail, &outcome.picture);
        div().child(
            h_flex()
                .flex_wrap()
                .items_start()
                .gap_8()
                .child(v_flex().gap_2().child(picture(drawing)).child(scale(cx)))
                .child(
                    v_flex()
                        .w(px(380.0))
                        .gap_2()
                        .children(note)
                        .children(solving)
                        .child(v_flex().children(rows)),
                ),
        )
    }
}

/// Why a project with details can't be calculated.
pub fn error(name: &str, why: Option<Unsolved>) -> SharedString {
    let why = why.map_or_else(|| tr("detail.not_closed"), unsolved);
    t!("error.detail", name = name, why = why)
        .into_owned()
        .into()
}

#[cfg(test)]
mod tests {
    use dygn_core::library;
    use dygn_core::model::Material;

    use super::*;

    fn drawn(detail: &Detail) -> Drawing {
        Drawing::new(detail, &outcome(detail).unwrap().picture)
    }

    #[test]
    fn a_drawing_covers_everything_once_and_shows_where_materials_meet() {
        let detail = library::detail();
        let drawing = drawn(&detail);
        assert!((drawing.shape - 1.45 / 2.2).abs() < 0.01);
        let covered: f64 = drawing.areas.iter().map(|(p, _)| p.width * p.height).sum();
        assert!((covered - 1.0).abs() < 1e-9, "{covered}");
        // Outdoors, insulation, concrete and indoors, from left to right.
        let upright = drawing.lines.iter().filter(|line| line.height > line.width);
        let mut lefts: Vec<f64> = upright.map(|line| line.left * 1.45).collect();
        lefts.sort_by(f64::total_cmp);
        lefts.dedup();
        for (found, expected) in lefts.iter().zip([0.1, 0.2, 0.3, 0.45]) {
            assert!((found - expected).abs() < 0.02, "{lefts:?}");
        }
        assert_eq!(lefts.len(), 4);
    }

    #[test]
    fn a_line_is_only_drawn_between_different_materials() {
        let mut detail = library::detail();
        let lines = drawn(&detail).lines.len();
        // The same concrete once more, inside the wall.
        let mut again = detail.blocks[2].clone();
        again.height_m = 0.5;
        detail.blocks.push(again.clone());
        assert_eq!(drawn(&detail).lines.len(), lines);
        again.fill = Fill::Solid(Material {
            name: "Stål".to_owned(),
            ..library::materials().remove(0)
        });
        detail.blocks.push(again);
        assert!(drawn(&detail).lines.len() > lines);
    }

    #[test]
    fn colors_go_from_cold_to_warm() {
        assert_eq!(color(Seen::Solid(0.0)), blend(COLD, WARM, 0.0));
        assert_eq!(color(Seen::Solid(1.0)), blend(COLD, WARM, 1.0));
        assert_ne!(color(Seen::Air(0.0)), color(Seen::Air(1.0)));
    }

    #[test]
    fn the_figures_add_up_to_the_thermal_bridge() {
        let detail = library::detail();
        let outcome = outcome(&detail).unwrap();
        let shown = figures(&detail, &outcome);
        // The bridge, the factor, everything, and the wall that is deducted.
        assert_eq!(shown.len(), 4);
        assert!(shown[0].1.starts_with(&number(outcome.value_w_k, 3)));
        assert!(shown[3].0.contains("2,20 m"), "{}", shown[3].0);
        let mut project = library::example_house();
        project.details.push(detail);
        assert_eq!(value(&project, 1), Some(outcome.value_w_k));
        assert_eq!(value(&project, 2), None);
    }
}
