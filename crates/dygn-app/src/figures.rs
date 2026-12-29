//! The panel with the most important figures, always beside the page.

use dygn_core::compliance::{Compliance, Requirement};
use dygn_core::costs::Costs;
use dygn_core::model::EnergyCarrier;
use dygn_core::results::{Balance, Results};
use dygn_core::simulate::ZoneHour;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, FontWeight, IntoElement, ParentElement as _,
    Render, SharedString, Styled as _, Subscription, Window, div, px,
};
use rust_i18n::t;

use crate::fields::label;
use crate::format::{comparison, number};
use crate::nav::Target;
use crate::results::{gauge, verdict};
use crate::session::{Calculation, Session, Status};
use crate::text::{self, tr};
use crate::theme::palette;

pub struct Figures {
    session: Entity<Session>,
    _changes: Subscription,
}

/// Indoors above this counts as too warm.
pub const TOO_WARM_C: f64 = 26.0;
/// More than these are only counted. The panel scrolls to them.
const MOST_FINDINGS: usize = 40;
/// Figures from before the input got its errors must not pass for the current ones.
pub const OLDER_OPACITY: f32 = 0.45;

fn requirement(
    key: &str,
    value: &Requirement,
    unit: &str,
    decimals: usize,
    cx: &App,
) -> impl IntoElement {
    let (actual, limit) = comparison(value, decimals);
    v_flex()
        .gap_2()
        .child(label(tr(&format!("rule.{key}")), cx))
        .child(
            h_flex()
                .items_end()
                .justify_between()
                .child(
                    h_flex()
                        .items_end()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(22.0))
                                .line_height(px(24.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(actual),
                        )
                        .child(label(
                            limit
                                .map_or_else(
                                    || unit.to_owned(),
                                    |limit| format!("/ {limit} {unit}"),
                                )
                                .into(),
                            cx,
                        )),
                )
                .child(div().text_size(px(12.0)).child(verdict(value.is_met(), cx))),
        )
        .children(gauge(value, cx))
}

fn requirements(rules: &Compliance, cx: &App) -> impl IntoElement {
    let energy = match &rules.energy_performance {
        Ok(energy) => requirement("energy_performance", energy, "kWh/m²", 1, cx).into_any_element(),
        Err(missing) => v_flex()
            .gap_1()
            .child(label(tr("rule.energy_performance"), cx))
            .child(
                div()
                    .text_size(px(13.0))
                    .text_color(palette(cx).bad)
                    .child(text::cooling_help(missing)),
            )
            .into_any_element(),
    };
    v_flex()
        .gap_5()
        .child(energy)
        .child(requirement("mean_u", &rules.mean_u, "W/m²K", 2, cx))
        .child(requirement(
            "electric_power",
            &rules.electric_power,
            "W/m²",
            1,
            cx,
        ))
        .child(
            h_flex()
                .justify_between()
                .gap_2()
                .child(label(tr("rule.fossil_free"), cx))
                .child(
                    div()
                        .text_size(px(12.0))
                        .child(verdict(rules.is_fossil_rule_met(), cx)),
                ),
        )
}

/// A place the user can go to, and why.
fn pointer(
    id: String,
    place: SharedString,
    target: Target,
    why: SharedString,
    cx: &Context<Figures>,
) -> impl IntoElement {
    v_flex()
        .gap_1()
        .child(
            h_flex().child(
                Button::new(SharedString::from(id))
                    .link()
                    .small()
                    .label(place)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        let target = target.clone();
                        view.session
                            .update(cx, |session, cx| session.go_to(target, cx));
                    })),
            ),
        )
        .child(div().text_size(px(13.0)).child(why))
}

fn figure(name: SharedString, value: String) -> impl IntoElement {
    h_flex()
        .justify_between()
        .gap_2()
        .text_size(px(13.0))
        // A long name goes on below, so that the whole figure is in sight.
        .child(div().flex_1().min_w(px(0.0)).child(name))
        .child(
            div()
                .flex_shrink_0()
                .font_weight(FontWeight::SEMIBOLD)
                .child(value),
        )
}

