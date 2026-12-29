//! Charts drawn by Dygn itself: monthly columns and curves.

use dygn_core::results::Balance;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, PathBuilder, SharedString,
    StatefulInteractiveElement as _, Styled as _, canvas, div, point, px, relative,
};
use rust_i18n::t;

use crate::flows::{EMITTED, Flow, SUPPLIED, total};
use crate::format::number;
use crate::text::tr;
use crate::theme::palette;

const AXIS_WIDTH: f32 = 56.0;
const MARK_WIDTH: f32 = 60.0;
const TICKS: f64 = 5.0;

/// A round step that divides `range` into about five.
fn nice_step(range: f64) -> f64 {
    let rough = (range / TICKS).max(1e-9);
    let power = 10_f64.powf(rough.log10().floor());
    let factor = [1.0, 2.0, 2.5, 5.0, 10.0]
        .into_iter()
        .find(|factor| factor * power >= rough)
        .unwrap_or(10.0);
    factor * power
}

/// The values to mark on an axis that covers `min` to `max`. Without anything to show, 0 to 1.
pub fn axis(min: f64, max: f64) -> Vec<f64> {
    let max = if max - min < 1e-6 { min + 1.0 } else { max };
    let step = nice_step(max - min);
    let (first, last) = ((min / step).floor() as i64, (max / step).ceil() as i64);
    (first..=last.max(first + 1))
        .map(|i| i as f64 * step)
        .collect()
}

/// As many as it takes to tell the marks apart: 0, 0,25 and 0,5.
fn decimals(ticks: &[f64]) -> usize {
    let step = ticks.get(1).unwrap_or(&1.0) - ticks.first().unwrap_or(&0.0);
    (0..6)
        .find(|decimals| {
            let scaled = step * 10_f64.powi(*decimals);
            (scaled - scaled.round()).abs() < 1e-6
        })
        .unwrap_or(6) as usize
}

/// Grid lines with their values, filling the parent. `child` is drawn on top of them.
fn with_axis(ticks: &[f64], height: f32, child: impl IntoElement, cx: &App) -> impl IntoElement {
    let p = palette(cx);
    let decimals = decimals(ticks);
    let last = (ticks.len() - 1).max(1) as f32;
    h_flex()
        .w_full()
        .h(px(height))
        .child(
            div()
                .relative()
                .w(px(AXIS_WIDTH))
                .h_full()
                .children(ticks.iter().enumerate().map(|(i, value)| {
                    div()
                        .absolute()
                        .right_2()
                        .top(relative(1.0 - i as f32 / last))
                        .mt(px(-8.0))
                        .text_size(px(11.0))
                        .text_color(p.quiet)
                        .child(number(*value, decimals))
                })),
        )
        .child(
            div()
                .relative()
                .flex_1()
                .h_full()
                .children((0..ticks.len()).map(|i| {
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top(relative(1.0 - i as f32 / last))
                        .h(px(1.0))
                        .bg(p.line)
                }))
                .child(div().absolute().top_0().left_0().size_full().child(child)),
        )
}

fn column(
    id: SharedString,
    flows: &'static [Flow],
    balance: &Balance,
    top: f64,
    title: SharedString,
    is_dark: bool,
) -> impl IntoElement {
    let lines: Vec<String> = std::iter::once(title.to_string())
        .chain(
            flows
                .iter()
                .filter(|flow| (flow.value)(balance) >= 0.5)
                .map(|flow| format!("{}: {} kWh", flow.name(), number((flow.value)(balance), 0))),
        )
        .collect();
    let tip: SharedString = lines.join("\n").into();
    v_flex()
        .id(id)
        .aria_label(tip.clone())
        .flex_1()
        .h_full()
        .justify_end()
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .children(flows.iter().rev().filter_map(|flow| {
            let share = (flow.value)(balance) / top;
            (share > 0.0).then(|| {
                div()
                    .w_full()
                    .h(relative(share as f32))
                    .flex_shrink_0()
                    .bg(flow.hsla(is_dark))
            })
        }))
}

