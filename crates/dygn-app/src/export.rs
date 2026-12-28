//! The report and the hourly values, as files for other people and programs.

use std::fmt::Write as _;

use dygn_core::climate::DesignWinter;
use dygn_core::compliance::{Envelope, Level, Requirement, weighting_factor};
use dygn_core::model::{ClimateChoice, CoolingSource, Exposure, Project};
use dygn_core::results::{Balance, MONTH_DAYS};
use rust_i18n::t;

use crate::charts::axis;
use crate::figures::TOO_WARM_C;
use crate::flows::{ELECTRICITY, EMITTED, Flow, SUPPLIED, total};
use crate::format::{comparison, day, number};
use crate::pages::weekdays;
use crate::results::{
    SMALLEST_SHOWN_KWH, TYPICAL_USE, flow_unit, flows_hint, typical_cells, typical_use_hint,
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

fn flow_table(flows: &[Flow], calculation: &Calculation, has_total: bool) -> String {
    let results = &calculation.results;
    let unit = flow_unit(results);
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
                .chain(periods().map(|b| unit.show((flow.value)(b))))
                .collect()
        })
        .collect();
    if has_total {
        rows.push(
            std::iter::once(tr("chart.total").to_string())
                .chain(periods().map(|b| unit.show(total(flows, b))))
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

fn paragraph(text: &str) -> String {
    format!("<p>{}</p>", escape(text))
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
        html += &carriers;
    }
    html += &sub_heading("report.typical_use");
    html += &paragraph(&typical_use_hint());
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
            air = number(deductions.outdoor_air_share * 100.0, 0),
            water = number(deductions.hot_water_share * 100.0, 0),
            reason = reason
        ));
    }
    html
}

fn sub_heading(key: &str) -> String {
    format!("<h3>{}</h3>", escape(&tr(key)))
}

