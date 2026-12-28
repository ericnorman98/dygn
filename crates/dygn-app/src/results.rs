//! The result pages.

use std::sync::Arc;

use dygn_core::HOURS_PER_YEAR;
use dygn_core::compliance::{Compliance, Requirement, typical_use, weighting_factor};
use dygn_core::results::{Balance, MONTH_DAYS};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::chart::PieChart;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, FontWeight, IntoElement, ParentElement as _,
    Render, SharedString, Styled as _, Subscription, Window, div, px, relative,
};

use crate::charts::{Curve, curves, legend_entry, months};
use crate::fields::label;
use crate::flows::{ELECTRICITY, EMITTED, Flow, SUPPLIED, total};
use crate::form::heading;
use crate::format::{comparison, number};
use crate::nav::Page;
use crate::session::{Calculation, Session, Status};
use crate::text::{self, tr};
use crate::theme::palette;

pub struct ResultView {
    session: Entity<Session>,
    page: Page,
    zone: usize,
    /// 0 for the whole year, or the number of a month.
    period: usize,
    _changes: Subscription,
}

impl ResultView {
    pub fn new(session: Entity<Session>, page: Page, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| Self {
            _changes: cx.observe(&session, |_, _, cx| cx.notify()),
            session,
            page,
            zone: 0,
            period: 0,
        })
    }
}

/// Flows too small to see are left out of the diagrams' lists.
pub const SMALLEST_SHOWN_KWH: f64 = 0.5;

fn pie(id: &'static str, flows: &'static [Flow], year: &Balance, cx: &App) -> impl IntoElement {
    let p = palette(cx);
    let sum = total(flows, year);
    let shown: Vec<(&'static Flow, f64)> = flows
        .iter()
        .map(|flow| (flow, (flow.value)(year)))
        .filter(|(_, value)| *value >= SMALLEST_SHOWN_KWH)
        .collect();
    let chart = PieChart::new(shown.clone())
        .id(id)
        .accessibility_label(tr(&format!("chart.{id}")))
        .value(|(_, value)| *value as f32)
        .color(|(flow, _)| flow.hsla())
        .tooltip_name(|(flow, _)| flow.name())
        .tooltip_value(|_, value, _| format!("{} kWh", number(f64::from(value), 0)).into())
        .outer_radius(70.0)
        .inner_radius(42.0)
        .pad_angle(0.015);
    v_flex()
        .flex_1()
        .min_w(px(370.0))
        .gap_3()
        .child(heading(tr(&format!("chart.{id}")), None, cx))
        .child(
            h_flex()
                .gap_4()
                .items_center()
                .child(div().size(px(150.0)).flex_shrink_0().child(chart))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w(px(0.0))
                        .gap_1()
                        .children(shown.into_iter().map(|(flow, value)| {
                            let text = format!(
                                "{}  {} %",
                                number(value, 0),
                                number(100.0 * value / sum, 0)
                            );
                            legend_entry(flow.hsla(), flow.name(), Some(text), cx)
                        }))
                        .child(
                            h_flex()
                                .pt_1()
                                .mt_1()
                                .border_t_1()
                                .border_color(p.line)
                                .justify_between()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(tr("chart.total"))
                                .child(format!("{} kWh", number(sum, 0))),
                        ),
                ),
        )
}

fn balance_page(calculation: &Calculation, cx: &App) -> AnyElement {
    let results = &calculation.results;
    let columns = v_flex()
        .gap_3()
        .child(heading(
            tr("chart.months"),
            Some(tr("chart.months_hint")),
            cx,
        ))
        .child(months(&results.months, 280.0, cx));
    let bought = results
        .bought
        .building
        .iter()
        .map(|(carrier, energy)| (text::carrier(*carrier), *energy))
        .chain([(
            tr("flow.activity_electricity"),
            results.bought.activity_electricity,
        )]);
    v_flex()
        .gap_8()
        .child(columns)
        .child(
            h_flex()
                .items_start()
                .flex_wrap()
                .gap_8()
                .child(pie("supplied", SUPPLIED, &results.year, cx))
                .child(pie("emitted", EMITTED, &results.year, cx)),
        )
        .child(
            v_flex()
                .gap_3()
                .child(heading(
                    tr("chart.bought"),
                    Some(tr("chart.bought_hint")),
                    cx,
                ))
                .child(table_header(
                    &[
                        tr("table.carrier"),
                        tr("table.energy"),
                        tr("table.per_area"),
                    ],
                    cx,
                ))
                .children(bought.map(|(name, energy)| {
                    table_row(
                        name,
                        [
                            format!("{} kWh", number(energy, 0)),
                            format!("{} kWh/m²", number(energy / results.floor_area_m2, 1)),
                        ],
                        false,
                        cx,
                    )
                })),
        )
        .into_any_element()
}