/// The highest power of all zones together in any hour.
pub fn peak_kw(results: &Results, power: fn(&ZoneHour) -> f64) -> f64 {
    let zones = &results.simulation.zones;
    let hours = 0..zones.first().map_or(0, Vec::len);
    let sums = hours.map(|hour| zones.iter().map(|zone| power(&zone[hour])).sum::<f64>());
    sums.fold(0.0, f64::max) / 1000.0
}

/// Hours that the building didn't keep its temperatures, in the zone where that is worst.
pub const MISSES: [&str; 2] = ["figure.unmet_heating", "figure.unmet_cooling"];

/// The key figures of the building besides those with a limit: what, and its value. The panel and
/// the report show the same.
pub fn key_figures(results: &Results) -> Vec<(&'static str, String)> {
    let year = &results.year;
    let per_area = |energy: f64| format!("{} kWh/m²", number(energy / results.floor_area_m2, 1));
    let peak = |power| format!("{} kW", number(peak_kw(results, power), 1));
    let hours = |hours: usize| format!("{} h", number(hours as f64, 0));
    let zones = results.simulation.zones.iter();
    let warmest_zone = zones.map(|zone| hours_too_warm(zone)).max();
    let mut figures = vec![
        ("figure.bought", per_area(results.bought.total())),
        ("figure.space_heating", per_area(year.space_heating)),
        ("figure.hot_water", per_area(year.hot_water)),
        ("figure.cooling", per_area(year.cooling)),
        ("figure.peak_heating", peak(ZoneHour::heat_need_w)),
    ];
    if year.cooling > 0.0 {
        figures.push(("figure.peak_cooling", peak(ZoneHour::cooling_need_w)));
    }
    if let Some(factor) = heat_pump_factor(year) {
        figures.push(("figure.heat_pump_factor", number(factor, 1)));
    }
    if let Some(coldest_c) = results.coldest_brine_c() {
        let coldest = format!("{} °C", number(coldest_c, 1));
        figures.push(("figure.coldest_brine", coldest));
    }
    figures.push(("figure.too_warm", hours(warmest_zone.unwrap_or(0))));
    if let Some(costs) = &results.costs {
        figures.push(("figure.cost", total_cost(costs)));
    }
    let unmet = &results.simulation.unmet_hours;
    let worst = [
        unmet.iter().map(|zone| zone.heating).max(),
        unmet.iter().map(|zone| zone.cooling).max(),
    ];
    let misses = MISSES.into_iter().zip(worst.map(Option::unwrap_or_default));
    let misses = misses.filter(|(_, count)| *count > 0);
    figures.extend(misses.map(|(key, count)| (key, hours(count))));
    figures
}

/// Hours when somebody would find it too warm.
pub fn hours_too_warm(hours: &[ZoneHour]) -> usize {
    let is_too_warm = |hour: &&ZoneHour| hour.operative_c > TOO_WARM_C;
    hours.iter().filter(is_too_warm).count()
}

fn figures(
    calculation: &Calculation,
    changes: Vec<(&'static str, String)>,
    cx: &Context<Figures>,
) -> AnyElement {
    let results = &calculation.results;
    let rules = match &calculation.rules {
        Ok(rules) => requirements(rules, cx).into_any_element(),
        Err(error) => div()
            .text_size(px(13.0))
            .text_color(palette(cx).bad)
            .child(text::compliance_help(error))
            .into_any_element(),
    };
    let project = &calculation.project;
    let doubts = calculation.doubts.iter().enumerate().map(|(i, doubt)| {
        let (at, why) = text::doubt(project, doubt);
        let place = text::place(project, at);
        pointer(
            format!("doubt-{i}"),
            place,
            Target::of_doubt(doubt, at),
            why,
            cx,
        )
    });
    let doubts: Vec<_> = doubts.collect();
    let has_doubts = !doubts.is_empty();
    v_flex()
        .gap_6()
        .child(rules)
        // Before the figures, since they may depend on the answers.
        .children(has_doubts.then(|| {
            v_flex()
                .gap_3()
                .pt_4()
                .border_t_1()
                .border_color(palette(cx).line)
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(tr("doubt.title")),
                )
                .children(doubts)
        }))
        .children((!changes.is_empty()).then(|| {
            v_flex()
                .gap_2()
                .child(label(tr("figure.change"), cx))
                .children(changes.into_iter().map(|(key, by)| figure(tr(key), by)))
        }))
        .child(
            v_flex()
                .gap_2()
                .pt_4()
                .border_t_1()
                .border_color(palette(cx).line)
                .children(key_figures(results).into_iter().map(|(key, value)| {
                    let is_bad = MISSES.contains(&key);
                    div()
                        .when(is_bad, |line| line.text_color(palette(cx).bad))
                        .child(figure(tr(key), value))
                })),
        )
        .into_any_element()
}

