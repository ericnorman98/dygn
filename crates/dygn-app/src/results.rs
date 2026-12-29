//! The result pages.

use std::sync::Arc;

use dygn_core::HOURS_PER_YEAR;
use dygn_core::compliance::{
    AIRING_ABOVE_C, Compliance, Level, MOISTURE_G_H_M2, Requirement, TypicalUse, typical_use_in,
    weighting_factor,
};
use dygn_core::model::{Project, Zone};
use dygn_core::results::{Balance, MONTH_DAYS, Results};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::chart::PieChart;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, FontWeight, IntoElement, ParentElement as _,
    Render, SharedString, Styled as _, Subscription, Window, div, px, relative,
};
use rust_i18n::t;

use crate::charts::{Curve, Mark, curves, legend_entry, months};
use crate::fields::label;
use crate::figures::{COST_COLUMNS, cost_rows, experience};
use crate::flows::{ELECTRICITY, EMITTED, Flow, SUPPLIED, total};
use crate::form::heading;
use crate::format::{EnergyUnit, comparison, number};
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
    let costs = results.costs.as_ref().map(|costs| {
        let rows = cost_rows(costs);
        let last = rows.len() - 1;
        let rows = rows.into_iter().enumerate();
        v_flex()
            .gap_3()
            .child(heading(
                tr("section.costs"),
                Some(tr("chart.costs_hint")),
                cx,
            ))
            .child(table_header(&COST_COLUMNS.map(tr), cx))
            .children(rows.map(|(i, (name, values))| table_row(name, values, i == last, cx)))
    });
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
        .children(costs)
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

/// The unit that keeps the widest figure in the flow tables readable.
pub fn flow_unit(results: &Results) -> EnergyUnit {
    let year = &results.year;
    EnergyUnit::for_largest(total(SUPPLIED, year).max(total(EMITTED, year)))
}

pub fn flows_hint(unit: EnergyUnit) -> SharedString {
    t!("table.flows_hint", unit = unit.name).into_owned().into()
}

fn flows_page(calculation: &Calculation, cx: &App) -> AnyElement {
    let results = &calculation.results;
    let unit = flow_unit(results);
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
                            periods().map(|b| unit.show((flow.value)(b))),
                            false,
                            cx,
                        )
                    }),
            )
            .when(has_total, |table| {
                table.child(table_row(
                    tr("chart.total"),
                    periods().map(|b| unit.show(total(flows, b))),
                    true,
                    cx,
                ))
            })
    };
    v_flex()
        .gap_8()
        .child(label(flows_hint(unit), cx))
        .child(section("table.supplied", SUPPLIED, true))
        .child(section("table.emitted", EMITTED, true))
        .child(section("table.electricity", ELECTRICITY, false))
        .into_any_element()
}

