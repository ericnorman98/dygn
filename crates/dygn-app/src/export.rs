//! The report and the hourly values, as files for other people and programs.

use std::fmt::Write as _;

use dygn_core::climate::DesignWinter;
use dygn_core::compliance::{Envelope, Level, Requirement, partition_u_w_m2k, weighting_factor};
use dygn_core::details::{Outcome, outcome};
use dygn_core::model::{
    ClimateChoice, Construction, CoolingSource, Detail, Exposure, Fill, HeatSource, Id, Measured,
    OperatingCase, Part, Price, Project, Shade, Shading, SideScreen, Window, WindowType, Zone,
};
use dygn_core::resolve::with_areas;
use dygn_core::results::{Balance, MONTH_DAYS};
use dygn_core::simulate::ZoneHour;
use dygn_core::solar::Orientation;
use dygn_core::validate::Place;
use rust_i18n::t;

use crate::charts::axis;
use crate::detail::{Drawing, LINE, figures, note};
use crate::figures::{COST_COLUMNS, TOO_WARM_C, cost_rows, experience, key_figures};
use crate::flows::{ELECTRICITY, EMITTED, Flow, SUPPLIED, bought_electricity, total};
use crate::format::{comparison, compass_point, day, editable, exact, number, rounded};
use crate::lists::is_used;
use crate::nav::List;
use crate::pages::weekdays;
use crate::results::{
    SMALLEST_SHOWN_KWH, TYPICAL_USE, ZONE_COLUMNS, bought_rows, flow_unit, flows_hint, loss_tables,
    typical_cells, typical_use_hint, zone_cells,
};
use crate::session::Calculation;
use crate::text::{self, tr};

const STYLE: &str = include_str!("report.css");

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Text that a browser may break inside its longest words, so that a name can't push a table off
/// the page.
fn breakable(text: &str) -> String {
    const LONGEST: usize = 25;
    let mut result = String::new();
    let mut unbroken = 0;
    for letter in text.chars() {
        // A thousands space holds a number together, and numbers are short.
        unbroken = if letter.is_whitespace() {
            0
        } else {
            unbroken + 1
        };
        result += &escape(letter.encode_utf8(&mut [0; 4]));
        if unbroken == LONGEST {
            result += "<wbr>";
            unbroken = 0;
        }
    }
    result
}

/// Text inside a style sheet, where a name may hold anything.
fn css_text(text: &str) -> String {
    let escaped: String = text
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == ' ' {
                c.to_string()
            } else {
                format!("\\{:x} ", u32::from(c))
            }
        })
        .collect();
    format!("\"{escaped}\"")
}

fn row(cells: impl IntoIterator<Item = String>, tag: &str) -> String {
    let cells: String = cells
        .into_iter()
        .map(|cell| format!("<{tag}>{}</{tag}>", breakable(&cell)))
        .collect();
    format!("<tr>{cells}</tr>")
}

fn table(header: &[&str], rows: impl IntoIterator<Item = Vec<String>>) -> String {
    table_with_texts(1, header, rows)
}

