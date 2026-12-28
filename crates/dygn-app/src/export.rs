//! The report and the hourly values, as files for other people and programs.

use std::fmt::Write as _;

use dygn_core::compliance::{Envelope, Requirement, weighting_factor};
use dygn_core::model::Project;
use dygn_core::results::{Balance, MONTH_DAYS};

use crate::charts::axis;
use crate::flows::{ELECTRICITY, EMITTED, Flow, SUPPLIED, total};
use crate::format::{comparison, number};
use crate::results::SMALLEST_SHOWN_KWH;
use crate::session::Calculation;
use crate::text::{self, tr};

const STYLE: &str = include_str!("report.css");

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn row(cells: impl IntoIterator<Item = String>, tag: &str) -> String {
    let cells: String = cells
        .into_iter()
        .map(|cell| format!("<{tag}>{}</{tag}>", escape(&cell)))
        .collect();
    format!("<tr>{cells}</tr>")
}

fn table(header: &[&str], rows: impl IntoIterator<Item = Vec<String>>) -> String {
    let head = if header.is_empty() {
        String::new()
    } else {
        format!(
            "<thead>{}</thead>",
            row(header.iter().map(|key| tr(key).to_string()), "th")
        )
    };
    let body: String = rows.into_iter().map(|cells| row(cells, "td")).collect();
    format!("<table>{head}<tbody>{body}</tbody></table>")
}

fn months_chart(months: &[Balance; 12]) -> String {
    const WIDTH: f64 = 960.0;
    const HEIGHT: f64 = 220.0;
    const LEFT: f64 = 60.0;
    let highest = months
        .iter()
        .map(|b| total(SUPPLIED, b).max(total(EMITTED, b)))
        .fold(1.0, f64::max);
    let ticks = axis(0.0, highest);
    let top = ticks.last().copied().unwrap_or(1.0);
    let y = |value: f64| 10.0 + HEIGHT * (1.0 - value / top);
    let month_width = (WIDTH - LEFT) / 12.0;
    let bar_width = month_width * 0.38;
    let mut svg = format!(
        r#"<svg viewBox="0 0 {WIDTH} {}" role="img" aria-label="{}">"#,
        HEIGHT + 40.0,
        escape(&tr("chart.months"))
    );
    // Writing to a string never fails.
    for tick in &ticks {
        let _ = write!(
            svg,
            r#"<line x1="{LEFT}" x2="{WIDTH}" y1="{0:.1}" y2="{0:.1}" class="grid"/><text x="{1}" y="{2:.1}" class="axis end">{3}</text>"#,
            y(*tick),
            LEFT - 8.0,
            y(*tick) + 4.0,
            number(*tick, 0)
        );
    }
    for (month, balance) in months.iter().enumerate() {
        let left = LEFT + month_width * (month as f64 + 0.1);
        for (side, flows) in [SUPPLIED, EMITTED].into_iter().enumerate() {
            let x = left + side as f64 * (bar_width + 2.0);
            let mut below = 0.0;
            for flow in flows {
                let value = (flow.value)(balance).max(0.0);
                let _ = write!(
                    svg,
                    r##"<rect x="{x:.1}" y="{:.1}" width="{bar_width:.1}" height="{:.1}" fill="#{:06x}"/>"##,
                    y(below + value),
                    value / top * HEIGHT,
                    flow.color
                );
                below += value;
            }
        }
        let _ = write!(
            svg,
            r#"<text x="{:.1}" y="{:.1}" class="axis middle">{}</text>"#,
            left + bar_width,
            HEIGHT + 30.0,
            tr(&format!("month.short_{}", month + 1))
        );
    }
    svg + "</svg>"
}

fn flow_table(flows: &[Flow], calculation: &Calculation, has_total: bool) -> String {
    let results = &calculation.results;
    let periods = || results.months.iter().chain([&results.year]);
    let month_keys: Vec<String> = (1..=12)
        .map(|month| format!("month.short_{month}"))
        .collect();
    let header: Vec<&str> = std::iter::once("table.flow")
        .chain(month_keys.iter().map(String::as_str))
        .chain(["table.year"])
        .collect();
    let mut rows: Vec<Vec<String>> = flows
        .iter()
        .filter(|flow| periods().any(|b| (flow.value)(b) > 0.0))
        .map(|flow| {
            std::iter::once(flow.name().to_string())
                .chain(periods().map(|b| number((flow.value)(b), 0)))
                .collect()
        })
        .collect();
    if has_total {
        rows.push(
            std::iter::once(tr("chart.total").to_string())
                .chain(periods().map(|b| number(total(flows, b), 0)))
                .collect(),
        );
    }
    table(&header, rows)
}