fn name_cell(name: SharedString) -> gpui_kit::Div {
    div()
        .w(relative(0.25))
        .max_w(px(200.0))
        .flex_shrink_0()
        .child(name)
}

fn table_header(names: &[SharedString], cx: &App) -> impl IntoElement {
    let p = palette(cx);
    h_flex()
        .pb_1()
        .border_b_1()
        .border_color(p.line)
        .text_size(px(12.0))
        .text_color(p.quiet)
        .children(names.iter().enumerate().map(|(i, name)| {
            if i == 0 {
                name_cell(name.clone())
            } else {
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .text_right()
                    .child(name.clone())
            }
        }))
}

fn table_row(
    name: SharedString,
    values: impl IntoIterator<Item = String>,
    is_total: bool,
    cx: &App,
) -> impl IntoElement {
    h_flex()
        .py(px(3.0))
        .text_size(px(13.0))
        .when(is_total, |row| {
            row.font_weight(FontWeight::SEMIBOLD)
                .border_t_1()
                .border_color(palette(cx).line)
        })
        .child(name_cell(name))
        .children(
            values
                .into_iter()
                .map(|value| div().flex_1().text_right().child(value)),
        )
}

fn flows_page(calculation: &Calculation, cx: &App) -> AnyElement {
    let results = &calculation.results;
    let periods = || results.months.iter().chain([&results.year]);
    let names: Vec<SharedString> = std::iter::once(tr("table.flow"))
        .chain((1..=12).map(|month| tr(&format!("month.short_{month}"))))
        .chain([tr("table.year")])
        .collect();
    let section = |title: &str, flows: &'static [Flow], has_total: bool| {
        v_flex()
            .child(heading(tr(title), None, cx))
            .child(div().h_2())
            .child(table_header(&names, cx))
            .children(
                flows
                    .iter()
                    .filter(|flow| periods().any(|b| (flow.value)(b) > 0.0))
                    .map(|flow| {
                        table_row(
                            flow.name(),
                            periods().map(|b| number((flow.value)(b), 0)),
                            false,
                            cx,
                        )
                    }),
            )
            .when(has_total, |table| {
                table.child(table_row(
                    tr("chart.total"),
                    periods().map(|b| number(total(flows, b), 0)),
                    true,
                    cx,
                ))
            })
    };
    v_flex()
        .gap_8()
        .child(label(tr("table.flows_hint"), cx))
        .child(section("table.supplied", SUPPLIED, true))
        .child(section("table.emitted", EMITTED, true))
        .child(section("table.electricity", ELECTRICITY, false))
        .into_any_element()
}

/// Mean of every `size` values in turn.
fn means(values: &[f64], size: usize) -> Vec<f64> {
    values
        .chunks(size)
        .map(|chunk| chunk.iter().sum::<f64>() / chunk.len() as f64)
        .collect()
}

/// The values from highest to lowest, thinned out to one for each day of the year.
fn duration(values: impl Iterator<Item = f64>) -> Vec<f64> {
    let mut sorted: Vec<f64> = values.collect();
    sorted.sort_by(|a, b| b.total_cmp(a));
    let lowest = sorted.last().copied();
    sorted.into_iter().step_by(24).chain(lowest).collect()
}

/// Why there is no comparison with the chosen level yet. With mistakes in the input nothing is
/// running, so there is nothing to wait for.
fn not_compared(status: &Status) -> SharedString {
    match status {
        Status::Calculating | Status::Ready => tr("status.calculating"),
        Status::Invalid(_) => tr("rule.fix_input"),
        Status::Failed(message) => message.clone(),
    }
}