/// For each month, heat in beside heat out.
pub fn months(balances: &[Balance; 12], height: f32, cx: &App) -> impl IntoElement {
    let highest = balances
        .iter()
        .map(|b| total(SUPPLIED, b).max(total(EMITTED, b)))
        .fold(1.0, f64::max);
    let ticks = axis(0.0, highest);
    let top = ticks.last().copied().unwrap_or(1.0);
    let name = |month: usize| tr(&format!("month.short_{}", month + 1));
    let is_dark = cx.theme().is_dark();
    let bars = h_flex()
        .size_full()
        .children(balances.iter().enumerate().map(|(month, balance)| {
            let heading = |key: &str| SharedString::from(format!("{}, {}", name(month), tr(key)));
            h_flex()
                .flex_1()
                .h_full()
                .px(px(5.0))
                .gap(px(2.0))
                .child(column(
                    format!("in-{month}").into(),
                    SUPPLIED,
                    balance,
                    top,
                    heading("chart.supplied"),
                    is_dark,
                ))
                .child(column(
                    format!("out-{month}").into(),
                    EMITTED,
                    balance,
                    top,
                    heading("chart.emitted"),
                    is_dark,
                ))
        }));
    v_flex()
        .w_full()
        .gap_1()
        .child(with_axis(&ticks, height, bars, cx))
        .child(h_flex().pl(px(AXIS_WIDTH)).children((0..12).map(|month| {
            h_flex()
                .flex_1()
                .justify_center()
                .text_size(px(12.0))
                .text_color(palette(cx).quiet)
                .child(name(month))
        })))
}

pub struct Curve {
    pub name: SharedString,
    pub color: Hsla,
    pub values: Vec<f64>,
}

/// Text below a chart, at this share of its width.
pub struct Mark {
    pub at: f64,
    pub text: SharedString,
}

impl Curve {
    /// Its lowest and highest value, for those who can't see it and for a quick answer.
    fn range(&self, unit: &str) -> String {
        let lowest = self.values.iter().copied().fold(f64::INFINITY, f64::min);
        let highest = self
            .values
            .iter()
            .copied()
            .fold(f64::NEG_INFINITY, f64::max);
        t!(
            "curve.range",
            lowest = number(lowest, 1),
            highest = number(highest, 1),
            unit = unit
        )
        .into_owned()
    }
}

/// How a chart of curves is drawn.
pub struct Frame<'a> {
    pub id: &'static str,
    pub unit: &'static str,
    pub height: f32,
    pub below: Vec<Mark>,
    /// What to call a step of the curves.
    pub step: &'a dyn Fn(usize) -> String,
}

/// So many places along a chart tell their values when the pointer is there.
const MOST_READOUTS: usize = 124;

/// Strips over the whole chart, each with the values of the step in its middle.
fn readouts(curves: &[Curve], frame: &Frame) -> impl IntoElement + use<> {
    let steps = curves.iter().map(|curve| curve.values.len()).max();
    let steps = steps.unwrap_or(0);
    let width = steps.div_ceil(MOST_READOUTS).max(1);
    let strips = (0..steps).step_by(width).map(|first| {
        let step = first + (width.min(steps - first)) / 2;
        let values = curves.iter().filter_map(|curve| {
            let value = number(*curve.values.get(step)?, 1);
            Some(format!("{}: {value} {}", curve.name, frame.unit))
        });
        let lines: Vec<String> = std::iter::once((frame.step)(step)).chain(values).collect();
        let tip: SharedString = lines.join("\n").into();
        div()
            .id(SharedString::from(format!("{}-{first}", frame.id)))
            .flex_1()
            .h_full()
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
    });
    h_flex()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .children(strips)
}