fn legend(flows: &[Flow], months: &[Balance; 12]) -> String {
    let entries: String = flows
        .iter()
        .filter(|flow| months.iter().any(|b| (flow.value)(b) >= SMALLEST_SHOWN_KWH))
        .map(|flow| {
            format!(
                r##"<li><i style="background:#{:06x}"></i>{}</li>"##,
                flow.color,
                escape(&flow.name())
            )
        })
        .collect();
    format!("<ul class=\"legend\">{entries}</ul>")
}

fn rules(calculation: &Calculation) -> String {
    let rules = match &calculation.rules {
        Ok(rules) => rules,
        Err(error) => return format!("<p>{}</p>", escape(&text::compliance_error(error))),
    };
    let line = |key: &str, r: &Requirement, unit: &str, decimals: usize| {
        let (actual, limit) = comparison(r, decimals);
        vec![
            tr(&format!("rule.{key}")).to_string(),
            format!("{actual} {unit}"),
            format!("{limit} {unit}"),
            tr(if r.is_met() {
                "rule.met"
            } else {
                "rule.not_met"
            })
            .to_string(),
        ]
    };
    let requirements = table(
        &[
            "table.requirement",
            "table.building",
            "table.limit",
            "table.verdict",
        ],
        [
            line("energy_performance", &rules.energy_performance, "kWh/m²", 2),
            line("mean_u", &rules.mean_u, "W/m²K", 3),
            line("electric_power", &rules.electric_power, "W/m²", 2),
        ],
    );
    let fact = |key: &str, value: String| vec![tr(&format!("rule.{key}")).to_string(), value];
    let facts = table(
        &[],
        [
            fact("fossil_combustion", text::fossil_combustion(rules).into()),
            fact("geographic_factor", number(rules.geographic_factor, 1)),
            fact(
                "design_temperature",
                format!("{} °C", number(rules.design_temperature_c, 1)),
            ),
            fact(
                "time_constant",
                format!("{} h", number(rules.time_constant_h, 0)),
            ),
        ],
    );
    let basis = escape(&tr("rule.typical_use_hint"));
    let typical = &rules.typical;
    let carriers = table(
        &[
            "table.carrier",
            "table.bought_typical",
            "table.weight",
            "table.weighted",
        ],
        typical.bought.building.iter().map(|(carrier, kwh)| {
            let weight = weighting_factor(*carrier);
            let per_area = kwh / typical.floor_area_m2;
            vec![
                text::carrier(*carrier).to_string(),
                format!("{} kWh/m²", number(per_area, 2)),
                number(weight, 1),
                format!("{} kWh/m²", number(weight * per_area, 2)),
            ]
        }),
    );
    format!("<p>{basis}</p>{requirements}{facts}{carriers}")
}

