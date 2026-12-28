//! The panel with the most important figures, always beside the page.

use dygn_core::compliance::Requirement;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FontWeight, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div, px,
};

use crate::fields::label;
use crate::format::number;
use crate::lists::Open;
use crate::nav::Page;
use crate::results::{gauge, verdict};
use crate::session::{Calculation, Session, Status};
use crate::text::{self, tr};
use crate::theme::palette;

pub struct Figures {
    session: Entity<Session>,
    _changes: Subscription,
}

impl EventEmitter<Open> for Figures {}

/// Indoors above this counts as too warm.
const TOO_WARM_C: f64 = 26.0;
const MOST_FINDINGS: usize = 8;

fn requirement(
    key: &str,
    value: &Requirement,
    unit: &str,
    decimals: usize,
    cx: &App,
) -> impl IntoElement {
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
                                .child(number(value.value, decimals)),
                        )
                        .child(label(
                            format!("/ {} {unit}", number(value.limit, decimals)).into(),
                            cx,
                        )),
                )
                .child(div().text_size(px(12.0)).child(verdict(value.is_met(), cx))),
        )
        .child(gauge(value, cx))
}

fn figure(name: SharedString, value: String) -> impl IntoElement {
    h_flex()
        .justify_between()
        .gap_2()
        .text_size(px(13.0))
        .child(name)
        .child(div().font_weight(FontWeight::SEMIBOLD).child(value))
}

fn figures(calculation: &Calculation, cx: &App) -> AnyElement {
    let results = &calculation.results;
    let area_m2 = results.floor_area_m2;
    let peak_w = |power: fn(&dygn_core::simulate::ZoneHour) -> f64| {
        let zones = &results.simulation.zones;
        (0..zones.first().map_or(0, Vec::len))
            .map(|hour| zones.iter().map(|zone| power(&zone[hour])).sum::<f64>())
            .fold(0.0, f64::max)
    };
    let warmest_zone_h = results
        .simulation
        .zones
        .iter()
        .map(|zone| {
            zone.iter()
                .filter(|hour| hour.operative_c > TOO_WARM_C)
                .count()
        })
        .max()
        .unwrap_or(0);
    let unmet = &results.simulation.unmet_hours;
    let misses = [
        (
            "figure.unmet_heating",
            unmet.iter().map(|u| u.heating).max().unwrap_or(0),
        ),
        (
            "figure.unmet_cooling",
            unmet.iter().map(|u| u.cooling).max().unwrap_or(0),
        ),
    ]
    .into_iter()
    .filter(|(_, hours)| *hours > 0)
    .map(|(key, hours)| {
        div()
            .text_color(palette(cx).bad)
            .child(figure(tr(key), format!("{} h", number(hours as f64, 0))))
    });
    let per_area = |energy: f64| format!("{} kWh/m²", number(energy / area_m2, 1));
    let rules = match &calculation.rules {
        Ok(rules) => v_flex()
            .gap_5()
            .child(requirement(
                "energy_performance",
                &rules.energy_performance,
                "kWh/m²",
                0,
                cx,
            ))
            .child(requirement("mean_u", &rules.mean_u, "W/m²K", 2, cx))
            .child(requirement(
                "electric_power",
                &rules.electric_power,
                "W/m²",
                1,
                cx,
            ))
            .into_any_element(),
        Err(error) => div()
            .text_size(px(13.0))
            .text_color(palette(cx).bad)
            .child(text::compliance_help(error))
            .into_any_element(),
    };
    v_flex()
        .gap_6()
        .child(rules)
        .child(
            v_flex()
                .gap_2()
                .pt_4()
                .border_t_1()
                .border_color(palette(cx).line)
                .child(figure(
                    tr("figure.bought"),
                    per_area(results.bought.total()),
                ))
                .child(figure(
                    tr("figure.space_heating"),
                    per_area(results.year.space_heating),
                ))
                .child(figure(
                    tr("figure.hot_water"),
                    per_area(results.year.hot_water),
                ))
                .child(figure(tr("figure.cooling"), per_area(results.year.cooling)))
                .child(figure(
                    tr("figure.peak_heating"),
                    format!(
                        "{} kW",
                        number(peak_w(|h| h.heating_w + h.coil_heating_w) / 1000.0, 1)
                    ),
                ))
                .child(figure(
                    tr("figure.too_warm"),
                    format!("{} h", number(warmest_zone_h as f64, 0)),
                ))
                .children(misses),
        )
        .into_any_element()
}

impl Figures {
    pub fn new(session: Entity<Session>, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| Self {
            _changes: cx.observe(&session, |_, _, cx| cx.notify()),
            session,
        })
    }
}

impl Render for Figures {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let session = self.session.read(cx);
        let project = session.project();
        let content = match (&session.status, &session.calculation) {
            (Status::Invalid(findings), _) => {
                let buttons =
                    findings
                        .iter()
                        .take(MOST_FINDINGS)
                        .enumerate()
                        .map(|(i, finding)| {
                            let page = Page::of(finding.place);
                            v_flex()
                                .gap_1()
                                .child(
                                    h_flex().child(
                                        Button::new(SharedString::from(format!("finding-{i}")))
                                            .link()
                                            .small()
                                            .label(text::place(project, finding.place))
                                            .on_click(
                                                cx.listener(move |_, _, _, cx| cx.emit(Open(page))),
                                            ),
                                    ),
                                )
                                .child(div().text_size(px(13.0)).child(text::finding(finding)))
                        });
                let buttons: Vec<_> = buttons.collect();
                v_flex()
                    .gap_4()
                    .child(
                        div()
                            .text_color(p.bad)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tr("status.invalid")),
                    )
                    .children(buttons)
                    .into_any_element()
            }
            (Status::Failed(message), _) => div()
                .text_color(p.bad)
                .child(message.clone())
                .into_any_element(),
            (_, Some(calculation)) if calculation.project.level == project.level => {
                figures(calculation, cx)
            }
            _ => label(tr("status.calculating"), cx).into_any_element(),
        };
        v_flex()
            .size_full()
            .p_4()
            .gap_4()
            .bg(p.paper)
            .border_l_1()
            .border_color(p.line)
            .child(
                div()
                    .text_size(px(15.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr("figure.title")),
            )
            .children(project.level.map(|level| label(text::level(level), cx)))
            .child(content)
    }
}