fn kronor(amount_kr: f64) -> String {
    format!("{} kr", number(amount_kr, 0))
}

fn total_cost(costs: &Costs) -> String {
    costs
        .total_kr()
        .map_or_else(|| tr("table.no_price").into(), kronor)
}

/// What the energy costs: a name, and columns for energy, energy charge, power charge, fixed
/// charge and sum. The last row is the total.
pub fn cost_rows(costs: &Costs) -> Vec<(SharedString, Vec<String>)> {
    let empty = || String::new();
    let mut rows: Vec<_> = costs
        .carriers
        .iter()
        .map(|cost| {
            let energy = format!("{} kWh", number(cost.energy_kwh, 0));
            let charges = cost.price.map_or_else(
                || vec![empty(), empty(), empty(), tr("table.no_price").into()],
                |price| {
                    [
                        price.energy_kr,
                        price.power_kr,
                        price.fixed_kr,
                        price.total_kr(),
                    ]
                    .map(kronor)
                    .into()
                },
            );
            let values = std::iter::once(energy).chain(charges).collect();
            // The other tables leave out what the people in the building use.
            let name = match cost.carrier {
                EnergyCarrier::Electricity => tr("table.all_electricity"),
                carrier => text::carrier(carrier),
            };
            (name, values)
        })
        .collect();
    if costs.sold_kr > 0.0 {
        let income = kronor(-costs.sold_kr);
        let values = vec![empty(), income.clone(), empty(), empty(), income];
        rows.push((tr("table.sold_electricity"), values));
    }
    let total = vec![empty(), empty(), empty(), empty(), total_cost(costs)];
    rows.push((tr("chart.total"), total));
    rows
}

pub const COST_COLUMNS: [&str; 6] = [
    "table.carrier",
    "table.energy",
    "table.energy_charge",
    "table.power_charge",
    "table.fixed_charge",
    "table.cost",
];

/// More dissatisfied people than these are usually accepted: categories B and C in ISO 7730.
const DISSATISFIED: [(&str, f64); 2] = [
    ("report.dissatisfied_10", 0.10),
    ("report.dissatisfied_15", 0.15),
];

/// How the people in a zone experience it, and how much the sun heats it: what, and its value.
pub fn experience(results: &Results, zone: usize) -> Vec<(&'static str, String)> {
    let unknown = || tr("report.not_judged").to_string();
    let mut figures: Vec<_> = DISSATISFIED
        .into_iter()
        .map(|(key, share)| {
            let hours = results.hours_dissatisfied(zone, share);
            let shown = hours.map_or_else(unknown, |h| format!("{} h", number(h as f64, 0)));
            (key, shown)
        })
        .collect();
    let load = results.solar_loads[zone];
    let shown = |w_m2: f64| format!("{} W/m²", number(w_m2, 1));
    figures.push((
        "report.solar_load_simple",
        load.simple_w_m2.map_or_else(unknown, shown),
    ));
    figures.push(("report.solar_load", shown(load.calculated_w_m2)));
    figures
}

/// Heat for each unit of electricity over the year. `None` when no heat pump has run.
fn heat_pump_factor(year: &Balance) -> Option<f64> {
    let electricity = year.heat_pump_electricity;
    (electricity > 0.0).then_some(year.heat_pump_heat / electricity)
}

impl Figures {
    pub fn new(session: Entity<Session>, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| Self {
            _changes: cx.observe(&session, |_, _, cx| cx.notify()),
            session,
        })
    }
}