fn envelope(project: &Project) -> String {
    let parts = project.zones.iter().flat_map(|zone| {
        let parts = zone.parts.iter().map(|part| {
            let construction = project.construction(part.construction);
            vec![
                zone.name.clone(),
                part.name.clone(),
                construction.map_or_else(String::new, |c| c.name.clone()),
                number(part.area_m2, 1),
                Envelope::part_u_w_m2k(project, part)
                    .map_or_else(|| tr("report.excluded").to_string(), |u| number(u, 3)),
            ]
        });
        let windows = zone.windows.iter().map(|window| {
            let kind = project.window_type(window.window_type);
            vec![
                zone.name.clone(),
                window.name.clone(),
                kind.map_or_else(String::new, |k| k.name.clone()),
                number(window.area_m2, 1),
                kind.map_or_else(String::new, |k| number(k.u_w_m2k, 2)),
            ]
        });
        parts.chain(windows).collect::<Vec<_>>()
    });
    let mut html = table(
        &[
            "table.zone",
            "field.name",
            "field.construction",
            "table.area",
            "table.u_value",
        ],
        parts,
    );
    let bridges = project.zones.iter().flat_map(|zone| {
        zone.thermal_bridges.iter().map(|bridge| {
            vec![
                zone.name.clone(),
                bridge.name.clone(),
                number(bridge.psi_w_mk, 3),
                number(bridge.length_m, 1),
                number(bridge.psi_w_mk * bridge.length_m, 2),
            ]
        })
    });
    let mut bridges = bridges.peekable();
    if bridges.peek().is_some() {
        let _ = write!(html, "<h3>{}</h3>", escape(&tr("section.thermal_bridges")));
        html += &table(
            &[
                "table.zone",
                "field.name",
                "report.psi",
                "report.length",
                "field.loss",
            ],
            bridges,
        );
    }
    let envelope = Envelope::of(project, &project.zones);
    html += &table(
        &[],
        [
            vec![
                tr("report.envelope_area").to_string(),
                format!("{} m²", number(envelope.area_m2, 1)),
            ],
            vec![
                tr("report.envelope_loss").to_string(),
                format!("{} W/K", number(envelope.loss_w_k, 2)),
            ],
        ],
    );
    html
}

fn comfort(project: &Project, calculation: &Calculation) -> String {
    let simulation = &calculation.results.simulation;
    let rows = project
        .zones
        .iter()
        .zip(&simulation.zones)
        .zip(&simulation.unmet_hours)
        .map(|((zone, hours), unmet)| {
            let min_c = hours
                .iter()
                .map(|h| h.indoor_c)
                .fold(f64::INFINITY, f64::min);
            let max_c = hours
                .iter()
                .map(|h| h.indoor_c)
                .fold(f64::NEG_INFINITY, f64::max);
            let peak_c = hours
                .iter()
                .map(|h| h.operative_c)
                .fold(f64::NEG_INFINITY, f64::max);
            vec![
                zone.name.clone(),
                format!("{} °C", number(min_c, 1)),
                format!("{} °C", number(max_c, 1)),
                format!("{} °C", number(peak_c, 1)),
                format!("{} h", number(unmet.heating as f64, 0)),
                format!("{} h", number(unmet.cooling as f64, 0)),
            ]
        });
    let table = table(
        &[
            "table.zone",
            "report.min_air",
            "report.max_air",
            "report.max_operative",
            "report.unmet_heating",
            "report.unmet_cooling",
        ],
        rows,
    );
    format!("<p>{}</p>{table}", escape(&tr("report.unmet_hint")))
}