/// Everything the figures rest on that isn't in the table of surfaces. The rules ask for it:
/// BFS 2026:9, chapter 1, sections 20 and 23.
fn inputs(project: &Project) -> String {
    let percent = |share: f64| number(share * 100.0, 0);
    let degrees = |value: Option<f64>| value.map_or_else(|| "–".to_owned(), |c| number(c, 1));
    let kilowatts = |watts: Option<f64>| {
        watts.map_or_else(|| "–".to_owned(), |watts| number(watts / 1000.0, 1))
    };
    let case_name = |id| {
        let case = project.operating_case(id);
        case.map_or_else(String::new, |case| case.name.clone())
    };
    let mut html = sub_heading("report.inputs_zones");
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
                format!("{} m²", number(zone.floor_area_m2, 1)),
                format!("{} m³", number(zone.air_volume_m3, 0)),
                zone.storeys.to_string(),
                format!(
                    "{}/{}",
                    number(zone.supply_air_l_s, 0),
                    number(zone.exhaust_air_l_s, 0)
                ),
                unit.map_or_else(|| "–".to_owned(), |unit| unit.name.clone()),
                format!(
                    "{}/{}",
                    kilowatts(zone.max_heating_w),
                    kilowatts(zone.max_cooling_w)
                ),
                case_name(zone.operating_case),
            ]
        }),
    );

    let is_used = |id| {
        let mut zones = project.zones.iter();
        zones.any(|zone| {
            zone.operating_case == id || zone.schedule.iter().any(|rule| rule.operating_case == id)
        })
    };
    html += &sub_heading("report.cases");
    html += &table(
        &[
            "field.operating_case",
            "report.setpoints",
            "report.airing",
            "report.air_share",
            "report.loads",
            "report.hot_water",
        ],
        project
            .operating_cases
            .iter()
            .filter(|case| is_used(case.id))
            .map(|case| {
                vec![
                    case.name.clone(),
                    format!("{}/{}", number(case.heat_to_c, 1), degrees(case.cool_to_c)),
                    degrees(case.air_out_above_c),
                    percent(case.ventilation_share),
                    format!(
                        "{}/{}/{}",
                        number(case.people_w_m2, 2),
                        number(case.activity_electricity_w_m2, 2),
                        number(case.building_electricity_w_m2, 2)
                    ),
                    number(case.hot_water_w_m2, 2),
                ]
            }),
    );
    let times = project.zones.iter().flat_map(|zone| {
        zone.schedule.iter().map(|rule| {
            vec![
                zone.name.clone(),
                case_name(rule.operating_case),
                format!("{}–{}", day(rule.first_day), day(rule.last_day)),
                weekdays(rule.weekdays),
                format!("{}–{}", rule.from_hour, rule.to_hour),
            ]
        })
    });
    let mut times = times.peekable();
    if times.peek().is_some() {
        html += &sub_heading("report.schedule");
        html += &table_with_texts(
            5,
            &[
                "table.zone",
                "field.operating_case",
                "report.days",
                "field.weekdays",
                "report.hours",
            ],
            times,
        );
    }

    let units = project.air_handling_units.iter().filter(|unit| {
        let mut zones = project.zones.iter();
        zones.any(|zone| zone.air_handling_unit == Some(unit.id))
    });
    let mut units = units.peekable();
    if units.peek().is_some() {
        html += &sub_heading("report.units");
        html += &table(
            &[
                "report.unit",
                "report.recovery",
                "report.coldest",
                "report.supply_target",
                "report.fans",
            ],
            units.map(|unit| {
                let recovery = unit.heat_recovery;
                vec![
                    unit.name.clone(),
                    recovery.map_or_else(|| "–".to_owned(), percent),
                    degrees(recovery.map(|_| unit.coldest_exhaust_c)),
                    format!(
                        "{}/{}",
                        degrees(unit.heat_supply_to_c),
                        degrees(unit.cool_supply_to_c)
                    ),
                    format!(
                        "{}/{}",
                        number(unit.supply_fan_kw_per_m3_s, 2),
                        number(unit.exhaust_fan_kw_per_m3_s, 2)
                    ),
                ]
            }),
        );
    }
    html += &sub_heading("report.systems");
    html += &systems(project);

    let used = |id| {
        let mut zones = project.zones.iter();
        zones.any(|zone| zone.windows.iter().any(|window| window.window_type == id))
    };
    html += &sub_heading("report.windows");
    html += &table(
        &[
            "field.window_type",
            "table.u_value",
            "report.solar_factor",
            "report.glazed",
            "report.shading",
        ],
        project
            .window_types
            .iter()
            .filter(|window| used(window.id))
            .map(|window| {
                let shading = window.shading.map(|shading| shading.transmitted_share);
                vec![
                    window.name.clone(),
                    number(window.u_w_m2k, 2),
                    percent(window.solar_factor),
                    percent(window.glazed_share),
                    shading.map_or_else(|| "–".to_owned(), percent),
                ]
            }),
    );
    html
}