/// A table whose first columns hold words, which stand to the left. Without a header it is a list
/// of facts: what, and its value.
fn table_with_texts(
    texts: usize,
    header: &[&str],
    rows: impl IntoIterator<Item = Vec<String>>,
) -> String {
    let (class, head) = if header.is_empty() {
        ("facts".to_owned(), String::new())
    } else {
        let names = header.iter().map(|key| tr(key).to_string());
        let head = format!("<thead>{}</thead>", row(names, "th"));
        (format!("texts-{texts}"), head)
    };
    let body: String = rows.into_iter().map(|cells| row(cells, "td")).collect();
    format!("<table class=\"{class}\">{head}<tbody>{body}</tbody></table>")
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

/// The flows of the year and its months, with a last row that sums them up.
fn flow_table(
    flows: &[Flow],
    calculation: &Calculation,
    (last, sum): (&str, &dyn Fn(&Balance) -> f64),
) -> String {
    let results = &calculation.results;
    let unit = flow_unit(results);
    let periods = || std::iter::once(&results.year).chain(&results.months);
    let month_keys: Vec<String> = (1..=12)
        .map(|month| format!("month.short_{month}"))
        .collect();
    let header: Vec<&str> = ["table.flow", "table.year"]
        .into_iter()
        .chain(month_keys.iter().map(String::as_str))
        .collect();
    let last = std::iter::once(tr(last).to_string())
        .chain(periods().map(|b| unit.show(sum(b))))
        .collect();
    let rows = flows
        .iter()
        .filter(|flow| periods().any(|b| (flow.value)(b) > 0.0))
        .map(|flow| {
            std::iter::once(flow.name().to_string())
                .chain(periods().map(|b| unit.show((flow.value)(b))))
                .collect()
        })
        .chain([last]);
    with_sum(&table(&header, rows))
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

fn paragraph(text: &str) -> String {
    format!("<p>{}</p>", escape(text))
}

/// What isn't met has to stand out from what is, on paper as well. The verdict ends its cell.
fn with_failures(table: &str) -> String {
    let not_met = text::verdict(Some(false));
    table.replace(
        &format!("{not_met}</td>"),
        &format!("<strong>{not_met}</strong></td>"),
    )
}

/// A table whose last row sums up the others.
fn with_sum(table: &str) -> String {
    table.replacen("<table class=\"", "<table class=\"summed ", 1)
}

/// What most readers look for: the verdicts, and the figures that the program shows beside them.
fn summary(calculation: &Calculation) -> String {
    let mut rows = Vec::new();
    if let Ok(rules) = &calculation.rules {
        let line = |key: &str, r: &Requirement, unit: &str, decimals: usize| {
            let (actual, limit) = comparison(r, decimals);
            let limit = limit.map_or_else(String::new, |limit| {
                format!(" ({} {limit})", tr("rule.at_most"))
            });
            let verdict = text::verdict(r.is_met());
            vec![
                tr(&format!("rule.{key}")).to_string(),
                format!("{actual} {unit}{limit}. {verdict}"),
            ]
        };
        let not_judged = || {
            let name = tr("rule.energy_performance").to_string();
            vec![name, tr("report.not_judged").to_string()]
        };
        rows.push(rules.energy_performance.as_ref().map_or_else(
            |_| not_judged(),
            |energy| line("energy_performance", energy, "kWh/m²", 1),
        ));
        rows.push(line("mean_u", &rules.mean_u, "W/m²K", 2));
        rows.push(line("electric_power", &rules.electric_power, "W/m²", 1));
        rows.push(vec![
            tr("rule.fossil_free").to_string(),
            text::verdict(rules.is_fossil_rule_met()).to_string(),
        ]);
    }
    let figures = key_figures(&calculation.results).into_iter();
    rows.extend(figures.map(|(key, value)| vec![tr(key).to_string(), value]));
    with_failures(&table(&[], rows)) + &paragraph(&tr("report.powers_hint"))
}

/// What each zone needs, when there is more than one.
fn zones(calculation: &Calculation) -> String {
    let zones = &calculation.project.zones;
    if zones.len() < 2 {
        return String::new();
    }
    let rows = zones.iter().zip(&calculation.results.simulation.zones);
    let rows = rows.map(|(zone, hours)| {
        let name = std::iter::once(zone.name.clone());
        name.chain(zone_cells(zone, hours)).collect()
    });
    format!("<h2>{}</h2>", escape(&tr("nav.zones"))) + &table(&ZONE_COLUMNS, rows)
}

fn losses(project: &Project) -> String {
    // Each part has its loss among the inputs.
    let kinds = loss_tables(project).into_iter().map(|losses| {
        let [loss, share] = losses.sum;
        vec![tr(losses.title).to_string(), loss, share]
    });
    let header = ["field.name", "field.loss", "table.share"];
    paragraph(&tr("report.losses_hint")) + &table(&header, kinds) + &whole_envelope(project)
}

fn whole_envelope(project: &Project) -> String {
    let envelope = Envelope::of(project, &project.zones);
    table(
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
    )
}

fn rules(calculation: &Calculation) -> String {
    let project = &calculation.project;
    let rules = match &calculation.rules {
        Ok(rules) => rules,
        Err(error) => {
            let (heading, why) = (tr("rule.not_judged"), text::compliance_error(error));
            return format!(
                "<p class=\"note\"><strong>{}</strong> {}</p>",
                escape(&heading),
                escape(&why)
            );
        }
    };
    let line = |key: &str, r: &Requirement, unit: &str, decimals: usize| {
        let (actual, limit) = comparison(r, decimals);
        vec![
            tr(&format!("rule.{key}")).to_string(),
            format!("{actual} {unit}"),
            limit.map_or_else(|| "–".to_owned(), |limit| format!("{limit} {unit}")),
            text::verdict(r.is_met()).to_string(),
        ]
    };
    let energy = match &rules.energy_performance {
        Ok(energy) => line("energy_performance", energy, "kWh/m²", 2),
        Err(_) => vec![
            tr("rule.energy_performance").to_string(),
            "–".to_owned(),
            "–".to_owned(),
            tr("report.not_judged").to_string(),
        ],
    };
    let fossil = vec![
        tr("rule.fossil_combustion").to_string(),
        text::fossil_combustion(rules).to_string(),
        if rules.level == Level::Existing {
            "–".to_owned()
        } else {
            tr("rule.no").to_string()
        },
        text::verdict(rules.is_fossil_rule_met()).to_string(),
    ];
    let requirements = table(
        &[
            "table.requirement",
            "table.building",
            "table.limit",
            "table.verdict",
        ],
        [
            energy,
            line("mean_u", &rules.mean_u, "W/m²K", 3),
            line("electric_power", &rules.electric_power, "W/m²", 2),
            fossil,
        ],
    );
    let requirements = with_failures(&requirements);
    let fact = |key: &str, value: String| vec![tr(&format!("rule.{key}")).to_string(), value];
    let facts = table(
        &[],
        [
            fact("geographic_factor", number(rules.geographic_factor, 1)),
            fact("design_temperature", text::design_temperature(rules)),
            fact(
                "time_constant",
                format!("{} h", number(rules.time_constant_h, 0)),
            ),
        ],
    );
    let typical = &rules.typical;
    let sum = rules.energy_performance.as_ref().ok().map(|energy| {
        vec![
            tr("rule.energy_performance").to_string(),
            String::new(),
            String::new(),
            format!("{} kWh/m²", number(energy.value, 2)),
        ]
    });
    let carriers = typical.bought.building.iter();
    let carriers = table(
        &[
            "table.carrier",
            "table.bought_typical",
            "table.weight",
            "table.weighted",
        ],
        carriers
            .map(|(carrier, kwh)| {
                let weight = weighting_factor(*carrier);
                let per_area = kwh / typical.floor_area_m2;
                vec![
                    text::carrier(*carrier).to_string(),
                    format!("{} kWh/m²", number(per_area, 2)),
                    number(weight, 1),
                    format!("{} kWh/m²", number(weight * per_area, 2)),
                ]
            })
            .chain(sum),
    );
    let mut html = paragraph(&tr("report.scope")) + &requirements;
    if let Err(missing) = &rules.energy_performance {
        html += &paragraph(&text::cooling_estimate(missing));
    }
    if rules.level == Level::Existing {
        html += &paragraph(&tr("rule.existing_hint"));
    }
    html += &facts;
    // Without the cooling, the parts would add up to a number that isn't the answer.
    if rules.energy_performance.is_ok() {
        html += &sub_heading("rule.weighting");
        html += &with_sum(&carriers);
    }
    html += &sub_heading("report.typical_use");
    html += &paragraph(&typical_use_hint(project));
    html += &table(
        &TYPICAL_USE,
        project.zones.iter().map(|zone| {
            let name = zone.name.clone();
            std::iter::once(name)
                .chain(typical_cells(project, zone))
                .collect()
        }),
    );
    let deductions = &project.deductions;
    if deductions.outdoor_air_share > 0.0 || deductions.hot_water_share > 0.0 {
        let reason = match deductions.reason.trim() {
            "" => tr("report.no_reason").to_string(),
            reason => reason.to_owned(),
        };
        html += &sub_heading("report.deductions");
        html += &paragraph(&t!(
            "report.deduction",
            air = percent(deductions.outdoor_air_share),
            water = percent(deductions.hot_water_share),
            reason = reason
        ));
    }
    html
}

fn sub_heading(key: &str) -> String {
    format!("<h3>{}</h3>", escape(&tr(key)))
}

/// How the areas were measured, for those that weren't typed in.
fn measures(project: &Project) -> String {
    let rows = project.zones.iter().flat_map(|zone| {
        let area = |m2: f64| format!("{} m²", number(m2, 2));
        let part = |index: usize| zone.parts.get(index).map(|part| part.name.clone());
        let measured = zone.measures.iter().map(move |measure| {
            let name = match measure.of {
                Measured::Floor => Some(tr("field.floor_area").into()),
                Measured::Part(index) => part(index),
                Measured::Window(index) => zone.windows.get(index).map(|w| w.name.clone()),
            };
            let size = format!(
                "{} × {} m × {} m",
                editable(measure.count),
                editable(measure.width_m),
                editable(measure.height_m)
            );
            (name, size, measure.area_m2())
        });
        let net = with_areas(zone);
        let deducted = zone
            .windows
            .iter()
            .zip(net.windows)
            .filter_map(move |(window, net)| {
                let what = t!("report.deducted_window", name = window.name).into_owned();
                Some((part(window.sits_in?), what, -net.area_m2))
            });
        measured.chain(deducted).map(move |(name, size, area_m2)| {
            vec![
                zone.name.clone(),
                name.unwrap_or_default(),
                size,
                area(area_m2),
            ]
        })
    });
    let rows: Vec<_> = rows.collect();
    if rows.is_empty() {
        return String::new();
    }
    let header = ["table.zone", "field.name", "section.measures", "field.area"];
    sub_heading("section.measures") + &table_with_texts(3, &header, rows)
}

fn detail_drawing(detail: &Detail, outcome: &Outcome) -> String {
    const WIDTH: f64 = 480.0;
    let drawing = Drawing::new(detail, &outcome.picture);
    let height = WIDTH / drawing.shape;
    let mut svg = format!(
        r#"<svg class="drawing" viewBox="0 0 {WIDTH} {height:.1}" role="img" aria-label="{}" shape-rendering="crispEdges">"#,
        escape(&detail.name)
    );
    let lines = drawing.lines.iter().map(|patch| (*patch, LINE));
    for (patch, color) in drawing.areas.iter().copied().chain(lines) {
        // Writing to a string never fails.
        let _ = write!(
            svg,
            r##"<rect x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}" fill="#{color:06x}"/>"##,
            patch.left * WIDTH,
            patch.top * height,
            patch.width * WIDTH,
            patch.height * height,
        );
    }
    svg + "</svg>"
}

/// How the thermal bridges that come from a drawing were worked out.
fn details(project: &Project) -> String {
    let is_used = |detail: &&Detail| is_used(List::Details, project, detail.id);
    let mut html = String::new();
    for detail in project.details.iter().filter(is_used) {
        let Ok(outcome) = outcome(detail) else {
            continue;
        };
        html += &format!("<h3>{}</h3>", breakable(&detail.name));
        html += &detail_drawing(detail, &outcome);
        let mut facts = figures(detail, &outcome);
        if !detail.is_point {
            let measured = tr(if detail.passes_partitions {
                "choice.past_partitions"
            } else {
                "choice.up_to_partitions"
            });
            facts.push((tr("field.walls_measured"), measured.into()));
        }
        let facts = facts.into_iter();
        html += &table(&[], facts.map(|(what, value)| vec![what.into(), value]));
        html += &note(detail, &outcome).map_or_else(String::new, |note| paragraph(&note));
        let mut header = vec![
            "field.fill",
            "field.conductivity_or_resistance",
            "field.from_left",
            "field.width",
            "field.from_bottom",
            "field.block_height",
        ];
        if detail.is_point {
            header.extend(["field.from_front", "field.depth"]);
        }
        let blocks = detail.blocks.iter().map(|block| {
            let (name, property) = match &block.fill {
                Fill::Solid(material) => (material.name.clone(), material.conductivity_w_mk),
                Fill::Indoors { surface_m2k_w } => (tr("detail.indoors").into(), *surface_m2k_w),
                Fill::Outdoors { surface_m2k_w } => (tr("detail.outdoors").into(), *surface_m2k_w),
            };
            let mut places_m = vec![block.x_m, block.width_m, block.y_m, block.height_m];
            if detail.is_point {
                places_m.extend([block.z_m, block.depth_m]);
            }
            let places = places_m.into_iter().map(|m| exact(m * 1000.0));
            [name, exact(property)].into_iter().chain(places).collect()
        });
        html += &table(&header, blocks.collect::<Vec<_>>());
    }
    html
}

/// A share as the user typed it in, without the percent sign.
fn percent(share: f64) -> String {
    exact(share * 100.0)
}

fn exact_or_dash(value: Option<f64>) -> String {
    value.map_or_else(|| "–".to_owned(), exact)
}

/// Areas can come from measurements, and then have more decimals than anyone wants to read.
fn area(area_m2: f64) -> String {
    number(area_m2, 2)
}

/// Everything the figures rest on that isn't among the surfaces, as it was typed in. The rules ask
/// for it: BFS 2026:9, chapter 1, sections 20 and 23.
fn inputs(project: &Project) -> String {
    let kilowatts = |watts: Option<f64>| exact_or_dash(watts.map(|watts| watts / 1000.0));
    let mut html = surroundings(project) + &sub_heading("report.inputs_zones");
    html += &table_with_texts(
        2,
        &[
            "table.zone",
            "report.category",
            "rule.floor_area",
            "field.air_volume",
            "report.storeys",
            "report.supply_exhaust",
            "report.unit",
            "report.max_powers",
            "field.operating_case",
        ],
        project.zones.iter().map(|zone| {
            let unit = zone.air_handling_unit;
            let unit = unit.and_then(|id| project.air_handling_unit(id));
            vec![
                zone.name.clone(),
                text::category(zone.category).to_string(),
                format!("{}\u{a0}m²", area(zone.floor_area_m2)),
                format!("{}\u{a0}m³", exact(zone.air_volume_m3)),
                zone.storeys.to_string(),
                format!(
                    "{}/{}",
                    exact(zone.supply_air_l_s),
                    exact(zone.exhaust_air_l_s)
                ),
                unit.map_or_else(|| "–".to_owned(), |unit| unit.name.clone()),
                format!(
                    "{}/{}",
                    kilowatts(zone.max_heating_w),
                    kilowatts(zone.max_cooling_w)
                ),
                case_name(project, zone.operating_case),
            ]
        }),
    );

    let boosted = project.zones.iter().filter_map(|zone| {
        let boost = zone.boost?;
        Some(vec![
            zone.name.clone(),
            percent(boost.largest_share),
            format!("{}–{}", exact(boost.from_c), exact(boost.to_c)),
        ])
    });
    let mut boosted = boosted.peekable();
    if boosted.peek().is_some() {
        html += &sub_heading("section.boost");
        html += &table(
            &["table.zone", "report.boost_share", "report.boost_range"],
            boosted,
        );
    }

    html += &moisture(project);
    html += &operating_cases(project);
    html += &schedule(project);
    html += &air_handling_units(project);
    html += &sub_heading("report.systems");
    html += &systems(project);
    html + &window_types(project) + &shades(project)
}

fn case_name(project: &Project, id: Id) -> String {
    let case = project.operating_case(id);
    case.map_or_else(String::new, |case| case.name.clone())
}

fn operating_cases(project: &Project) -> String {
    let cases = || {
        let is_used = |case: &&OperatingCase| is_used(List::OperatingCases, project, case.id);
        project.operating_cases.iter().filter(is_used)
    };
    let mut html = sub_heading("report.cases");
    html += &table(
        &[
            "field.operating_case",
            "report.setpoints",
            "report.airing",
            "report.air_share",
            "report.loads",
            "report.hot_water",
            "report.moisture",
        ],
        cases().map(|case| {
            vec![
                case.name.clone(),
                format!(
                    "{}/{}",
                    exact(case.heat_to_c),
                    exact_or_dash(case.cool_to_c)
                ),
                exact_or_dash(case.air_out_above_c),
                percent(case.ventilation_share),
                format!(
                    "{}/{}/{}",
                    exact(case.people_w_m2),
                    exact(case.activity_electricity_w_m2),
                    exact(case.building_electricity_w_m2)
                ),
                exact(case.hot_water_w_m2),
                exact(case.moisture_g_h_m2),
            ]
        }),
    );
    let mut judged = cases()
        .filter_map(|case| {
            let activity = case.activity?;
            Some(vec![
                case.name.clone(),
                format!("{} met", exact(activity.activity_met)),
                format!(
                    "{}–{} clo",
                    exact(activity.lightest_clo),
                    exact(activity.warmest_clo)
                ),
                format!("{} m/s", exact(activity.air_speed_m_s)),
            ])
        })
        .peekable();
    if judged.peek().is_some() {
        let header = [
            "field.operating_case",
            "field.activity_met",
            "report.clothing",
            "field.air_speed",
        ];
        html += &sub_heading("section.comfort");
        html += &table(&header, judged);
    }
    html
}

/// When the zones are used in another way, or nothing when they never are.
fn schedule(project: &Project) -> String {
    let times = project.zones.iter().flat_map(|zone| {
        zone.schedule.iter().map(|rule| {
            vec![
                zone.name.clone(),
                case_name(project, rule.operating_case),
                format!("{}–{}", day(rule.first_day), day(rule.last_day)),
                weekdays(rule.weekdays),
                format!("{}–{}", rule.from_hour, rule.to_hour),
            ]
        })
    });
    let mut times = times.peekable();
    if times.peek().is_none() {
        return String::new();
    }
    let header = [
        "table.zone",
        "field.operating_case",
        "report.days",
        "field.weekdays",
        "report.hours",
    ];
    sub_heading("report.schedule") + &table_with_texts(5, &header, times)
}

fn air_handling_units(project: &Project) -> String {
    let units = project.air_handling_units.iter().filter(|unit| {
        let mut zones = project.zones.iter();
        zones.any(|zone| zone.air_handling_unit == Some(unit.id))
    });
    let mut units = units.peekable();
    if units.peek().is_none() {
        return String::new();
    }
    let header = [
        "report.unit",
        "report.recirculated",
        "report.recovery",
        "report.coldest",
        "report.supply_target",
        "report.fans",
    ];
    let rows = units.map(|unit| {
        let recovery = unit.heat_recovery;
        vec![
            unit.name.clone(),
            percent(unit.recirculated_share),
            recovery.map_or_else(|| "–".to_owned(), percent),
            exact_or_dash(recovery.map(|_| unit.coldest_exhaust_c)),
            format!(
                "{}/{}",
                exact_or_dash(unit.heat_supply_to_c),
                exact_or_dash(unit.cool_supply_to_c)
            ),
            format!(
                "{}/{}",
                exact(unit.supply_fan_kw_per_m3_s),
                exact(unit.exhaust_fan_kw_per_m3_s)
            ),
        ]
    });
    sub_heading("report.units") + &table(&header, rows)
}

fn window_types(project: &Project) -> String {
    let is_used = |kind: &&WindowType| {
        let mut windows = project.zones.iter().flat_map(|zone| &zone.windows);
        windows.any(|window| window.window_type == kind.id)
    };
    let shading = |shading: Shading| {
        let text = t!(
            "report.shading_limits",
            share = percent(shading.transmitted_share),
            irradiance = exact(shading.above_irradiance_w_m2),
            indoor = exact(shading.above_indoor_c)
        );
        text.into_owned()
    };
    let rows = project.window_types.iter().filter(is_used).map(|kind| {
        vec![
            kind.name.clone(),
            exact(kind.u_w_m2k),
            percent(kind.solar_factor),
            percent(kind.glazed_share),
            kind.shading.map_or_else(|| "–".to_owned(), shading),
        ]
    });
    let header = [
        "field.window_type",
        "table.u_value",
        "report.solar_factor",
        "report.glazed",
        "report.shading",
    ];
    sub_heading("report.windows") + &table(&header, rows)
}

fn shade_name(project: &Project, shade: &Shade) -> String {
    text::place(project, Place::Shade(shade.id)).into()
}

/// What shades the windows besides their horizon, or nothing when none of it is in use.
fn shades(project: &Project) -> String {
    let used = || {
        let is_used = |shade: &&Shade| is_used(List::Shades, project, shade.id);
        project.shades.iter().filter(is_used)
    };
    let screen = |screen: Option<SideScreen>| {
        screen.map_or_else(
            || "–".to_owned(),
            |screen| format!("{}/{}", exact(screen.depth_m), exact(screen.distance_m)),
        )
    };
    let around = used().filter(|shade| shade.sticks_out()).map(|shade| {
        let overhang = shade.overhang.map(|overhang| {
            let (depth_m, distance_m) = (overhang.depth_m, overhang.distance_m);
            let sizes = [depth_m, distance_m, overhang.past_sides_m];
            sizes.map(exact).join("/")
        });
        let (width_m, height_m) = (shade.opening_width_m, shade.opening_height_m);
        vec![
            shade_name(project, shade),
            format!("{} × {}", exact(width_m), exact(height_m)),
            overhang.unwrap_or_else(|| "–".to_owned()),
            screen(shade.left),
            screen(shade.right),
        ]
    });
    let obstacles = used().flat_map(|shade| {
        shade.obstacles.iter().map(|obstacle| {
            vec![
                shade_name(project, shade),
                obstacle.name.clone(),
                azimuth(obstacle.from_deg),
                azimuth(obstacle.to_deg),
                exact(obstacle.height_deg),
            ]
        })
    });
    let (mut around, mut obstacles) = (around.peekable(), obstacles.peekable());
    let mut html = String::new();
    if around.peek().is_some() {
        let header = [
            "section.shade",
            "report.opening",
            "report.overhang",
            "report.left_screen",
            "report.right_screen",
        ];
        html += &sub_heading("report.shades");
        html += &table(&header, around);
    }
    if obstacles.peek().is_some() {
        let header = [
            "section.shade",
            "report.obstacle",
            "field.from_direction",
            "field.to_direction",
            "report.obstacle_height",
        ];
        html += &sub_heading("section.obstacles");
        html += &table_with_texts(4, &header, obstacles);
    }
    html
}

/// Cooling that condenses water and humidifiers, or nothing when no zone or unit has them.
fn moisture(project: &Project) -> String {
    let surface = |temperature_c: f64| {
        let text = t!("report.surface", temperature = exact(temperature_c));
        text.into_owned()
    };
    let mut rows = Vec::new();
    for zone in &project.zones {
        if let Some(surface_c) = zone.cooler_surface_c {
            let name = zone.name.clone();
            rows.push(vec![name, tr("report.cooler").into(), surface(surface_c)]);
        }
        if let Some(humidifier) = zone.humidifier {
            let text = t!(
                "report.humidifier",
                lowest = percent(humidifier.lowest_relative_humidity),
                heat = text::humidifier_heat(humidifier.heat)
            );
            let name = zone.name.clone();
            rows.push(vec![name, tr("report.humidification").into(), text.into()]);
        }
    }
    for unit in &project.air_handling_units {
        let is_in_use = |zone: &Zone| zone.air_handling_unit == Some(unit.id);
        if !project.zones.iter().any(is_in_use) {
            continue;
        }
        if let Some(surface_c) = unit.condensing_c() {
            let name = unit.name.clone();
            rows.push(vec![name, tr("report.coil").into(), surface(surface_c)]);
        }
        if unit.heat_recovery.is_some() && unit.moisture_recovery > 0.0 {
            let share = format!("{} %", percent(unit.moisture_recovery));
            let name = unit.name.clone();
            rows.push(vec![name, tr("field.moisture_recovery").into(), share]);
        }
    }
    if rows.is_empty() {
        return String::new();
    }
    sub_heading("section.humidity") + &table_with_texts(3, &[], rows)
}

/// Where a heat pump takes its heat, and how cold that can be when the project decides it.
fn heat_source(project: &Project, source: HeatSource) -> String {
    let name = text::heat_source(source);
    match source {
        HeatSource::ExhaustAir { coldest_c } => t!(
            "report.source_limit",
            source = name,
            limit = exact(coldest_c)
        )
        .into_owned(),
        // The boreholes decide it otherwise.
        HeatSource::Ground { brine_c } if project.plant.boreholes.is_none() => {
            t!("report.brine", source = name, temperature = exact(brine_c)).into_owned()
        }
        HeatSource::Ground { .. } | HeatSource::OutdoorAir => name.to_string(),
    }
}

fn systems(project: &Project) -> String {
    let plant = &project.plant;
    let kilo = |value: f64| exact(value / 1000.0);
    let mut rows = Vec::new();
    let mut add = |key: &str, value: String| rows.push(vec![tr(key).to_string(), value]);
    for pump in &plant.heat_pumps {
        let rated = t!(
            "report.rated",
            heat = kilo(pump.rated_heat_w),
            cop = exact(pump.rated_cop),
            source = exact(pump.rated_source_c),
            supply = exact(pump.rated_supply_c)
        );
        let source = heat_source(project, pump.source);
        let use_ = tr(if pump.makes_hot_water {
            "choice.heating_and_water"
        } else {
            "choice.heating_only"
        });
        add("report.heat_pump", format!("{source}. {use_}. {rated}"));
    }
    if let Some(boreholes) = &plant.boreholes {
        let text = t!(
            "report.boreholes",
            rows = boreholes.rows,
            per_row = boreholes.per_row,
            depth = exact(boreholes.depth_m),
            spacing = exact(boreholes.spacing_m),
            ground = exact(boreholes.undisturbed_c),
            conductivity = exact(boreholes.conductivity_w_mk),
            resistance = exact(boreholes.resistance_mk_w),
            year = boreholes.years_in_use
        );
        add("section.boreholes", text.into_owned());
    }
    let boiler = t!(
        "report.boiler",
        carrier = text::carrier(plant.boiler.carrier),
        efficiency = percent(plant.boiler.efficiency)
    );
    add("report.boiler_name", boiler.into_owned());
    let supply = t!(
        "report.supply_curve",
        coldest = exact(plant.supply_c_coldest),
        warmest = exact(plant.supply_c_warmest)
    );
    add("report.supply_water", supply.into_owned());
    add(
        "report.auxiliary",
        format!("{} W", exact(plant.auxiliary_electricity_w)),
    );
    add(
        "report.hot_water_c",
        format!("{} °C", exact(plant.hot_water_c)),
    );
    let circulation = t!(
        "report.circulation",
        loss = exact(plant.circulation_loss_w),
        useful = percent(plant.circulation_loss_useful_share)
    );
    add("field.circulation_loss", circulation.into_owned());
    match plant.cooling {
        Some(CoolingSource::Chiller { cop, rated }) => {
            let cop = exact(cop);
            let text = match rated {
                Some(rated) => t!(
                    "report.chiller_rated",
                    cop = cop,
                    outdoor = exact(rated.outdoor_c),
                    water = exact(rated.water_c)
                ),
                None => t!("report.chiller", cop = cop),
            };
            add("field.cooling", text.into_owned());
        }
        Some(CoolingSource::DistrictCooling) => {
            add("field.cooling", tr("choice.district_cooling").to_string());
        }
        None => {}
    }
    if let Some(cooling) = plant.free_cooling {
        let text = t!(
            "report.free_cooling",
            source = text::free_cooling_source(cooling.source),
            power = kilo(cooling.max_power_w),
            warmest = exact(cooling.warmest_source_c),
            cop = exact(cooling.cop)
        );
        add("section.free_cooling", text.into_owned());
    }
    if let Some(collector) = plant.solar_collector {
        let text = t!(
            "report.collector",
            area = exact(collector.area_m2),
            azimuth = azimuth(collector.orientation.azimuth_deg),
            tilt = exact(collector.orientation.tilt_deg),
            efficiency = percent(collector.zero_loss_efficiency),
            loss = exact(collector.loss_w_m2k),
            tank = exact(collector.tank_l)
        );
        add("section.solar_collector", text.into_owned());
    }
    for cells in &plant.solar_cells {
        let text = t!(
            "report.cells",
            power = kilo(cells.peak_power_w),
            azimuth = azimuth(cells.orientation.azimuth_deg),
            tilt = exact(cells.orientation.tilt_deg),
            ratio = percent(cells.performance_ratio)
        );
        add("section.solar_cells", text.into_owned());
    }
    if let Some(battery) = plant.battery {
        let text = t!(
            "report.battery",
            capacity = kilo(battery.capacity_wh),
            power = kilo(battery.max_power_w),
            efficiency = percent(battery.efficiency)
        );
        add("section.battery", text.into_owned());
    }
    table(&[], rows)
}

/// What surrounds the building, besides the weather.
fn surroundings(project: &Project) -> String {
    let site = &project.site;
    let rows = [
        ("field.wind_share", percent(site.wind_share), "%"),
        (
            "field.ground_reflectance",
            percent(site.ground_reflectance),
            "%",
        ),
        (
            "field.ground_conductivity",
            exact(site.ground_conductivity_w_mk),
            "W/mK",
        ),
    ];
    let rows = rows.map(|(key, value, unit)| vec![tr(key).to_string(), format!("{value} {unit}")]);
    sub_heading("section.site") + &table(&[], rows)
}

/// A direction in words and degrees.
fn azimuth(azimuth_deg: f64) -> String {
    let point = tr(&format!("compass_name.{}", compass_point(azimuth_deg)));
    format!("{point} ({}°)", exact(azimuth_deg))
}

fn direction(orientation: Orientation) -> String {
    let text = t!(
        "report.faces",
        azimuth = azimuth(orientation.azimuth_deg),
        tilt = exact(orientation.tilt_deg)
    );
    text.into_owned()
}

/// What is on the other side of a building part that isn't shared with another zone.
fn other_side(exposure: Exposure) -> String {
    match exposure {
        Exposure::Outdoor(orientation) => direction(orientation),
        Exposure::Ground { perimeter_m } => {
            t!("report.on_ground", perimeter = exact(perimeter_m)).into_owned()
        }
        Exposure::Unheated { reduction } => {
            t!("report.unheated", reduction = percent(reduction)).into_owned()
        }
        Exposure::Internal => tr("exposure.internal").into(),
        Exposure::Zone { .. } => tr("exposure.zone").into(),
    }
}

fn window_direction(project: &Project, window: &Window) -> String {
    let mut surface = direction(window.orientation);
    if window.horizon_deg != 0.0 {
        let angle = exact(window.horizon_deg);
        surface = t!("report.horizon", surface = surface, angle = angle).into_owned();
    }
    let shade = window.shade.and_then(|id| project.shade(id));
    match shade.filter(|shade| !shade.is_empty()) {
        Some(shade) => {
            let shade = shade_name(project, shade);
            t!("report.shaded_by", surface = surface, shade = shade).into_owned()
        }
        None => surface,
    }
}

fn envelope(project: &Project) -> String {
    let parts = project.zones.iter().flat_map(|zone| {
        let own = |part: &&Part| !matches!(part.exposure, Exposure::Zone { .. });
        let parts = zone.parts.iter().filter(own).map(|part| {
            let construction = project.construction(part.construction);
            vec![
                zone.name.clone(),
                part.name.clone(),
                construction.map_or_else(String::new, |c| c.name.clone()),
                other_side(part.exposure),
                exact(part.height_m),
                area(part.area_m2),
                Envelope::part_u_w_m2k(project, part)
                    .map_or_else(|| tr("report.excluded").to_string(), |u| number(u, 3)),
                Envelope::part_u_w_m2k(project, part)
                    .map_or_else(|| "–".to_owned(), |u| number(u * part.area_m2, 1)),
                construction
                    .filter(|_| matches!(part.exposure, Exposure::Outdoor(_)))
                    .map_or_else(|| "–".to_owned(), |c| exact(c.leakage_50pa_l_sm2)),
            ]
        });
        let windows = zone.windows.iter().map(|window| {
            let kind = project.window_type(window.window_type);
            vec![
                zone.name.clone(),
                window.name.clone(),
                kind.map_or_else(String::new, |k| k.name.clone()),
                window_direction(project, window),
                exact(window.height_m),
                area(window.area_m2),
                kind.map_or_else(String::new, |k| exact(k.u_w_m2k)),
                kind.map_or_else(String::new, |k| number(k.u_w_m2k * window.area_m2, 1)),
                kind.map_or_else(String::new, |k| exact(k.leakage_50pa_l_sm2)),
            ]
        });
        parts.chain(windows).collect::<Vec<_>>()
    });
    let mut html = table_with_texts(
        4,
        &[
            "table.zone",
            "field.name",
            "field.construction",
            "field.exposure",
            "report.height",
            "table.area",
            "table.u_value",
            "field.loss",
            "report.leakage",
        ],
        parts,
    );
    html += &between_zones(project);
    html += &layers(project);
    let bridges = project.zones.iter().flat_map(|zone| {
        zone.thermal_bridges.iter().map(|bridge| {
            let is_typed = bridge.detail.is_none();
            vec![
                zone.name.clone(),
                bridge.name.clone(),
                if is_typed {
                    exact(bridge.psi_w_mk)
                } else {
                    number(bridge.psi_w_mk, 3)
                },
                exact(bridge.length_m),
                number(bridge.loss_w_k(), 2),
            ]
        })
    });
    let mut bridges = bridges.peekable();
    if bridges.peek().is_some() {
        html += &sub_heading("section.thermal_bridges");
        html += &table_with_texts(
            2,
            &[
                "table.zone",
                "field.name",
                "field.psi",
                "field.length_or_count",
                "field.loss",
            ],
            bridges,
        );
    }
    html += &details(project);
    html
}

/// What the building parts in use are made of.
fn layers(project: &Project) -> String {
    let is_used = |construction: &&Construction| {
        let mut parts = project.zones.iter().flat_map(|zone| &zone.parts);
        parts.any(|part| part.construction == construction.id)
    };
    let used = || project.constructions.iter().filter(is_used);
    let is_heated = used().any(|construction| construction.full_heat_w_m2() > 0.0);
    let rows = used().flat_map(|construction| {
        construction.layers.iter().map(move |layer| {
            let material = &layer.material;
            let mut cells = vec![
                construction.name.clone(),
                material.name.clone(),
                exact(layer.thickness_m * 1000.0),
                exact(material.conductivity_w_mk),
                exact(material.density_kg_m3),
                exact(material.specific_heat_j_kgk),
            ];
            if is_heated {
                cells.push(exact_or_dash(layer.heated_w_m2));
            }
            cells
        })
    });
    let mut header = vec![
        "field.construction",
        "field.material",
        "report.thickness",
        "field.conductivity",
        "field.density",
        "field.specific_heat",
    ];
    if is_heated {
        header.push("field.heated");
    }
    let mut html = sub_heading("report.layers") + &table_with_texts(2, &header, rows);
    let values = used().map(|construction| {
        vec![
            construction.name.clone(),
            exact(construction.extra_u_w_m2k),
            percent(construction.solar_absorptance),
        ]
    });
    html += &sub_heading("report.construction_values");
    let header = ["field.construction", "report.extra_u", "report.absorptance"];
    html + &table(&header, values)
}

/// The walls that zones share, and the air led between them. Empty when there is neither.
fn between_zones(project: &Project) -> String {
    let name_of = |id| {
        let zone = project.zones.iter().find(|zone| zone.id == id);
        zone.map_or_else(String::new, |zone| zone.name.clone())
    };
    let walls = project.zones.iter().flat_map(|zone| {
        zone.parts.iter().filter_map(|part| {
            let Exposure::Zone { id } = part.exposure else {
                return None;
            };
            let construction = project.construction(part.construction)?;
            Some(vec![
                zone.name.clone(),
                name_of(id),
                part.name.clone(),
                construction.name.clone(),
                area(part.area_m2),
                number(partition_u_w_m2k(construction), 3),
            ])
        })
    });
    let mut html = String::new();
    let mut walls = walls.peekable();
    if walls.peek().is_some() {
        html += &sub_heading("report.between_zones");
        let header = [
            "table.zone",
            "field.other_zone",
            "field.name",
            "field.construction",
            "table.area",
            "table.u_value",
        ];
        html += &table_with_texts(4, &header, walls);
    }
    let air = project.zones.iter().flat_map(|zone| {
        zone.air_from
            .iter()
            .map(|air| vec![name_of(air.zone), zone.name.clone(), exact(air.flow_l_s)])
    });
    let mut air = air.peekable();
    if air.peek().is_some() {
        html += &sub_heading("section.air_from");
        html += &table_with_texts(2, &["report.from", "report.to", "report.flow"], air);
    }
    html
}

/// What the energy costs, and the prices it follows from.
fn costs(calculation: &Calculation) -> String {
    let (Some(prices), Some(costs)) = (&calculation.project.prices, &calculation.results.costs)
    else {
        return String::new();
    };
    let rows = cost_rows(costs).into_iter();
    let cost = table(
        &COST_COLUMNS,
        rows.map(|(name, values)| std::iter::once(name.into()).chain(values).collect()),
    );
    let cost = with_sum(&cost);
    let prices_of = |price: &Price| {
        vec![
            text::carrier(price.carrier).to_string(),
            exact(price.energy_kr_kwh),
            exact(price.power_kr_kw_month),
            exact(price.fixed_kr_year),
        ]
    };
    let mut rows: Vec<_> = prices.carriers.iter().map(prices_of).collect();
    if costs.sold_kr > 0.0 {
        let price = exact(prices.sold_electricity_kr_kwh);
        let sold = tr("table.sold_electricity").to_string();
        rows.push(vec![sold, price, String::new(), String::new()]);
    }
    let header = [
        "table.carrier",
        "field.energy_price",
        "field.power_price",
        "field.fixed_price",
    ];
    format!("<h2>{}</h2>{cost}", escape(&tr("section.costs"))) + &table(&header, rows)
}

/// The driest and the dampest hour. A dash when the weather file doesn't tell.
fn humidity_range(hours: &[ZoneHour]) -> String {
    let shares: Option<Vec<f64>> = hours.iter().map(|h| h.relative_humidity).collect();
    shares.map_or_else(
        || "–".to_owned(),
        |shares| {
            let driest = shares.iter().copied().fold(f64::INFINITY, f64::min);
            let dampest = shares.iter().copied().fold(0.0, f64::max);
            let percent = |share: f64| number(share * 100.0, 0);
            format!("{}–{} %", percent(driest), percent(dampest))
        },
    )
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
            let too_warm = hours.iter().filter(|h| h.operative_c > TOO_WARM_C).count();
            let is_cooled = project.cases_of(zone).any(|case| case.cool_to_c.is_some());
            vec![
                zone.name.clone(),
                format!("{} °C", number(min_c, 1)),
                format!("{} °C", number(max_c, 1)),
                format!("{} °C", number(peak_c, 1)),
                format!("{} h", number(unmet.heating as f64, 0)),
                if is_cooled {
                    format!("{} h", number(unmet.cooling as f64, 0))
                } else {
                    "–".to_owned()
                },
                format!("{} h", number(too_warm as f64, 0)),
                humidity_range(hours),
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
            "report.too_warm",
            "report.humidity",
        ],
        rows,
    );
    let zones = project.zones.iter().enumerate().map(|(index, zone)| {
        let figures = experience(&calculation.results, index).into_iter();
        std::iter::once(zone.name.clone())
            .chain(figures.map(|(_, value)| value))
            .collect()
    });
    let keys = experience(&calculation.results, 0)
        .into_iter()
        .map(|(key, _)| key);
    let header: Vec<&str> = std::iter::once("table.zone").chain(keys).collect();
    let experience = self::table(&header, zones.collect::<Vec<_>>());
    let paragraph = |key: &str| format!("<p>{}</p>", escape(&tr(key)));
    paragraph("report.unmet_hint") + &table + &paragraph("chart.experience_hint") + &experience
}

/// A fact that every report should have, so that it is seen when it is missing.
fn given(text: &str) -> String {
    if text.trim().is_empty() {
        return tr("report.not_given").to_string();
    }
    text.to_owned()
}

/// A page that any browser shows and prints. It holds everything it needs, in one file.
pub fn report(calculation: &Calculation, date: &str) -> String {
    let project = &calculation.project;
    let results = &calculation.results;
    let info = &project.info;
    let facts = table(
        &[],
        [
            ("field.property", given(&info.property)),
            ("field.project_number", info.number.clone()),
            ("field.company", given(&info.company)),
            ("field.engineer", given(&info.engineer)),
            ("report.date", date.to_owned()),
            ("field.climate", calculation.climate.name.clone()),
            (
                "report.climate_file",
                match &project.site.climate {
                    ClimateChoice::Library(_) => String::new(),
                    ClimateChoice::File(path) => {
                        path.rsplit(['/', '\\']).next().unwrap_or(path).to_owned()
                    }
                },
            ),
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
    let bought = bought_rows(results).into_iter().map(|(name, energy, _)| {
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
    let name = match info.name.trim() {
        "" => tr("problem.unnamed").to_string(),
        name => name.to_owned(),
    };
    let title = escape(&name);
    let heading = |key: &str| format!("<h2>{}</h2>", escape(&tr(key)));
    let sections = [
        format!(
            "<header><p>{}</p><h1>{}</h1></header>{facts}",
            escape(&tr("report.title")),
            breakable(&name)
        ),
        heading("report.summary") + &summary(calculation),
        heading("nav.rules") + &rules(calculation),
        heading("chart.bought") + &format!("<p>{}</p>", escape(&tr("chart.bought_hint"))) + &bought,
        costs(calculation),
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
            + &paragraph(&flows_hint(flow_unit(results)))
            + &format!("<h3>{}</h3>", escape(&tr("table.supplied")))
            + &flow_table(
                SUPPLIED,
                calculation,
                ("chart.total", &|b| total(SUPPLIED, b)),
            )
            + &format!("<h3>{}</h3>", escape(&tr("table.emitted")))
            + &flow_table(
                EMITTED,
                calculation,
                ("chart.total", &|b| total(EMITTED, b)),
            )
            + &format!("<h3>{}</h3>", escape(&tr("table.electricity")))
            + &flow_table(
                ELECTRICITY,
                calculation,
                ("table.bought_electricity", &bought_electricity),
            ),
        zones(calculation),
        heading("nav.losses") + &losses(project),
        heading("report.inputs") + &inputs(project),
        heading("report.envelope") + &envelope(project) + &measures(&calculation.entered),
        format!(
            "<footer><p>{}</p><p><strong>{}</strong> {}. {}</p></footer>",
            escape(&rust_i18n::t!(
                "report.made_with",
                version = env!("CARGO_PKG_VERSION"),
            )),
            escape(&tr("report.climate_source")),
            escape(&calculation.climate.source),
            DesignWinter::SOURCE,
        ),
    ];
    let body: String = sections
        .iter()
        .filter(|section| !section.is_empty())
        .map(|section| format!("<section>{section}</section>"))
        .collect();
    let foot = format!(
        "@page {{ @bottom-left {{ content: {}; }} }}",
        css_text(&name)
    );
    format!(
        "<!DOCTYPE html><html lang=\"sv\"><head><meta charset=\"utf-8\"><title>{title}</title><style>{STYLE}{foot}</style></head><body>{body}</body></html>"
    )
}

/// Every hour of the year, for Excel: semicolons and decimal commas.
pub fn hours(calculation: &Calculation) -> String {
    let project = &calculation.project;
    const KEYS: [&str; 13] = [
        "indoor",
        "operative",
        "heating",
        "cooling",
        "solar",
        "transmission",
        "ventilation",
        "infiltration",
        "airing",
        "to_zones",
        "hot_water",
        "humidity",
        "dissatisfied",
    ];
    let plain = |value: f64, decimals: usize| rounded(value, decimals).replace('.', ",");
    // Excel reads the file as UTF-8 only when it starts with a byte order mark.
    let mut text = String::from("\u{feff}");
    text += &["month", "day", "hour", "outdoor"]
        .map(|key| tr(&format!("export.{key}")).to_string())
        .join(";");
    for zone in &project.zones {
        for key in KEYS {
            let name = zone.name.replace([';', '\n', '"'], " ");
            // The name comes last: Excel would run one that begins with an equals sign.
            let _ = write!(text, ";{}: {name}", tr(&format!("export.{key}")));
        }
    }
    text.push_str("\r\n");
    let mut hour_of_year = 0;
    for (month, days) in MONTH_DAYS.iter().enumerate() {
        for hour in 0..days * 24 {
            let outdoor_c = calculation.climate.hours[hour_of_year].temperature_c;
            let _ = write!(
                text,
                "{};{};{};{}",
                month + 1,
                hour / 24 + 1,
                hour % 24,
                plain(outdoor_c, 1)
            );
            let results = &calculation.results;
            for (zone, dissatisfied) in results.simulation.zones.iter().zip(&results.dissatisfied) {
                let h = &zone[hour_of_year];
                for temperature_c in [h.indoor_c, h.operative_c] {
                    let _ = write!(text, ";{}", plain(temperature_c, 2));
                }
                for power_w in [
                    h.heat_need_w(),
                    h.cooling_need_w(),
                    h.solar_w,
                    h.transmission_w + h.window_transmission_w + h.ground_w,
                    h.ventilation_w - h.recovered_w,
                    h.infiltration_w,
                    h.airing_w,
                    h.to_zones_w,
                    h.hot_water_w,
                ] {
                    let _ = write!(text, ";{}", plain(power_w, 0));
                }
                // An empty cell when the weather file doesn't tell, or nobody is there.
                for share in [h.relative_humidity, dissatisfied[hour_of_year]] {
                    let percent = share.map(|share| plain(share * 100.0, 0));
                    let _ = write!(text, ";{}", percent.unwrap_or_default());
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
    use dygn_core::doubts::doubts;
    use dygn_core::library::example_house;
    use dygn_core::model::{
        Activity, AirFrom, Battery, Boost, Boreholes, ChillerRating, EnergyCarrier, FreeCooling,
        FreeCoolingSource, HeatSource, Humidifier, HumidifierHeat, Prices, SolarCells,
    };
    use dygn_core::results::calculate;
    use dygn_core::solar::Orientation;

    use super::*;
    use dygn_core::model::Measure;
    use dygn_core::resolve::resolved;

    fn calculated(project: &Project) -> Calculation {
        calculated_in(project, Climate::from_library("malmo").unwrap())
    }

    fn calculated_in(project: &Project, climate: Climate) -> Calculation {
        let entered = project.clone();
        let project = &resolved(project).unwrap();
        let results = calculate(project, &climate).unwrap();
        Calculation {
            project: project.clone(),
            rules: check(project, &climate, project.level),
            doubts: doubts(&entered, &results),
            entered,
            results,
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
    fn the_report_explains_foreign_weather_without_menu_instructions() {
        let mut calculation = calculated(&example_house());
        calculation.rules = Err(ComplianceError::ForeignClimate);
        let section = rules(&calculation);
        assert!(section.contains(tr("error.foreign_climate").as_ref()));
        assert!(!section.contains(tr("error.select_place").as_ref()));
    }

    #[test]
    fn the_report_says_yes_only_for_fossil_combustion() {
        let mut project = example_house();
        let answer = |burns: &str, limit: &str, verdict: &str| {
            let keys = ["rule.fossil_combustion", burns, limit, verdict];
            row(keys.map(|key| tr(key).to_string()), "td")
        };
        let allowed = answer("rule.no", "rule.no", "rule.met");
        assert!(rules(&calculated(&project)).contains(&allowed));
        project.plant.boiler.carrier = dygn_core::model::EnergyCarrier::FossilFuel;
        let forbidden = answer("rule.yes", "rule.no", "rule.not_met");
        // What isn't met is in bold.
        let not_met = tr("rule.not_met");
        let forbidden = forbidden.replace(not_met.as_ref(), &format!("<strong>{not_met}</strong>"));
        assert!(rules(&calculated(&project)).contains(&forbidden));
    }

    #[test]
    fn the_summary_tells_when_only_the_fossil_rule_is_broken() {
        let mut project = example_house();
        let not_met = format!("<strong>{}</strong>", tr("rule.not_met"));
        assert!(!summary(&calculated(&project)).contains(&not_met));
        project.plant.boiler.carrier = dygn_core::model::EnergyCarrier::FossilFuel;
        let summary = summary(&calculated(&project));
        assert_eq!(summary.matches(&not_met).count(), 1);
        let name = tr("rule.fossil_free");
        assert!(summary.contains(&format!("<td>{name}</td><td>{not_met}</td>")));
    }

    #[test]
    fn a_report_without_a_name_says_so() {
        let mut project = example_house();
        project.info.name = " ".to_owned();
        let page = report(&calculated(&project), "2026-12-29");
        assert!(page.contains(&format!("<h1>{}</h1>", tr("problem.unnamed"))));
    }

    #[test]
    fn the_report_says_first_that_nothing_was_judged() {
        let mut project = example_house();
        project.zones[0].floor_area_m2 = 49.0;
        let section = rules(&calculated(&project));
        assert!(section.contains("<strong>Kraven har inte bedömts.</strong> BFS 2026:9 gäller"));
    }

    #[test]
    fn an_office_without_cooling_still_shows_what_can_be_judged() {
        let mut project = example_house();
        project.zones[0].category = dygn_core::model::Category::Office;
        for window in &mut project.zones[0].windows {
            window.area_m2 *= 2.0;
        }
        let calculation = calculated(&project);
        let judged = calculation.rules.as_ref().unwrap();
        assert!(judged.energy_performance.is_err());
        let section = rules(&calculation);
        assert!(section.contains(tr("report.not_judged").as_ref()));
        // The reader of the report has no program to choose anything in.
        assert!(section.contains("kan inte bedömas utan komfortkyla"));
        assert!(!section.contains(tr("error.choose_cooling").as_ref()));
        assert_eq!(section.matches("<td>Uppfyllt</td>").count(), 3);
        assert!(!section.contains(tr("rule.weighting").as_ref()));
    }

    #[test]
    fn an_existing_building_is_compared_only_where_there_is_a_limit() {
        let mut project = example_house();
        project.level = Some(Level::Existing);
        let section = rules(&calculated(&project));
        assert_eq!(section.matches(tr("rule.no_limit").as_ref()).count(), 2);
        assert!(section.contains("tabell 6"));
    }

    #[test]
    fn the_report_holds_the_inputs_behind_the_figures() {
        let mut project = example_house();
        project.deductions.outdoor_air_share = 0.2;
        project.air_handling_units[0].recirculated_share = 0.15;
        project.zones[0].boost = Some(Boost {
            largest_share: 2.5,
            from_c: 23.0,
            to_c: 25.5,
        });
        project.plant.cooling = Some(CoolingSource::Chiller {
            cop: 3.0,
            rated: None,
        });
        project.zones[0].schedule = vec![dygn_core::model::ScheduleRule {
            operating_case: 2,
            first_day: 182,
            last_day: 212,
            weekdays: [true, false, true, false, false, false, false],
            from_hour: 8,
            to_hour: 17,
        }];
        let calculation = calculated(&project);
        let page = report(&calculation, "2026-12-28");
        for expected in [
            "En- och tvåbostadshus",
            "<td>FTX, roterande växlare</td><td>15</td>",
            "<td>250</td><td>23–25,5</td>",
            "Måndag, Onsdag",
            "1/7–31/7",
            "COP 4,5 vid 0/35 °C",
            "Kylmaskin, köldfaktor 3</",
            "Uteluft 20 %, varmvatten 0 %. Motivering saknas.",
        ] {
            assert!(page.contains(expected), "{expected}");
        }
        assert!(!page.contains("NaN"));
        assert!(!page.contains("%{"), "a text wasn't filled in");
    }

    #[test]
    fn long_names_can_be_broken_and_no_name_can_leave_the_style_sheet() {
        assert_eq!(
            breakable(&"å".repeat(30)),
            format!("{}<wbr>{}", "å".repeat(25), "å".repeat(5))
        );
        assert_eq!(breakable("Rör & Luft"), "Rör &amp; Luft");
        assert_eq!(css_text("A\"</style>"), "\"A\\22 \\3c \\2f style\\3e \"");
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
        assert!(lines[0].starts_with("\u{feff}Månad;Dag;Timme (normaltid);Ute, °C;Luft inne"));
        assert!(lines[1].starts_with("1;1;0;"));
        assert!(lines[8760].starts_with("12;31;23;"));
    }

    #[test]
    fn the_report_shows_what_dries_and_humidifies_the_air() {
        let mut project = example_house();
        project.operating_cases[0].moisture_g_h_m2 = 2.5;
        let plain = report(&calculated(&project), "");
        assert!(plain.contains("Fukt, g/h per m²") && plain.contains("2,5"));
        assert!(plain.contains("Relativ fuktighet"));
        assert!(!plain.contains("Kondens i kylbatteri"));
        let assumption = "BFS 2026:9 nämner inte befuktning.";
        assert!(!plain.contains(assumption));

        project.plant.cooling = Some(CoolingSource::Chiller {
            cop: 3.0,
            rated: None,
        });
        project.operating_cases[0].cool_to_c = Some(24.0);
        project.zones[0].cooler_surface_c = Some(13.0);
        project.zones[0].humidifier = Some(Humidifier {
            lowest_relative_humidity: 0.35,
            heat: HumidifierHeat::Electricity,
        });
        let unit = &mut project.air_handling_units[0];
        unit.cool_supply_to_c = Some(17.0);
        unit.coil_surface_c = Some(9.5);
        unit.moisture_recovery = 0.65;
        let html = report(&calculated(&project), "");
        for text in [
            "Kondens i rumskyla",
            "Yttemperatur 13 °C",
            "Kondens i kylbatteri",
            "Yttemperatur 9,5 °C",
            "Lägst 35 %. El (ångbefuktare)",
            assumption,
            "Fuktverkningsgrad",
            "65 %",
            "Förångning i befuktare",
            "El till befuktare",
            "Kondensation i kylan",
        ] {
            assert!(html.contains(text), "{text}");
        }
    }

    #[test]
    fn the_report_shows_every_installation() {
        let mut project = example_house();
        let plant = &mut project.plant;
        let mut second = plant.heat_pumps[0].clone();
        second.source = HeatSource::OutdoorAir;
        plant.heat_pumps.push(second);
        plant.boreholes = Some(Boreholes {
            rows: 2,
            per_row: 3,
            spacing_m: 15.0,
            depth_m: 180.0,
            undisturbed_c: 7.5,
            conductivity_w_mk: 3.4,
            resistance_mk_w: 0.09,
            years_in_use: 12,
        });
        plant.cooling = Some(CoolingSource::Chiller {
            cop: 3.2,
            rated: Some(ChillerRating {
                outdoor_c: 35.0,
                water_c: 7.0,
            }),
        });
        plant.free_cooling = Some(FreeCooling {
            source: FreeCoolingSource::Boreholes,
            max_power_w: 4000.0,
            warmest_source_c: 13.0,
            cop: 25.0,
        });
        let cells = |azimuth_deg| SolarCells {
            peak_power_w: 3000.0,
            orientation: Orientation {
                azimuth_deg,
                tilt_deg: 27.0,
            },
            performance_ratio: 0.8,
        };
        plant.solar_cells = vec![cells(95.0), cells(265.0)];
        plant.battery = Some(Battery {
            capacity_wh: 9500.0,
            max_power_w: 4000.0,
            efficiency: 0.88,
        });
        let html = report(&calculated(&project), "");
        for text in [
            "Berg eller mark. Värme och varmvatten.",
            "Uteluft. Värme och varmvatten.",
            "2 × 3 hål, 180 m djupa, 15 m isär. Mark 7,5 °C, 3,4 W/mK, borrhålsmotstånd 0,09 mK/W. Beräkningsår 12.",
            "Kylmaskin, köldfaktor 3,2 vid 35 °C ute och köldvatten 7 °C.",
            "Borrhål, högst 4 kW, när källan är kallare än 13 °C. Köldfaktor 25.",
            "3 kW mot öster (95°), lutning 27°",
            "3 kW mot väster (265°), lutning 27°",
            "9,5 kWh, 4 kW, verkningsgrad 88 %",
            "Såld solel",
        ] {
            assert!(html.contains(text), "{text}");
        }
    }

    /// A project where every kind of input is in use.
    fn with_everything() -> Project {
        let mut project = example_house();
        project.details.push(dygn_core::library::detail());
        project.details[0].deductions = vec![dygn_core::model::Deduction {
            name: "Karm".to_owned(),
            value: 1.1,
            size: 0.1,
        }];
        let screen = |depth_m| {
            Some(SideScreen {
                depth_m,
                distance_m: 0.1,
            })
        };
        project.shades = vec![Shade {
            id: 1,
            name: "Balkong".to_owned(),
            opening_width_m: 1.5,
            opening_height_m: 1.3,
            overhang: Some(dygn_core::model::Overhang {
                depth_m: 1.4,
                distance_m: 0.2,
                past_sides_m: 0.6,
            }),
            left: screen(1.1),
            right: screen(0.7),
            obstacles: vec![dygn_core::model::Obstacle {
                name: "Grannhus".to_owned(),
                from_deg: 170.0,
                to_deg: 200.0,
                height_deg: 25.0,
            }],
        }];
        let case = &mut project.operating_cases[0];
        case.cool_to_c = Some(26.0);
        case.moisture_g_h_m2 = 2.0;
        case.activity = Some(Activity {
            activity_met: 1.2,
            lightest_clo: 0.5,
            warmest_clo: 1.0,
            air_speed_m_s: 0.1,
        });
        let unit = &mut project.air_handling_units[0];
        unit.recirculated_share = 0.1;
        unit.heat_recovery = Some(0.8);
        unit.moisture_recovery = 0.6;
        unit.heat_supply_to_c = Some(18.0);
        unit.cool_supply_to_c = Some(20.0);
        unit.coil_surface_c = Some(9.0);
        project.window_types[0].shading = Some(Shading {
            transmitted_share: 0.2,
            above_irradiance_w_m2: 250.0,
            above_indoor_c: 23.0,
        });

        let zone = &mut project.zones[0];
        let construction = zone.parts[0].construction;
        for part in &mut zone.parts {
            part.construction = construction;
        }
        let mut constructions = project.constructions.iter_mut();
        let heated = constructions.find(|c| c.id == construction).unwrap();
        for layer in &mut heated.layers {
            layer.heated_w_m2 = Some(20.0);
        }
        zone.boost = Some(Boost {
            largest_share: 2.0,
            from_c: 23.0,
            to_c: 25.0,
        });
        zone.max_heating_w = Some(5000.0);
        zone.max_cooling_w = Some(3000.0);
        zone.cooler_surface_c = Some(12.0);
        zone.humidifier = Some(Humidifier {
            lowest_relative_humidity: 0.3,
            heat: HumidifierHeat::Electricity,
        });
        zone.schedule = vec![dygn_core::model::ScheduleRule {
            operating_case: 1,
            first_day: 10,
            last_day: 20,
            weekdays: [true, false, true, false, false, false, false],
            from_hour: 8,
            to_hour: 17,
        }];
        zone.windows[0].horizon_deg = 15.0;
        zone.windows[0].shade = Some(1);
        let part = |exposure| Part {
            name: "Yta".to_owned(),
            construction,
            area_m2: 7.0,
            exposure,
            height_m: 1.0,
        };
        zone.parts.extend([
            part(Exposure::Unheated { reduction: 0.7 }),
            part(Exposure::Internal),
            part(Exposure::Zone { id: 2 }),
        ]);
        let mut from_detail = zone.thermal_bridges[0].clone();
        from_detail.detail = Some(1);
        let mut other = zone.clone();
        zone.thermal_bridges.push(from_detail);
        other.id = 2;
        other.parts.truncate(1);
        zone.air_from = vec![AirFrom {
            zone: 2,
            flow_l_s: 25.0,
        }];
        project.zones.push(other);

        let orientation = Orientation {
            azimuth_deg: 190.0,
            tilt_deg: 35.0,
        };
        let plant = &mut project.plant;
        let mut exhaust = plant.heat_pumps[0].clone();
        exhaust.source = HeatSource::ExhaustAir { coldest_c: 5.0 };
        plant.heat_pumps.push(exhaust);
        plant.cooling = Some(CoolingSource::Chiller {
            cop: 3.0,
            rated: Some(ChillerRating {
                outdoor_c: 35.0,
                water_c: 7.0,
            }),
        });
        plant.free_cooling = Some(FreeCooling {
            source: FreeCoolingSource::OutdoorAir,
            max_power_w: 4000.0,
            warmest_source_c: 13.0,
            cop: 25.0,
        });
        plant.solar_collector = Some(dygn_core::model::SolarCollector {
            area_m2: 6.0,
            orientation,
            zero_loss_efficiency: 0.78,
            loss_w_m2k: 3.9,
            tank_l: 500.0,
        });
        plant.solar_cells = vec![SolarCells {
            peak_power_w: 3000.0,
            orientation,
            performance_ratio: 0.8,
        }];
        plant.battery = Some(Battery {
            capacity_wh: 9500.0,
            max_power_w: 4000.0,
            efficiency: 0.88,
        });
        project
    }

    /// Calls `visit` with the project after each of its values has been changed a little.
    fn after_each_change(
        whole: &serde_json::Value,
        path: &mut Vec<String>,
        visit: &mut impl FnMut(&[String], &serde_json::Value),
    ) {
        use serde_json::{Value, json};

        let pointer = |path: &[String]| {
            let steps: String = path.iter().map(|step| format!("/{step}")).collect();
            steps
        };
        let steps: Vec<String> = match whole.pointer(&pointer(path)).unwrap() {
            Value::Object(fields) => fields.keys().cloned().collect(),
            Value::Array(items) => (0..items.len()).map(|index| index.to_string()).collect(),
            value => {
                let other = match value {
                    Value::Number(n) if n.is_f64() => {
                        let number = n.as_f64().unwrap();
                        json!(if number == 0.0 { 0.01 } else { number * 0.99 })
                    }
                    Value::Number(n) => json!(n.as_u64().unwrap() + 1),
                    Value::Bool(is_set) => json!(!is_set),
                    // Names are found by another test, and the rest are choices or left out.
                    Value::String(_) | Value::Null => return,
                    Value::Object(_) | Value::Array(_) => unreachable!(),
                };
                let mut changed = whole.clone();
                *changed.pointer_mut(&pointer(path)).unwrap() = other;
                return visit(path, &changed);
            }
        };
        for step in steps {
            path.push(step);
            after_each_change(whole, path, visit);
            path.pop();
        }
    }

    #[test]
    fn a_change_of_any_input_shows_in_the_report() {
        let shown = |project: &Project| inputs(project) + &envelope(project);
        let check = |project: &Project, sections: &[&str]| {
            let before = shown(project);
            let zone = &project.zones[0];
            let shared_wall = format!("zones/0/parts/{}/height_m", zone.parts.len() - 1);
            let bridges = zone.thermal_bridges.len();
            let from_detail = format!("zones/0/thermal_bridges/{}/psi_w_mk", bridges - 1);
            let whole = serde_json::to_value(project).unwrap();
            let mut changes = 0;
            for section in sections {
                let mut path = vec![(*section).to_owned()];
                after_each_change(&whole, &mut path, &mut |path, changed| {
                    let at = path.join("/");
                    let last = path.last().unwrap();
                    // References to other lists, and what stands in the place of a calculated value.
                    let is_reference = [
                        "id",
                        "construction",
                        "window_type",
                        "shade",
                        "zone",
                        "detail",
                    ]
                    .contains(&last.as_str());
                    let is_calculated = at == from_detail;
                    // The wind doesn't reach a wall between zones.
                    let is_inside = at == shared_wall;
                    if is_reference || is_calculated || is_inside {
                        return;
                    }
                    let changed: Project = serde_json::from_value(changed.clone()).unwrap();
                    assert!(shown(&changed) != before, "{at}");
                    changes += 1;
                });
            }
            changes
        };
        let mut project = with_everything();
        let sections = [
            "site",
            "constructions",
            "window_types",
            "shades",
            "operating_cases",
            "air_handling_units",
            "zones",
            "plant",
        ];
        // Only what is in use is printed.
        let zone = &project.zones[0];
        let (construction, window_type) = (zone.parts[0].construction, zone.windows[0].window_type);
        project.constructions.retain(|c| c.id == construction);
        project.window_types.retain(|w| w.id == window_type);
        project.operating_cases.truncate(1);
        project.air_handling_units.truncate(1);
        assert!(check(&project, &sections) > 200);
        project.plant.boreholes = Some(Boreholes {
            rows: 2,
            per_row: 3,
            spacing_m: 15.0,
            depth_m: 180.0,
            undisturbed_c: 7.5,
            conductivity_w_mk: 3.4,
            resistance_mk_w: 0.09,
            years_in_use: 12,
        });
        project
            .plant
            .heat_pumps
            .retain(|pump| pump.source == HeatSource::OutdoorAir);
        check(&project, &["plant"]);
    }

    #[test]
    fn a_detail_tells_how_it_was_measured_and_what_it_leaves_to_the_user() {
        let mut project = with_everything();
        let html = envelope(&project);
        assert!(html.contains("<td>Totala invändiga mått</td>"));
        assert!(html.contains("Karm: 1,1 × 0,1") && html.contains("<td>−0,110 W/mK</td>"));
        project.details[0].deductions[0].value = -1.1;
        assert!(envelope(&project).contains("<td>0,110 W/mK</td>"));
        project.details[0].passes_partitions = false;
        assert!(envelope(&project).contains("<td>Invändiga mått per rum</td>"));
    }

    #[test]
    fn the_report_shows_what_shades_the_windows() {
        let mut project = with_everything();
        let html = inputs(&project) + &envelope(&project);
        for text in [
            "horisontvinkel 15°, skuggas av Balkong</td>",
            "<td>1,5 × 1,3</td><td>1,4/0,2/0,6</td><td>1,1/0,1</td><td>0,7/0,1</td>",
            "<h3>Hinder i omgivningen</h3>",
            "Grannhus</td>",
        ] {
            assert!(html.contains(text), "{text}");
        }
        project.shades[0].name = " ".to_owned();
        assert!(envelope(&project).contains("skuggas av Utan namn</td>"));
        assert!(inputs(&project).contains("<td>Utan namn</td><td>1,5 × 1,3</td>"));
        // The size of the opening isn't used then.
        let shade = &mut project.shades[0];
        (shade.overhang, shade.left, shade.right) = (None, None, None);
        assert!(!inputs(&project).contains("1,5 × 1,3"));
        // Nor does something empty shade anything.
        project.shades[0].obstacles.clear();
        assert!(!envelope(&project).contains("skuggas av"));
        project.shades = with_everything().shades;
        for zone in &mut project.zones {
            zone.windows[0].shade = None;
        }
        assert!(!inputs(&project).contains("Balkong"), "not in use");
    }

    #[test]
    fn the_report_shows_the_heated_layers_in_use() {
        let mut project = example_house();
        let heading = "<th>Golvvärme, W/m²</th>";
        assert!(!report(&calculated(&project), "").contains(heading));
        let id = project.zones[0].parts[0].construction;
        let mut constructions = project.constructions.iter_mut();
        let construction = constructions.find(|c| c.id == id).unwrap();
        construction.layers[0].heated_w_m2 = Some(47.0);
        project.zones[0].max_heating_w = Some(0.0);
        let html = report(&calculated(&project), "");
        assert!(html.contains(heading) && html.contains("<td>47</td>"));
    }

    #[test]
    fn the_report_shows_how_areas_were_measured() {
        let mut project = example_house();
        assert!(!report(&calculated(&project), "").contains("<h3>Mått</h3>"));
        let zone = &mut project.zones[0];
        zone.windows[0].sits_in = Some(0);
        zone.windows[0].area_m2 = 14.0;
        zone.measures.push(Measure {
            of: Measured::Part(0),
            count: 2.0,
            width_m: 8.5,
            height_m: 2.6,
        });
        let (wall, window) = (zone.parts[0].name.clone(), zone.windows[0].name.clone());
        let html = report(&calculated(&project), "");
        let (parts, measures) = html.split_once("<h3>Mått</h3>").unwrap();
        // 44.2 m² less 14 m².
        assert!(parts.contains("<td>30,20</td>"));
        for text in [
            format!("<td>{wall}</td><td>2 × 8,5 m × 2,6 m</td><td>44,20 m²</td>"),
            format!("<td>{wall}</td><td>Avdrag för {window}</td><td>−14,00 m²</td>"),
        ] {
            assert!(measures.contains(&text), "{text}");
        }
    }

    #[test]
    fn the_report_draws_the_details_in_use() {
        let mut project = example_house();
        project.details.push(dygn_core::library::detail());
        let name = project.details[0].name.clone();
        assert!(!report(&calculated(&project), "").contains(&name), "unused");
        project.zones[0].thermal_bridges[0].detail = Some(1);
        let calculation = calculated(&project);
        let html = report(&calculation, "");
        let psi_w_mk = outcome(&project.details[0]).unwrap().value_w_k;
        let shown = number(psi_w_mk, 3);
        // In the table of bridges, and below the drawing.
        assert!(html.contains(&format!("<td>{shown}</td>")), "{shown}");
        assert!(html.contains(&format!("<td>{shown} W/mK</td>")));
        assert!(html.contains("class=\"drawing\"") && html.contains(&name));
        assert!(html.contains("<td>Mineralull 36</td><td>0,036</td><td>100</td><td>200</td>"));
    }

    /// What a column with hourly values holds for the first hour.
    fn first_hour(text: &str, key: &str) -> String {
        let name = tr(&format!("export.{key}"));
        let mut lines = text.lines();
        let mut header = lines.next().unwrap().split(';');
        let column = header.position(|cell| cell.starts_with(&*name)).unwrap();
        lines.next().unwrap().split(';').nth(column).unwrap().into()
    }

    #[test]
    fn humidity_that_the_weather_file_does_not_tell_is_left_empty() {
        let project = example_house();
        let mut climate = Climate::from_library("malmo").unwrap();
        for hour in &mut climate.hours {
            hour.relative_humidity = None;
        }
        let with = hours(&calculated(&project));
        let without = hours(&calculated_in(&project, climate));
        assert_eq!(first_hour(&without, "humidity"), "");
        assert_ne!(first_hour(&with, "humidity"), "");
    }

    #[test]
    fn dissatisfied_people_are_exported_when_they_are_judged() {
        let mut project = example_house();
        let without = calculated(&project);
        assert_eq!(first_hour(&hours(&without), "dissatisfied"), "");
        project.operating_cases[0].activity = Some(Activity {
            activity_met: 1.2,
            lightest_clo: 0.5,
            warmest_clo: 1.0,
            air_speed_m_s: 0.1,
        });
        let with = calculated(&project);
        let share = with.results.dissatisfied[0][0].unwrap();
        assert_eq!(
            first_hour(&hours(&with), "dissatisfied"),
            number(share * 100.0, 0)
        );
        let above = with.results.hours_dissatisfied(0, 0.1).unwrap();
        let cell = format!("<td>{} h</td>", number(above as f64, 0));
        let html = report(&with, "");
        assert!(html.contains(&cell));
        let assumed = "<td>1,2 met</td><td>0,5–1 clo</td><td>0,1 m/s</td>";
        assert!(html.contains(assumed) && !report(&without, "").contains("clo</td>"));
    }

    #[test]
    fn the_report_tells_the_cost_when_there_are_prices() {
        let mut project = example_house();
        let title = format!("<h2>{}</h2>", tr("section.costs"));
        assert!(!report(&calculated(&project), "").contains(&title));
        project.prices = Some(Prices {
            carriers: Vec::new(),
            sold_electricity_kr_kwh: 0.0,
        });
        let open = report(&calculated(&project), "");
        assert!(open.contains(&title) && open.contains(&*tr("table.no_price")));
        project.prices = Some(Prices {
            carriers: vec![Price {
                carrier: EnergyCarrier::Electricity,
                energy_kr_kwh: 1.5,
                power_kr_kw_month: 40.0,
                fixed_kr_year: 2500.0,
            }],
            sold_electricity_kr_kwh: 0.0,
        });
        let calculation = calculated(&project);
        let costs = calculation.results.costs.as_ref().unwrap();
        let total = format!("<td>{} kr</td>", number(costs.total_kr().unwrap(), 0));
        let html = report(&calculation, "");
        assert!(html.contains(&total) && !html.contains(&*tr("table.no_price")));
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
        assert!(bridges.contains("<td>0,12</td>"), "perimeter bridge Ψ");
    }

    #[test]
    fn the_report_shows_what_zones_share_apart_from_the_envelope() {
        let mut project = example_house();
        assert_eq!(between_zones(&project), "");
        let mut other = project.zones[0].clone();
        other.id = 2;
        other.name = "Granne".to_owned();
        other.air_from = vec![AirFrom {
            zone: 1,
            flow_l_s: 25.0,
        }];
        let wall = &mut project.zones[0].parts[0];
        wall.name = "Skiljevägg".to_owned();
        wall.exposure = Exposure::Zone { id: 2 };
        project.zones.push(other);
        let (own, shared) = envelope(&project).split_once("<h3>").map_or_else(
            || (String::new(), String::new()),
            |(own, shared)| (own.to_owned(), shared.to_owned()),
        );
        assert!(!own.contains("Skiljevägg"), "{own}");
        assert!(
            shared.contains("<td>Granne</td><td>Skiljevägg</td>"),
            "{shared}"
        );
        assert!(shared.contains("<td>25</td>"), "{shared}");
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
        limits.energy_performance = Ok(Requirement {
            value: 82.81,
            limit: Some(82.8),
        });
        limits.mean_u = Requirement {
            value: 0.4004,
            limit: Some(0.4),
        };
        limits.electric_power = Requirement {
            value: 27.21,
            limit: Some(27.2),
        };
        let html = rules(&calculation);
        assert!(html.contains("82,81 kWh/m²"));
        assert!(html.contains("0,4004 W/m²K"));
        assert!(html.contains("27,21 W/m²"));
        assert_eq!(html.matches(tr("rule.not_met").as_ref()).count(), 3);
    }
}