/// A page that any browser shows and prints. It holds everything it needs, in one file.
pub fn report(calculation: &Calculation, date: &str) -> String {
    let project = &calculation.project;
    let results = &calculation.results;
    let info = &project.info;
    let facts = table(
        &[],
        [
            ("field.property", info.property.clone()),
            ("field.project_number", info.number.clone()),
            ("field.company", info.company.clone()),
            ("field.engineer", info.engineer.clone()),
            ("report.date", date.to_owned()),
            ("field.climate", calculation.climate.name.clone()),
            ("field.municipality", project.site.municipality.clone()),
            ("report.zones", project.zones.len().to_string()),
            (
                "rule.floor_area",
                format!("{} m²", number(results.floor_area_m2, 1)),
            ),
            (
                "rule.level",
                project
                    .level
                    .map(text::level)
                    .unwrap_or_default()
                    .to_string(),
            ),
            ("field.notes", info.notes.clone()),
        ]
        .into_iter()
        .filter(|(_, value)| !value.trim().is_empty())
        .map(|(key, value)| vec![tr(key).to_string(), value]),
    );
    let bought = results
        .bought
        .building
        .iter()
        .map(|(carrier, energy)| (text::carrier(*carrier), *energy))
        .chain([(
            tr("flow.activity_electricity"),
            results.bought.activity_electricity,
        )])
        .map(|(name, energy)| {
            vec![
                name.to_string(),
                number(energy, 0),
                number(energy / results.floor_area_m2, 1),
            ]
        });
    let bought = table(
        &["table.carrier", "report.energy_kwh", "report.energy_kwh_m2"],
        bought,
    );
    let title = escape(&info.name);
    let heading = |key: &str| format!("<h2>{}</h2>", escape(&tr(key)));
    let sections = [
        format!(
            "<header><p>{}</p><h1>{title}</h1></header>{facts}",
            escape(&tr("report.title"))
        ),
        heading("nav.rules") + &rules(calculation),
        heading("chart.bought") + &format!("<p>{}</p>", escape(&tr("chart.bought_hint"))) + &bought,
        heading("report.comfort") + &comfort(project, calculation),
        heading("chart.months")
            + &months_chart(&results.months)
            + &format!(
                "<div class=\"legends\"><div><h3>{}</h3>{}</div><div><h3>{}</h3>{}</div></div>",
                escape(&tr("chart.supplied")),
                legend(SUPPLIED, &results.months),
                escape(&tr("chart.emitted")),
                legend(EMITTED, &results.months)
            ),
        heading("report.flows")
            + &format!("<p>{}</p>", escape(&tr("table.flows_hint")))
            + &format!("<h3>{}</h3>", escape(&tr("table.supplied")))
            + &flow_table(SUPPLIED, calculation, true)
            + &format!("<h3>{}</h3>", escape(&tr("table.emitted")))
            + &flow_table(EMITTED, calculation, true)
            + &format!("<h3>{}</h3>", escape(&tr("table.electricity")))
            + &flow_table(ELECTRICITY, calculation, false),
        heading("report.envelope") + &envelope(project),
        format!(
            "<footer><p>{}</p><p><strong>{}</strong> {}</p></footer>",
            escape(&rust_i18n::t!(
                "report.made_with",
                version = env!("CARGO_PKG_VERSION"),
            )),
            escape(&tr("report.climate_source")),
            escape(&calculation.climate.source)
        ),
    ];
    let body: String = sections
        .iter()
        .map(|section| format!("<section>{section}</section>"))
        .collect();
    format!(
        "<!DOCTYPE html><html lang=\"sv\"><head><meta charset=\"utf-8\"><title>{title}</title><style>{STYLE}</style></head><body>{body}</body></html>"
    )
}