/// Averages over periods of so many hours, of the hours that somebody was there. 0 for a period
/// with nobody there.
fn percent_when_judged(shares: &[Option<f64>], hours: usize) -> Vec<f64> {
    let periods = shares.chunks(hours).map(|period| {
        let judged: Vec<f64> = period.iter().copied().flatten().collect();
        100.0 * judged.iter().sum::<f64>() / judged.len().max(1) as f64
    });
    periods.collect()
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

/// The months of the year, or every fifth day of a month, where they are along the chart.
fn time_marks(period: usize) -> Vec<Mark> {
    let mut before = 0;
    if period == 0 {
        return MONTH_DAYS
            .iter()
            .enumerate()
            .map(|(month, days)| {
                let middle = before as f64 + *days as f64 / 2.0;
                before += days;
                Mark {
                    at: middle / 365.0,
                    text: tr(&format!("month.short_{}", month + 1)),
                }
            })
            .collect();
    }
    let days = MONTH_DAYS[period - 1];
    (0..days)
        .step_by(5)
        .map(|day| Mark {
            at: day as f64 / days as f64,
            text: format!("{}/{period}", day + 1).into(),
        })
        .collect()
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
        let below = || time_marks(self.period);
        let values = |value: &dyn Fn(usize) -> f64| -> Vec<f64> {
            means(&range.clone().map(value).collect::<Vec<_>>(), step)
        };
        let curve = |key: &str, color: u32, values: Vec<f64>| Curve {
            name: tr(&format!("curve.{key}")),
            color: gpui_kit::rgb(color).into(),
            values,
        };
        let outdoor = |hour: usize| calculation.climate.hours[hour].temperature_c;
        let heating = |hour: usize| hours[hour].heat_need_w() / 1000.0;
        let cooling = |hour: usize| hours[hour].cooling_need_w() / 1000.0;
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
        // Weather files don't always tell how humid the air is.
        let knows_humidity = hours.iter().all(|h| h.relative_humidity.is_some());
        let humidity = knows_humidity.then(|| {
            let percent = |hour: usize| hours[hour].relative_humidity.unwrap_or_default() * 100.0;
            vec![curve("humidity", 0x0045_83B5, values(&percent))]
        });
        let dissatisfied = &calculation.results.dissatisfied[zone];
        let is_judged = dissatisfied.iter().any(Option::is_some);
        let dissatisfied = is_judged.then(|| {
            let percent = percent_when_judged(&dissatisfied[range.clone()], step);
            vec![curve("dissatisfied", 0x008A_5A9E, percent)]
        });
        let experience = experience(&calculation.results, zone).into_iter();
        let experience = v_flex()
            .max_w(px(520.0))
            .children(experience.map(|(key, value)| {
                h_flex()
                    .justify_between()
                    .py_1()
                    .border_b_1()
                    .border_color(palette(cx).line)
                    .text_size(px(13.0))
                    .child(tr(key))
                    .child(value)
            }))
            .into_any_element();
        let share = || -> Vec<Mark> {
            [0, 2000, 4000, 6000, HOURS_PER_YEAR]
                .map(|hours| Mark {
                    at: hours as f64 / HOURS_PER_YEAR as f64,
                    text: format!("{} h", number(hours as f64, 0)).into(),
                })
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
                curves(temperatures, below(), 220.0, cx).into_any_element(),
            ))
            .child(part(
                "chart.powers",
                "chart.powers_hint",
                curves(powers, below(), 200.0, cx).into_any_element(),
            ))
            .children(humidity.map(|humidity| {
                part(
                    "chart.humidity",
                    "chart.humidity_hint",
                    curves(humidity, below(), 160.0, cx).into_any_element(),
                )
            }))
            .children(dissatisfied.map(|dissatisfied| {
                part(
                    "chart.dissatisfied",
                    "chart.dissatisfied_hint",
                    curves(dissatisfied, below(), 160.0, cx).into_any_element(),
                )
            }))
            .child(part(
                "chart.experience",
                "chart.experience_hint",
                experience,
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
                page.child(h_flex().flex_wrap().gap_1().children(zone_buttons))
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
        let card = |key: &str| {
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
        };
        let requirement = |key: &str, requirement: &Requirement, unit: &str, decimals: usize| {
            let (actual, limit) = comparison(requirement, decimals);
            card(key)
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
                .children(gauge(requirement, cx))
                .child(
                    h_flex()
                        .justify_between()
                        .text_size(px(12.0))
                        .child(verdict(requirement.is_met(), cx))
                        .children(limit.map(|limit| {
                            let text = format!("{} {limit}", tr("rule.at_most"));
                            div().text_color(p.quiet).child(text)
                        })),
                )
        };
        let energy = match &rules.energy_performance {
            Ok(energy) => requirement("energy_performance", energy, "kWh/m²", 1),
            Err(missing) => card("energy_performance").child(
                div()
                    .text_size(px(13.0))
                    .text_color(p.bad)
                    .child(text::cooling_estimate(missing)),
            ),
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
            table_row(
                zone.name.clone().into(),
                typical_cells(project, zone),
                false,
                cx,
            )
        });
        v_flex()
            .gap_8()
            .child(
                h_flex()
                    .items_stretch()
                    .gap_4()
                    .child(energy)
                    .child(requirement("mean_u", &rules.mean_u, "W/m²K", 2))
                    .child(requirement(
                        "electric_power",
                        &rules.electric_power,
                        "W/m²",
                        1,
                    )),
            )
            .child(
                h_flex()
                    .gap_4()
                    .text_size(px(13.0))
                    .child(tr("rule.fossil_free"))
                    .child(verdict(rules.is_fossil_rule_met(), cx)),
            )
            .children((rules.level == Level::Existing).then(|| label(tr("rule.existing_hint"), cx)))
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
                    .child(fact("design_temperature", text::design_temperature(rules)))
                    .child(fact(
                        "time_constant",
                        format!("{} h", number(rules.time_constant_h, 0)),
                    ))
                    .child(fact(
                        "floor_area",
                        format!("{} m²", number(calculation.results.floor_area_m2, 0)),
                    )),
            )
            // Without the cooling, the parts would add up to a number that isn't the answer.
            .children(rules.energy_performance.is_ok().then(|| {
                v_flex()
                    .child(heading(tr("rule.weighting"), None, cx))
                    .child(div().h_2())
                    .child(table_header(
                        &[
                            "table.carrier",
                            "table.bought_typical",
                            "table.weight",
                            "table.weighted",
                        ]
                        .map(tr),
                        cx,
                    ))
                    .children(carriers)
            }))
            .child(
                v_flex()
                    .child(heading(
                        tr("rule.typical_use"),
                        Some(typical_use_hint(project)),
                        cx,
                    ))
                    .child(div().h_2())
                    .child(table_header(&TYPICAL_USE.map(tr), cx))
                    .children(uses),
            )
    }
}