/// Curves over the same steps.
pub fn curves(curves: Vec<Curve>, frame: Frame, cx: &App) -> impl IntoElement + use<> {
    let all = || curves.iter().flat_map(|curve| curve.values.iter().copied());
    let ticks = axis(all().fold(0.0, f64::min), all().fold(0.0, f64::max));
    let (low, high) = (ticks[0], ticks[ticks.len() - 1]);
    let legend = h_flex()
        .flex_wrap()
        .gap_4()
        .pl(px(AXIS_WIDTH))
        .children(curves.iter().map(|curve| {
            let name = format!("{}, {}", curve.name, curve.range(frame.unit));
            legend_entry(curve.color, name.into(), None, cx)
        }));
    let ranges: Vec<String> = curves
        .iter()
        .map(|curve| format!("{}: {}", curve.name, curve.range(frame.unit)))
        .collect();
    let readouts = readouts(&curves, &frame);
    let Frame {
        id, height, below, ..
    } = frame;
    let drawing = canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            for curve in &curves {
                let last = (curve.values.len().max(2) - 1) as f32;
                let mut path = PathBuilder::stroke(px(1.5));
                for (i, value) in curve.values.iter().enumerate() {
                    let share = ((value - low) / (high - low)) as f32;
                    let at = point(
                        bounds.left() + bounds.size.width * (i as f32 / last),
                        bounds.bottom() - bounds.size.height * share,
                    );
                    if i == 0 {
                        path.move_to(at)
                    } else {
                        path.line_to(at)
                    }
                }
                // A curve without any extent has nothing to draw.
                if let Ok(path) = path.build() {
                    window.paint_path(path, curve.color);
                }
            }
        },
    )
    .size_full();
    let drawing = div().relative().size_full().child(drawing).child(readouts);
    v_flex()
        .id(id)
        .role(gpui_kit::Role::Image)
        .aria_label(ranges.join(". "))
        .w_full()
        .gap_2()
        .child(legend)
        .child(with_axis(&ticks, height, drawing, cx))
        .child(
            h_flex().h(px(16.0)).child(div().w(px(AXIS_WIDTH))).child(
                div()
                    .relative()
                    .flex_1()
                    .h_full()
                    .children(below.into_iter().map(|mark| {
                        div()
                            .absolute()
                            .left(relative(mark.at as f32))
                            // Centred on its time, and still inside the page at both ends.
                            .ml(px(-MARK_WIDTH * mark.at as f32))
                            .w(px(MARK_WIDTH))
                            .map(|text| match mark.at {
                                at if at <= 0.0 => text.text_left(),
                                at if at >= 1.0 => text.text_right(),
                                _ => text.text_center().ml(px(-MARK_WIDTH / 2.0)),
                            })
                            .text_size(px(11.0))
                            .text_color(palette(cx).quiet)
                            .child(mark.text)
                    })),
            ),
        )
}

pub fn legend_entry(
    color: Hsla,
    name: SharedString,
    value: Option<String>,
    cx: &App,
) -> impl IntoElement {
    h_flex()
        .gap_2()
        .text_size(px(13.0))
        .child(
            div()
                .size(px(10.0))
                .rounded(px(2.0))
                .flex_shrink_0()
                .bg(color),
        )
        .child(
            div()
                .when(value.is_some(), |name| {
                    name.flex_1().min_w(px(0.0)).truncate()
                })
                .child(name),
        )
        .children(value.map(|value| {
            div()
                .flex_shrink_0()
                .text_color(palette(cx).quiet)
                .child(value)
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_axis_has_round_steps_and_covers_the_values() {
        assert_eq!(axis(0.0, 1870.0), [0.0, 500.0, 1000.0, 1500.0, 2000.0]);
        assert_eq!(axis(-12.0, 28.0), [-20.0, -10.0, 0.0, 10.0, 20.0, 30.0]);
        assert_eq!(axis(0.0, 0.0).last(), Some(&1.0));
    }

    #[test]
    fn the_marks_on_an_axis_can_be_told_apart() {
        for (highest, expected) in [(2000.0, 0), (12.0, 1), (1.2, 2), (0.9, 1), (0.05, 2)] {
            let ticks = axis(0.0, highest);
            let marks: Vec<String> = ticks.iter().map(|t| number(*t, decimals(&ticks))).collect();
            assert_eq!(decimals(&ticks), expected, "{marks:?}");
            for (mark, value) in marks.iter().zip(&ticks) {
                let shown = crate::format::parse(mark).unwrap();
                assert!((shown - value).abs() < 1e-9, "{mark} for {value}");
            }
        }
    }
}