impl ResultView {
    fn hours_page(&self, calculation: &Calculation, cx: &mut Context<Self>) -> AnyElement {
        let project = &calculation.project;
        let zones = &calculation.results.simulation.zones;
        let zone = self.zone.min(zones.len() - 1);
        let hours = &zones[zone];
        let first_day: usize = MONTH_DAYS[..self.period.saturating_sub(1)].iter().sum();
        let (range, step) = if self.period == 0 {
            (0..HOURS_PER_YEAR, 24)
        } else {
            (
                first_day * 24..(first_day + MONTH_DAYS[self.period - 1]) * 24,
                1,
            )
        };
        let below: Vec<SharedString> = if self.period == 0 {
            (1..=12)
                .map(|month| tr(&format!("month.short_{month}")))
                .collect()
        } else {
            let last = MONTH_DAYS[self.period - 1];
            (1..=last)
                .step_by(5)
                .map(|day| format!("{day}/{}", self.period).into())
                .collect()
        };
        let values = |value: &dyn Fn(usize) -> f64| -> Vec<f64> {
            means(&range.clone().map(value).collect::<Vec<_>>(), step)
        };
        let curve = |key: &str, color: u32, values: Vec<f64>| Curve {
            name: tr(&format!("curve.{key}")),
            color: gpui_kit::rgb(color).into(),
            values,
        };
        let outdoor = |hour: usize| calculation.climate.hours[hour].temperature_c;
        let heating = |hour: usize| (hours[hour].heating_w + hours[hour].coil_heating_w) / 1000.0;
        let cooling = |hour: usize| (hours[hour].cooling_w + hours[hour].coil_cooling_w) / 1000.0;
        let has_cooling = (0..HOURS_PER_YEAR).any(|hour| cooling(hour) > 0.0);

        let temperatures = vec![
            curve("outdoor", 0x0045_83B5, values(&outdoor)),
            curve(
                "operative",
                0x00C2_5A1C,
                values(&|hour| hours[hour].operative_c),
            ),
        ];
        let mut powers = vec![curve("heating", 0x00D9_7F2E, values(&heating))];
        let mut power_durations = vec![curve(
            "heating",
            0x00D9_7F2E,
            duration((0..HOURS_PER_YEAR).map(heating)),
        )];
        if has_cooling {
            powers.push(curve("cooling", 0x002F_8F8B, values(&cooling)));
            power_durations.push(curve(
                "cooling",
                0x002F_8F8B,
                duration((0..HOURS_PER_YEAR).map(cooling)),
            ));
        }
        let warmth = vec![curve(
            "operative",
            0x00C2_5A1C,
            duration(hours.iter().map(|h| h.operative_c)),
        )];
        let share = || -> Vec<SharedString> {
            [0, 2000, 4000, 6000, 8760]
                .map(|hours| format!("{} h", number(f64::from(hours), 0)).into())
                .into()
        };
        let part = |title: &str, hint: &str, chart: AnyElement| {
            v_flex()
                .gap_3()
                .child(heading(tr(title), Some(tr(hint)), cx))
                .child(chart)
        };
        let content = v_flex()
            .gap_8()
            .child(part(
                "chart.temperatures",
                if self.period == 0 {
                    "chart.daily_means"
                } else {
                    "chart.hourly_values"
                },
                curves(temperatures, below.clone(), 220.0, cx).into_any_element(),
            ))
            .child(part(
                "chart.powers",
                "chart.powers_hint",
                curves(powers, below, 200.0, cx).into_any_element(),
            ))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_8()
                    .child(div().flex_1().min_w(px(350.0)).child(part(
                        "chart.power_duration",
                        "chart.duration_hint",
                        curves(power_durations, share(), 180.0, cx).into_any_element(),
                    )))
                    .child(div().flex_1().min_w(px(350.0)).child(part(
                        "chart.warmth_duration",
                        "chart.duration_hint",
                        curves(warmth, share(), 180.0, cx).into_any_element(),
                    ))),
            );
        let periods = TabBar::new("periods")
            .segmented()
            .small()
            .selected_index(self.period)
            .on_click(cx.listener(|view, index: &usize, _, cx| {
                view.period = *index;
                cx.notify();
            }))
            .child(Tab::new().label(tr("table.year")))
            .children((1..=12).map(|month| Tab::new().label(tr(&format!("month.short_{month}")))));
        let zone_buttons = project.zones.iter().enumerate().map(|(index, z)| {
            Button::new(SharedString::from(format!("zone-{index}")))
                .small()
                .ghost()
                .label(z.name.clone())
                .selected(index == zone)
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.zone = index;
                    cx.notify();
                }))
        });
        v_flex()
            .gap_6()
            .child(h_flex().gap_4().child(periods))
            .when(project.zones.len() > 1, |page| {
                page.child(h_flex().gap_1().children(zone_buttons))
            })
            .child(content)
            .into_any_element()
    }

    fn rules_page(&self, calculation: &Calculation, cx: &mut Context<Self>) -> AnyElement {
        let level = self.session.read(cx).project().level;
        let selected = text::LEVELS.iter().position(|l| Some(*l) == level);
        let session = self.session.clone();
        let levels = TabBar::new("levels")
            .segmented()
            .small()
            .when_some(selected, |tabs, index| tabs.selected_index(index))
            .on_click(move |index: &usize, _, cx| {
                if let Some(level) = text::LEVELS.get(*index) {
                    session.update(cx, |session, cx| session.set_level(*level, cx));
                }
            })
            .children(text::LEVELS.map(|level| Tab::new().label(text::level(level))));
        let page = v_flex().gap_8().child(h_flex().child(levels));
        if level != calculation.project.level {
            let message = not_compared(&self.session.read(cx).status);
            return page.child(label(message, cx)).into_any_element();
        }
        match &calculation.rules {
            Ok(rules) => page.child(self.rules(calculation, rules, cx)),
            Err(error) => page.child(
                div()
                    .text_color(palette(cx).bad)
                    .child(text::compliance_help(error)),
            ),
        }
        .into_any_element()
    }

    fn rules(&self, calculation: &Calculation, rules: &Compliance, cx: &App) -> impl IntoElement {
        let p = palette(cx);
        let project = &calculation.project;
        let requirement = |key: &str, requirement: &Requirement, unit: &str, decimals: usize| {
            let (actual, limit) = comparison(requirement, decimals);
            v_flex()
                .flex_1()
                .min_w(px(0.0))
                .p_4()
                .gap_3()
                .border_1()
                .border_color(p.line)
                .rounded(px(6.0))
                .child(
                    div()
                        .flex_grow_1()
                        .child(label(tr(&format!("rule.{key}")), cx)),
                )
                .child(
                    h_flex()
                        .items_end()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(26.0))
                                .line_height(px(28.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(actual),
                        )
                        .child(label(unit.to_owned().into(), cx)),
                )
                .child(gauge(requirement, cx))
                .child(
                    h_flex()
                        .justify_between()
                        .text_size(px(12.0))
                        .child(verdict(requirement.is_met(), cx))
                        .child(div().text_color(p.quiet).child(format!(
                            "{} {}",
                            tr("rule.at_most"),
                            limit
                        ))),
                )
        };
        let fact = |key: &str, value: String| {
            h_flex()
                .py(px(3.0))
                .text_size(px(13.0))
                .child(div().w(px(300.0)).child(tr(&format!("rule.{key}"))))
                .child(value)
        };
        let typical = &rules.typical;
        let carriers = typical.bought.building.iter().map(|(carrier, energy)| {
            table_row(
                text::carrier(*carrier),
                [
                    format!("{} kWh/m²", number(energy / typical.floor_area_m2, 1)),
                    number(weighting_factor(*carrier), 1),
                    format!(
                        "{} kWh/m²",
                        number(
                            energy / typical.floor_area_m2 * weighting_factor(*carrier),
                            1
                        )
                    ),
                ],
                false,
                cx,
            )
        });
        let uses = project.zones.iter().map(|zone| {
            let typical = typical_use(zone.category);
            let cooling = if let Some(target) = typical.cool_to_c {
                format!("{} °C", number(target, 0))
            } else if std::iter::once(zone.operating_case)
                .chain(zone.schedule.iter().map(|rule| rule.operating_case))
                .any(|id| {
                    project
                        .operating_case(id)
                        .is_some_and(|c| c.cool_to_c.is_some())
                })
            {
                tr("rule.scheduled_cooling").to_string()
            } else {
                "–".to_owned()
            };
            table_row(
                zone.name.clone().into(),
                [
                    format!("{} °C", number(typical.heat_to_c, 0)),
                    cooling,
                    format!("{} l/s m²", number(typical.outdoor_air_l_sm2, 2)),
                    format!("{} W/m²", number(typical.internal_load_w_m2, 1)),
                    format!("{} kWh/m²", number(typical.hot_water_kwh_m2, 0)),
                ],
                false,
                cx,
            )
        });
        let headers = |keys: &[&str]| {
            keys.iter()
                .map(|key| tr(&format!("table.{key}")))
                .collect::<Vec<_>>()
        };
        v_flex()
            .gap_8()
            .child(
                h_flex()
                    .items_stretch()
                    .gap_4()
                    .child(requirement(
                        "energy_performance",
                        &rules.energy_performance,
                        "kWh/m²",
                        1,
                    ))
                    .child(requirement("mean_u", &rules.mean_u, "W/m²K", 2))
                    .child(requirement(
                        "electric_power",
                        &rules.electric_power,
                        "W/m²",
                        1,
                    )),
            )
            .child(
                v_flex()
                    .child(heading(tr("rule.basis"), None, cx))
                    .child(div().h_2())
                    .child(fact(
                        "fossil_combustion",
                        text::fossil_combustion(rules).into(),
                    ))
                    .child(fact(
                        "geographic_factor",
                        format!(
                            "{} ({})",
                            number(rules.geographic_factor, 1),
                            project.site.municipality
                        ),
                    ))
                    .child(fact(
                        "design_temperature",
                        format!("{} °C", number(rules.design_temperature_c, 1)),
                    ))
                    .child(fact(
                        "time_constant",
                        format!("{} h", number(rules.time_constant_h, 0)),
                    ))
                    .child(fact(
                        "floor_area",
                        format!("{} m²", number(calculation.results.floor_area_m2, 0)),
                    )),
            )
            .child(
                v_flex()
                    .child(heading(tr("rule.weighting"), None, cx))
                    .child(div().h_2())
                    .child(table_header(
                        &headers(&["carrier", "bought_typical", "weight", "weighted"]),
                        cx,
                    ))
                    .children(carriers),
            )
            .child(
                v_flex()
                    .child(heading(
                        tr("rule.typical_use"),
                        Some(tr("rule.typical_use_hint")),
                        cx,
                    ))
                    .child(div().h_2())
                    .child(table_header(
                        &headers(&[
                            "zone",
                            "heated_to",
                            "cooled_to",
                            "outdoor_air",
                            "internal_load",
                            "hot_water",
                        ]),
                        cx,
                    ))
                    .children(uses),
            )
    }
}