pub fn typical_use_hint(project: &Project) -> SharedString {
    let hint = t!(
        "rule.typical_use_hint",
        airing = number(AIRING_ABOVE_C, 0),
        moisture = number(MOISTURE_G_H_M2, 0)
    );
    if project.zones.iter().all(|zone| zone.humidifier.is_none()) {
        return hint.into_owned().into();
    }
    format!("{hint} {}", tr("rule.humidifier_hint")).into()
}

pub const TYPICAL_USE: [&str; 6] = [
    "table.zone",
    "table.heated_to",
    "table.cooled_to",
    "table.outdoor_air",
    "table.internal_load",
    "table.hot_water",
];

/// The typical use of a zone, for the columns after its name.
pub fn typical_cells(project: &Project, zone: &Zone) -> Vec<String> {
    let Some(typical) = typical_use_in(project, zone) else {
        let mut cells = vec![String::new(); TYPICAL_USE.len() - 1];
        cells[0] = tr("rule.not_counted").to_string();
        return cells;
    };
    let TypicalUse {
        heat_to_c,
        cool_to_c,
        outdoor_air_l_sm2,
        internal_load_w_m2,
        hot_water_kwh_m2,
    } = typical;
    let is_cooled = project.cases_of(zone).any(|case| case.cool_to_c.is_some());
    let cooling = match cool_to_c {
        Some(target) => format!("{} °C", number(target, 0)),
        None if is_cooled => tr("rule.scheduled_cooling").to_string(),
        None => "–".to_owned(),
    };
    vec![
        format!("{} °C", number(heat_to_c, 0)),
        cooling,
        format!("{} l/s m²", number(outdoor_air_l_sm2, 2)),
        format!("{} W/m²", number(internal_load_w_m2, 1)),
        format!("{} kWh/m²", number(hot_water_kwh_m2, 1)),
    ]
}

pub fn verdict(is_met: Option<bool>, cx: &App) -> impl IntoElement {
    let p = palette(cx);
    div()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(match is_met {
            Some(true) => p.good,
            Some(false) => p.bad,
            None => p.quiet,
        })
        .child(text::verdict(is_met))
}

/// Where the limit sits on a gauge, so that there is room to show a value above it.
const LIMIT_AT: f64 = 0.8;

/// How far a value reaches towards its limit. Nothing without a limit.
pub fn gauge(requirement: &Requirement, cx: &App) -> Option<impl IntoElement + use<>> {
    let p = palette(cx);
    let limit = requirement.limit?;
    let is_met = requirement.value <= limit;
    let filled = (requirement.value / limit * LIMIT_AT).clamp(0.0, 1.0);
    let gauge = div()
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
                .bg(if is_met { p.good } else { p.bad }),
        )
        .child(
            div()
                .absolute()
                .top(px(-3.0))
                .left(relative(LIMIT_AT as f32))
                .w(px(2.0))
                .h(px(14.0))
                .bg(p.ink),
        );
    Some(gauge)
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
    fn hours_with_nobody_there_do_not_count_in_the_mean() {
        let day = [None, Some(0.1), Some(0.2), None, None, None];
        let near = |found: Vec<f64>, expected: &[f64]| {
            assert_eq!(found.len(), expected.len());
            let mut pairs = found.iter().zip(expected);
            assert!(pairs.all(|(a, b)| (a - b).abs() < 1e-9), "{found:?}");
        };
        near(percent_when_judged(&day, 3), &[15.0, 0.0]);
        near(percent_when_judged(&day[..3], 1), &[0.0, 10.0, 20.0]);
    }

    #[test]
    fn times_are_marked_where_they_are_along_the_chart() {
        let year = time_marks(0);
        assert_eq!(year.len(), 12);
        assert!((year[0].at - 15.5 / 365.0).abs() < 1e-9);
        assert!((year[11].at - 349.5 / 365.0).abs() < 1e-9);
        let february = time_marks(2);
        let last = february.last().unwrap();
        assert_eq!((last.at, last.text.as_ref()), (25.0 / 28.0, "26/2"));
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