/// The E-tal and the bought energy of a calculation per m², where the E-tal is known.
fn compared(calculation: &Calculation) -> [(&'static str, Option<f64>); 2] {
    let rules = calculation.rules.as_ref().ok();
    let energy = rules.and_then(|rules| rules.energy_performance.as_ref().ok());
    let results = &calculation.results;
    [
        ("figure.change_energy", energy.map(|energy| energy.value)),
        (
            "figure.change_bought",
            Some(results.bought.total() / results.floor_area_m2),
        ),
    ]
}

/// How the figures have changed since the project was opened or saved. Empty when they haven't.
fn changes(before: &Calculation, now: &Calculation) -> Vec<(&'static str, String)> {
    let pairs = compared(before).into_iter().zip(compared(now));
    pairs
        .filter_map(|((key, before), (_, now))| {
            let change = number(now? - before?, 1);
            let is_seen = change.chars().any(|c| matches!(c, '1'..='9'));
            let sign = if now? > before? { "+" } else { "" };
            is_seen.then(|| (key, format!("{sign}{change} kWh/m²")))
        })
        .collect()
}

/// What the user has to put right, each with a way there.
fn faults(session: &Session, cx: &Context<Figures>) -> AnyElement {
    let project = session.project();
    let unreadable = session.unreadable().iter().map(|(at, text)| {
        let field = text::field(at);
        let why = t!("problem.unreadable_text", field = field, text = text).into_owned();
        (at.page.title(project), at.clone(), why.into())
    });
    let findings = match &session.status {
        Status::Invalid(findings) => findings.as_slice(),
        _ => &[],
    };
    let findings = findings.iter().map(|finding| {
        (
            text::place(project, finding.place),
            Target::of(finding),
            text::finding(finding),
        )
    });
    let all: Vec<_> = unreadable.chain(findings).collect();
    let (title, color) = if session.is_incomplete() {
        ("status.to_fill_in", palette(cx).ink)
    } else {
        ("status.invalid", palette(cx).bad)
    };
    let more = all.len().saturating_sub(MOST_FINDINGS);
    let shown = all.into_iter().take(MOST_FINDINGS).enumerate();
    let shown = shown
        .map(|(i, (place, target, why))| pointer(format!("finding-{i}"), place, target, why, cx));
    v_flex()
        .gap_4()
        .child(
            div()
                .text_color(color)
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr(title)),
        )
        .children(shown)
        .children(
            (more > 0).then(|| label(t!("problem.more", count = more).into_owned().into(), cx)),
        )
        .into_any_element()
}

impl Render for Figures {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let session = self.session.read(cx);
        let project = session.project();
        let has_faults = session.first_fault().is_some();
        let calculation = session.calculation.as_ref();
        let calculation = calculation.filter(|c| c.project.level == project.level);
        let is_older = matches!(session.status, Status::Invalid(_) | Status::Failed(_));
        let content = match (&session.status, calculation) {
            (Status::Failed(message), _) => div()
                .text_color(p.bad)
                .child(message.clone())
                .into_any_element(),
            (_, Some(calculation)) => {
                let before = session.baseline.as_ref().filter(|_| !is_older);
                let changes = before.map(|before| changes(before, calculation));
                v_flex()
                    .gap_4()
                    .children(is_older.then(|| label(tr("status.older_result"), cx)))
                    .child(
                        div()
                            .opacity(if is_older { OLDER_OPACITY } else { 1.0 })
                            .child(figures(calculation, changes.unwrap_or_default(), cx)),
                    )
                    .into_any_element()
            }
            (Status::Invalid(_), None) => div().into_any_element(),
            _ => label(tr("status.calculating"), cx).into_any_element(),
        };
        let content = v_flex()
            .p_4()
            .gap_4()
            .child(
                div()
                    .text_size(px(15.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr("figure.title")),
            )
            .children(project.level.map(|level| label(text::level(level), cx)))
            .children(has_faults.then(|| faults(session, cx)))
            .child(content);
        div()
            .size_full()
            .bg(p.paper)
            .border_l_1()
            .border_color(p.line)
            .overflow_y_scrollbar()
            .child(content)
    }
}