pub fn verdict(is_met: bool, cx: &App) -> impl IntoElement {
    let p = palette(cx);
    div()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(if is_met { p.good } else { p.bad })
        .child(tr(if is_met { "rule.met" } else { "rule.not_met" }))
}

/// Where the limit sits on a gauge, so that there is room to show a value above it.
const LIMIT_AT: f64 = 0.8;

pub fn gauge(requirement: &Requirement, cx: &App) -> impl IntoElement {
    let p = palette(cx);
    let filled = (requirement.value / requirement.limit * LIMIT_AT).clamp(0.0, 1.0);
    div()
        .relative()
        .w_full()
        .h(px(8.0))
        .rounded(px(4.0))
        .bg(p.sunken)
        .child(
            div()
                .h_full()
                .w(relative(filled as f32))
                .rounded(px(4.0))
                .bg(if requirement.is_met() { p.good } else { p.bad }),
        )
        .child(
            div()
                .absolute()
                .top(px(-3.0))
                .left(relative(LIMIT_AT as f32))
                .w(px(2.0))
                .h(px(14.0))
                .bg(p.ink),
        )
}

impl Render for ResultView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(calculation): Option<Arc<Calculation>> = self.session.read(cx).calculation.clone()
        else {
            return label(tr("status.no_results"), cx).into_any_element();
        };
        match self.page {
            Page::Flows => flows_page(&calculation, cx),
            Page::Hours => self.hours_page(&calculation, cx),
            Page::Rules => self.rules_page(&calculation, cx),
            _ => balance_page(&calculation, cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_duration_curve_runs_from_the_highest_to_the_lowest_value() {
        let curve = duration((0..HOURS_PER_YEAR).map(|hour| (hour * 7 % 8760) as f64));
        assert_eq!(curve.first(), Some(&8759.0));
        assert_eq!(curve.last(), Some(&0.0));
        assert!(curve.is_sorted_by(|a, b| a >= b));
    }

    #[test]
    fn means_keep_a_shorter_last_group() {
        assert_eq!(means(&[1.0, 3.0, 5.0], 2), [2.0, 5.0]);
    }

    #[test]
    fn a_level_chosen_with_mistakes_in_the_input_does_not_wait_forever() {
        assert_eq!(not_compared(&Status::Calculating), "Beräknar…");
        let invalid = not_compared(&Status::Invalid(Vec::new()));
        assert!(invalid.starts_with("Rätta felen"), "{invalid}");
        assert_eq!(not_compared(&Status::Failed("Fel".into())), "Fel");
    }
}