/// Every hour of the year, for Excel: semicolons and decimal commas.
pub fn hours(calculation: &Calculation) -> String {
    let project = &calculation.project;
    const KEYS: [&str; 10] = [
        "indoor",
        "operative",
        "heating",
        "cooling",
        "solar",
        "transmission",
        "ventilation",
        "infiltration",
        "airing",
        "hot_water",
    ];
    let plain = |value: f64, decimals: usize| format!("{value:.decimals$}").replace('.', ",");
    // Excel reads the file as UTF-8 only when it starts with a byte order mark.
    let mut text = String::from("\u{feff}");
    text += &tr("export.time");
    let _ = write!(text, ";{}", tr("export.outdoor"));
    for zone in &project.zones {
        for key in KEYS {
            let name = zone.name.replace([';', '\n', '"'], " ");
            let _ = write!(text, ";{name}: {}", tr(&format!("export.{key}")));
        }
    }
    text.push_str("\r\n");
    let mut hour_of_year = 0;
    for (month, days) in MONTH_DAYS.iter().enumerate() {
        for hour in 0..days * 24 {
            let outdoor_c = calculation.climate.hours[hour_of_year].temperature_c;
            let _ = write!(
                text,
                "{:02}-{:02} {:02}:00;{}",
                month + 1,
                hour / 24 + 1,
                hour % 24,
                plain(outdoor_c, 1)
            );
            for zone in &calculation.results.simulation.zones {
                let h = &zone[hour_of_year];
                for temperature_c in [h.indoor_c, h.operative_c] {
                    let _ = write!(text, ";{}", plain(temperature_c, 2));
                }
                for power_w in [
                    h.heating_w + h.coil_heating_w,
                    h.cooling_w + h.coil_cooling_w,
                    h.solar_w,
                    h.transmission_w + h.window_transmission_w + h.ground_w,
                    h.ventilation_w - h.recovered_w,
                    h.infiltration_w,
                    h.airing_w,
                    h.hot_water_w,
                ] {
                    let _ = write!(text, ";{}", plain(power_w, 0));
                }
            }
            text.push_str("\r\n");
            hour_of_year += 1;
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use dygn_core::climate::Climate;
    use dygn_core::compliance::{ComplianceError, check};
    use dygn_core::library::example_house;
    use dygn_core::results::calculate;

    use super::*;

    fn calculated(project: &Project) -> Calculation {
        let climate = Climate::from_library("malmo").unwrap();
        Calculation {
            project: project.clone(),
            results: calculate(project, &climate).unwrap(),
            rules: check(project, &climate, project.level),
            climate,
        }
    }

    #[test]
    fn the_report_shows_names_as_they_were_written() {
        let mut project = example_house();
        project.info.name = "Rör & Luft <Söder>".to_owned();
        project.zones[0].name = "<script>".to_owned();
        let page = report(&calculated(&project), "2026-12-28");
        assert!(page.contains("<h1>Rör &amp; Luft &lt;Söder&gt;</h1>"));
        assert!(!page.contains("<script>"));
        assert!(!page.contains("NaN"));
    }

    #[test]
    fn the_report_explains_missing_climate_data_without_menu_instructions() {
        let mut calculation = calculated(&example_house());
        calculation.rules = Err(ComplianceError::NoDesignTemperature);
        let section = rules(&calculation);
        assert!(section.contains(tr("error.no_design_temperature").as_ref()));
        assert!(!section.contains(tr("error.select_place").as_ref()));
    }

    #[test]
    fn the_report_says_yes_only_for_fossil_combustion() {
        let mut project = example_house();
        let label = tr("rule.fossil_combustion");
        let answer = |key| row([label.to_string(), tr(key).to_string()], "td");
        assert!(rules(&calculated(&project)).contains(&answer("rule.no")));
        project.plant.boiler.carrier = dygn_core::model::EnergyCarrier::FossilFuel;
        assert!(rules(&calculated(&project)).contains(&answer("rule.yes")));
    }

    #[test]
    fn the_hours_have_the_same_columns_on_every_row() {
        let mut project = example_house();
        project.zones[0].name = "A;B".to_owned();
        let text = hours(&calculated(&project));
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 8761);
        let columns = lines[0].split(';').count();
        assert!(lines.iter().all(|line| line.split(';').count() == columns));
        assert!(lines[1].starts_with("01-01 00:00;"));
        assert!(lines[8760].starts_with("12-31 23:00;"));
    }

    #[test]
    fn report_uses_the_slab_and_internal_boundaries_of_the_actual_envelope() {
        let project = example_house();
        let html = envelope(&project);
        // Ground coupling at 80 m² and 36 m perimeter, not the resistance of a vertical wall.
        let (parts, bridges) = html.split_once("</table>").unwrap();
        assert!(parts.contains("<td>0,106</td>"));
        assert!(!parts.contains("<td>0,120</td>"));
        assert!(!parts.contains("<td>0,541</td>"), "internal wall");
        assert!(bridges.contains(&project.zones[0].thermal_bridges[0].name));
        assert!(bridges.contains("<td>0,120</td>"), "perimeter bridge Ψ");
    }

    #[test]
    fn report_discloses_the_hours_when_the_room_heater_cannot_keep_up() {
        let mut project = example_house();
        project.zones[0].max_heating_w = Some(500.0);
        let calculation = calculated(&project);
        let hours = calculation.results.simulation.zones[0]
            .iter()
            .filter(|h| h.indoor_c < 21.0 - 1e-6)
            .count();
        assert!(hours > 0);
        let html = report(&calculation, "2026-12-28");
        assert!(html.contains(&format!("{} h", number(hours as f64, 0))));
    }

    #[test]
    fn a_small_excess_is_visible_instead_of_two_equal_rounded_numbers() {
        let mut calculation = calculated(&example_house());
        let limits = calculation.rules.as_mut().unwrap();
        limits.energy_performance = Requirement {
            value: 82.81,
            limit: 82.8,
        };
        limits.mean_u = Requirement {
            value: 0.4004,
            limit: 0.4,
        };
        limits.electric_power = Requirement {
            value: 27.21,
            limit: 27.2,
        };
        let html = rules(&calculation);
        assert!(html.contains("82,81 kWh/m²"));
        assert!(html.contains("0,4004 W/m²K"));
        assert!(html.contains("27,21 W/m²"));
        assert_eq!(html.matches(tr("rule.not_met").as_ref()).count(), 3);
    }
}