fn systems(project: &Project) -> String {
    let plant = &project.plant;
    let mut rows = Vec::new();
    let mut add = |key: &str, value: String| rows.push(vec![tr(key).to_string(), value]);
    if let Some(pump) = &plant.heat_pump {
        let rated = t!(
            "report.rated",
            heat = number(pump.rated_heat_w / 1000.0, 1),
            cop = number(pump.rated_cop, 2),
            source = number(pump.rated_source_c, 0),
            supply = number(pump.rated_supply_c, 0)
        );
        let source = text::heat_source(pump.source);
        let use_ = tr(if pump.makes_hot_water {
            "choice.heating_and_water"
        } else {
            "choice.heating_only"
        });
        add("report.heat_pump", format!("{source}. {use_}. {rated}"));
    }
    let boiler = t!(
        "report.boiler",
        carrier = text::carrier(plant.boiler.carrier),
        efficiency = number(plant.boiler.efficiency * 100.0, 0)
    );
    add("report.boiler_name", boiler.into_owned());
    let supply = t!(
        "report.supply_curve",
        coldest = number(plant.supply_c_coldest, 0),
        warmest = number(plant.supply_c_warmest, 0)
    );
    add("report.supply_water", supply.into_owned());
    add(
        "report.auxiliary",
        format!("{} W", number(plant.auxiliary_electricity_w, 0)),
    );
    add(
        "report.hot_water_c",
        format!("{} °C", number(plant.hot_water_c, 0)),
    );
    let circulation = t!(
        "report.circulation",
        loss = number(plant.circulation_loss_w, 0),
        useful = number(plant.circulation_loss_useful_share * 100.0, 0)
    );
    add("field.circulation_loss", circulation.into_owned());
    match plant.cooling {
        Some(CoolingSource::Chiller { cop }) => add(
            "field.cooling",
            t!("report.chiller", cop = number(cop, 1)).into_owned(),
        ),
        Some(CoolingSource::DistrictCooling) => {
            add("field.cooling", tr("choice.district_cooling").to_string());
        }
        None => {}
    }
    if let Some(collector) = plant.solar_collector {
        let text = t!(
            "report.collector",
            area = number(collector.area_m2, 1),
            efficiency = number(collector.zero_loss_efficiency * 100.0, 0),
            tank = number(collector.tank_l, 0)
        );
        add("section.solar_collector", text.into_owned());
    }
    if let Some(cells) = plant.solar_cells {
        let text = t!(
            "report.cells",
            power = number(cells.peak_power_w / 1000.0, 1),
            ratio = number(cells.performance_ratio * 100.0, 0)
        );
        add("section.solar_cells", text.into_owned());
    }
    let site = &project.site;
    let text = t!(
        "report.site_values",
        wind = number(site.wind_share * 100.0, 0),
        ground = number(site.ground_reflectance * 100.0, 0),
        conductivity = number(site.ground_conductivity_w_mk, 1)
    );
    add("report.site", text.into_owned());
    table(&[], rows)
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
                construction
                    .filter(|_| matches!(part.exposure, Exposure::Outdoor(_)))
                    .map_or_else(|| "–".to_owned(), |c| number(c.leakage_50pa_l_sm2, 2)),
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
                kind.map_or_else(String::new, |k| number(k.leakage_50pa_l_sm2, 2)),
            ]
        });
        parts.chain(windows).collect::<Vec<_>>()
    });
    let mut html = table_with_texts(
        3,
        &[
            "table.zone",
            "field.name",
            "field.construction",
            "table.area",
            "table.u_value",
            "report.leakage",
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
        html += &sub_heading("section.thermal_bridges");
        html += &table_with_texts(
            2,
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
            let too_warm = hours.iter().filter(|h| h.operative_c > TOO_WARM_C).count();
            let is_cooled = std::iter::once(zone.operating_case)
                .chain(zone.schedule.iter().map(|rule| rule.operating_case))
                .filter_map(|id| project.operating_case(id))
                .any(|case| case.cool_to_c.is_some());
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
            "<header><p>{}</p><h1>{}</h1></header>{facts}",
            escape(&tr("report.title")),
            breakable(&info.name)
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
            + &paragraph(&flows_hint(flow_unit(results)))
            + &format!("<h3>{}</h3>", escape(&tr("table.supplied")))
            + &flow_table(SUPPLIED, calculation, true)
            + &format!("<h3>{}</h3>", escape(&tr("table.emitted")))
            + &flow_table(EMITTED, calculation, true)
            + &format!("<h3>{}</h3>", escape(&tr("table.electricity")))
            + &flow_table(ELECTRICITY, calculation, false),
        heading("report.inputs") + &inputs(project),
        heading("report.envelope") + &envelope(project),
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
        .map(|section| format!("<section>{section}</section>"))
        .collect();
    let foot = format!(
        "@page {{ @bottom-left {{ content: {}; }} }}",
        css_text(&info.name)
    );
    format!(
        "<!DOCTYPE html><html lang=\"sv\"><head><meta charset=\"utf-8\"><title>{title}</title><style>{STYLE}{foot}</style></head><body>{body}</body></html>"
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
    use dygn_core::doubts::doubts;
    use dygn_core::library::example_house;
    use dygn_core::results::calculate;

    use super::*;

    fn calculated(project: &Project) -> Calculation {
        let climate = Climate::from_library("malmo").unwrap();
        let results = calculate(project, &climate).unwrap();
        Calculation {
            project: project.clone(),
            rules: check(project, &climate, project.level),
            doubts: doubts(project, &results),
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
        assert!(rules(&calculated(&project)).contains(&forbidden));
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
        assert!(section.contains("Välj kylkälla"));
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
        project.plant.cooling = Some(CoolingSource::Chiller { cop: 3.0 });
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
            "FTX, roterande växlare",
            "Måndag, Onsdag",
            "1/7–31/7",
            "COP 4,50 vid 0/35 °C",
            "Kylmaskin, köldfaktor 3,0",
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
