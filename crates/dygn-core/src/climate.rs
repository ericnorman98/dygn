//! Typical-year climate: the built-in Swedish library and EnergyPlus weather files (EPW).

use thiserror::Error;

use crate::HOURS_PER_YEAR;
use crate::validate;

/// Boverket and SMHI's open DVUT data, matched by town name, independent of the typical year.
/// https://www.boverket.se/sv/om-boverket/oppna-data/dvut-1991-2020/
const DVUT: &str = include_str!("../data/dvut.csv");
const DESIGN_DAYS: usize = 30;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weather {
    pub temperature_c: f64,
    pub wind_speed_m_s: f64,
    /// Where the wind comes from, clockwise from north.
    pub wind_direction_deg: f64,
    pub global_horizontal_w_m2: f64,
    pub direct_normal_w_m2: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Climate {
    pub name: String,
    pub source: String,
    pub latitude_deg: f64,
    pub longitude_deg: f64,
    pub utc_offset_h: f64,
    /// Design winter temperature for a mean over 1-30 days. Weather files from elsewhere lack it.
    pub design_temperatures_c: Option<[f64; DESIGN_DAYS]>,
    pub hours: Vec<Weather>,
}

#[derive(Debug, Error, PartialEq)]
pub enum ClimateError {
    #[error("the climate library has no place with id {0}")]
    UnknownPlace(String),
    #[error("line {line}: {problem}")]
    Malformed { line: usize, problem: String },
    #[error("the file has {0} hours, a year has {HOURS_PER_YEAR}")]
    WrongLength(usize),
}

pub struct LibraryPlace {
    pub id: &'static str,
    pub name: &'static str,
    csv: &'static str,
}

macro_rules! library {
    ($($id:literal => $name:literal),* $(,)?) => {
        /// The built-in places, from south to north.
        pub const LIBRARY: &[LibraryPlace] = &[$(LibraryPlace {
            id: $id,
            name: $name,
            csv: include_str!(concat!("../data/climate/", $id, ".csv")),
        }),*];
    };
}

library! {
    "malmo" => "Malmö",
    "kalmar" => "Kalmar",
    "vaxjo" => "Växjö",
    "visby" => "Visby",
    "goteborg" => "Göteborg",
    "jonkoping" => "Jönköping",
    "norrkoping" => "Norrköping",
    "orebro" => "Örebro",
    "stockholm" => "Stockholm",
    "karlstad" => "Karlstad",
    "uppsala" => "Uppsala",
    "borlange" => "Borlänge",
    "sundsvall" => "Sundsvall",
    "ostersund" => "Östersund",
    "umea" => "Umeå",
    "kiruna" => "Kiruna",
}

fn malformed(line: usize, problem: impl Into<String>) -> ClimateError {
    ClimateError::Malformed {
        line: line + 1,
        problem: problem.into(),
    }
}

fn number(line: usize, text: &str) -> Result<f64, ClimateError> {
    match text.trim().parse::<f64>() {
        Ok(value) if value.is_finite() => Ok(value),
        _ => Err(malformed(line, format!("\"{text}\" is not a number"))),
    }
}

fn numbers<const N: usize>(line: usize, cells: &[&str]) -> Result<[f64; N], ClimateError> {
    let cells: &[&str; N] = cells
        .try_into()
        .map_err(|_| malformed(line, format!("expected {N} values, found {}", cells.len())))?;
    let mut values = [0.0; N];
    for (value, cell) in values.iter_mut().zip(cells) {
        *value = number(line, cell)?;
    }
    Ok(values)
}

fn design_temperatures(name: &str) -> Result<(&'static str, [f64; DESIGN_DAYS]), ClimateError> {
    let mut lines = DVUT.lines().enumerate();
    let source = lines
        .next()
        .and_then(|(_, s)| s.strip_prefix("source;"))
        .ok_or_else(|| malformed(0, "missing DVUT source"))?;
    let mut rows = lines.skip(1).filter_map(|(line, row)| {
        let (place, values) = row.split_once(';')?;
        (place == name).then_some((line, values))
    });
    let (line, values) = rows
        .next()
        .ok_or_else(|| malformed(0, format!("no DVUT for {name}")))?;
    if let Some((duplicate, _)) = rows.next() {
        return Err(malformed(duplicate, format!("duplicate DVUT for {name}")));
    }
    Ok((
        source,
        numbers(line, &values.split(';').collect::<Vec<_>>())?,
    ))
}

impl Climate {
    pub fn from_library(id: &str) -> Result<Self, ClimateError> {
        let place = LIBRARY
            .iter()
            .find(|place| place.id == id)
            .ok_or_else(|| ClimateError::UnknownPlace(id.to_owned()))?;
        Self::from_library_csv(place.csv)
    }

    fn from_library_csv(csv: &str) -> Result<Self, ClimateError> {
        let mut lines = csv.lines().enumerate();
        let mut header = |key: &str| -> Result<(usize, Vec<&str>), ClimateError> {
            let (line, text) = lines
                .next()
                .ok_or_else(|| malformed(0, "the file is too short"))?;
            let mut cells = text.split(';');
            if cells.next() != Some(key) {
                return Err(malformed(line, format!("expected {key}")));
            }
            Ok((line, cells.collect()))
        };
        let name = header("name")?.1.concat();
        let (line, cells) = header("latitude_deg")?;
        let [latitude_deg] = numbers(line, &cells)?;
        let (line, cells) = header("longitude_deg")?;
        let [longitude_deg] = numbers(line, &cells)?;
        let source = header("source")?.1.concat();
        header("chosen_years")?;
        let (design_source, design) = design_temperatures(&name)?;
        header("temperature_c")?;

        let mut hours = Vec::with_capacity(HOURS_PER_YEAR);
        for (line, text) in lines {
            let cells: Vec<&str> = text.split(';').collect();
            let [
                temperature_c,
                wind_speed_m_s,
                wind_direction_deg,
                global_horizontal_w_m2,
                direct_normal_w_m2,
            ] = numbers(line, &cells)?;
            let hour = Weather {
                temperature_c,
                wind_speed_m_s,
                wind_direction_deg,
                global_horizontal_w_m2,
                direct_normal_w_m2,
            };
            validate::weather(&hour).map_err(|why| malformed(line, why))?;
            hours.push(hour);
        }
        Self {
            name,
            source: format!("{source}. {design_source}"),
            latitude_deg,
            longitude_deg,
            utc_offset_h: 1.0,
            design_temperatures_c: Some(design),
            hours,
        }
        .checked()
    }

    /// Reads an EnergyPlus weather file. Its rows describe the hour that ends at their time, so
    /// each value is moved half an hour to the centre used here.
    pub fn from_epw(text: &str) -> Result<Self, ClimateError> {
        const HEADER_LINES: usize = 8;
        let mut lines = text.lines().enumerate();
        let (line, location) = lines
            .next()
            .ok_or_else(|| malformed(0, "the file is empty"))?;
        let cells: Vec<&str> = location.split(',').collect();
        let [_, city, _, _, source, _, latitude, longitude, offset, ..] = cells[..] else {
            return Err(malformed(line, "the LOCATION row is too short"));
        };
        if cells[0] != "LOCATION" {
            return Err(malformed(line, "expected LOCATION"));
        }
        let rows = lines.skip(HEADER_LINES - 1);
        let count = rows.clone().count();
        let calendar = validate::epw_calendar(count).ok_or(ClimateError::WrongLength(count))?;
        let mut ending = Vec::with_capacity(HOURS_PER_YEAR);
        let mut minute = None;
        for ((line, row), date) in rows.zip(calendar) {
            let cells: Vec<&str> = row.split(',').collect();
            if cells.len() < 22 {
                return Err(malformed(line, "the row is too short"));
            }
            validate::epw_timestamp(numbers(line, &cells[1..5])?, date, &mut minute)
                .map_err(|why| malformed(line, why))?;
            if matches!(date, (2, 29, _)) {
                continue;
            }
            let weather = Weather {
                temperature_c: number(line, cells[6])?,
                global_horizontal_w_m2: number(line, cells[13])?,
                direct_normal_w_m2: number(line, cells[14])?,
                wind_direction_deg: number(line, cells[20])?,
                wind_speed_m_s: number(line, cells[21])?,
            };
            validate::weather(&weather).map_err(|why| malformed(line, why))?;
            ending.push(weather);
        }
        let hours = (0..ending.len())
            .map(|h| {
                let before = &ending[(h + ending.len() - 1) % ending.len()];
                let after = &ending[h];
                let mean = |value: fn(&Weather) -> f64| f64::midpoint(value(before), value(after));
                Weather {
                    // Air values are momentary at the end of the hour, so only radiation moves.
                    global_horizontal_w_m2: mean(|w| w.global_horizontal_w_m2),
                    direct_normal_w_m2: mean(|w| w.direct_normal_w_m2),
                    ..*before
                }
            })
            .collect();
        Self {
            name: city.to_owned(),
            source: source.to_owned(),
            latitude_deg: number(line, latitude)?,
            longitude_deg: number(line, longitude)?,
            utc_offset_h: number(line, offset)?,
            design_temperatures_c: None,
            hours,
        }
        .checked()
    }

    fn checked(self) -> Result<Self, ClimateError> {
        validate::climate_site(&self).map_err(|why| malformed(0, why))?;
        if self.hours.len() == HOURS_PER_YEAR {
            Ok(self)
        } else {
            Err(ClimateError::WrongLength(self.hours.len()))
        }
    }

    pub fn mean_temperature_c(&self) -> f64 {
        self.hours.iter().map(|h| h.temperature_c).sum::<f64>() / self.hours.len() as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_place_in_the_library_is_a_plausible_swedish_year() {
        for place in LIBRARY {
            let climate = Climate::from_library(place.id).unwrap();
            assert_eq!(climate.name, place.name);
            let mean = climate.mean_temperature_c();
            assert!((-2.0..11.0).contains(&mean), "{}: mean {mean}", place.id);
            let global: f64 = climate
                .hours
                .iter()
                .map(|h| h.global_horizontal_w_m2)
                .sum::<f64>()
                / 1000.0;
            assert!(
                (680.0..1200.0).contains(&global),
                "{}: global {global}",
                place.id
            );
            assert!(
                climate.design_temperatures_c.unwrap().is_sorted(),
                "{}",
                place.id
            );
        }
    }

    #[test]
    fn reports_a_place_that_does_not_exist() {
        assert_eq!(
            Climate::from_library("atlantis"),
            Err(ClimateError::UnknownPlace("atlantis".to_owned()))
        );
    }

    fn epw(rows: usize) -> String {
        let mut text = String::from("LOCATION,Test,-,SWE,Src,1,57.7,12.0,1.0,5\n");
        text.push_str(&"HEADER\n".repeat(7));
        let mut h = 0;
        for (month, days) in crate::MONTH_DAYS.into_iter().enumerate() {
            for day in 1..=days {
                for hour in 1..=24 {
                    if h == rows {
                        return text;
                    }
                    let global = if h == 12 { 100 } else { 0 };
                    text.push_str(&format!(
                        "2020,{},{day},{hour},60,x,{}.0,0,80,0,0,0,0,{global},0,0,0,0,0,0,180,3.0\n",
                        month + 1, h % 24
                    ));
                    h += 1;
                }
            }
        }
        text
    }

    #[test]
    fn reads_an_epw_file_and_centres_its_radiation() {
        let climate = Climate::from_epw(&epw(HOURS_PER_YEAR)).unwrap();
        assert_eq!((climate.name.as_str(), climate.utc_offset_h), ("Test", 1.0));
        // The row for 12-13 is shared between the hours centred on 12:00 and 13:00.
        assert_eq!(climate.hours[12].global_horizontal_w_m2, 50.0);
        assert_eq!(climate.hours[13].global_horizontal_w_m2, 50.0);
        // The first row holds the temperature at 01:00.
        assert_eq!(climate.hours[1].temperature_c, 0.0);
    }

    #[test]
    fn rejects_an_epw_file_that_is_not_a_whole_year() {
        assert_eq!(
            Climate::from_epw(&epw(100)),
            Err(ClimateError::WrongLength(100))
        );
    }

    #[test]
    fn names_the_line_with_a_value_that_is_not_a_number() {
        let text = epw(HOURS_PER_YEAR).replace(",5.0,0,80", ",warm,0,80");
        assert_eq!(
            Climate::from_epw(&text),
            Err(ClimateError::Malformed {
                line: 14,
                problem: "\"warm\" is not a number".to_owned()
            })
        );
    }

    #[test]
    fn missing_weather_codes_are_rejected_before_shifting_or_averaging() {
        let text = epw(HOURS_PER_YEAR);
        let first = text.lines().nth(8).unwrap();
        for (index, missing) in [
            (6, "99.9"),
            (13, "9999"),
            (14, "9999"),
            (20, "999"),
            (21, "999"),
        ] {
            let mut cells: Vec<_> = first.split(',').collect();
            cells[index] = missing;
            let file = text.replacen(first, &cells.join(","), 1);
            assert!(
                matches!(
                    Climate::from_epw(&file),
                    Err(ClimateError::Malformed { line: 9, .. })
                ),
                "column {index}"
            );
        }
    }

    #[test]
    fn the_right_row_count_does_not_make_a_duplicate_hour_valid() {
        let text = epw(HOURS_PER_YEAR).replacen("2020,1,1,2,60", "2020,1,1,1,60", 1);
        assert!(matches!(
            Climate::from_epw(&text),
            Err(ClimateError::Malformed { line: 10, .. })
        ));
    }

    #[test]
    fn hourly_end_minutes_must_be_consistent() {
        let text = epw(HOURS_PER_YEAR);
        for minute in [0, 30] {
            let changed = text.replacen("2020,1,1,2,60", &format!("2020,1,1,2,{minute}"), 1);
            assert!(matches!(
                Climate::from_epw(&changed),
                Err(ClimateError::Malformed { line: 10, .. })
            ));
        }
        let zero = text.replace(",60,x,", ",0,x,");
        assert_eq!(
            Climate::from_epw(&text).unwrap(),
            Climate::from_epw(&zero).unwrap()
        );
    }

    #[test]
    fn a_complete_zero_padded_leap_day_is_removed_without_moving_march() {
        let text = epw(HOURS_PER_YEAR);
        let leap: String = text
            .lines()
            .filter(|line| line.starts_with("2020,2,28,"))
            .map(|line| line.replace("2020,2,28,", "2020,02,29,") + "\n")
            .collect();
        let march = "2020,3,1,1,60,";
        let extended = text.replacen(march, &(leap + march), 1);
        assert_eq!(
            Climate::from_epw(&extended).unwrap(),
            Climate::from_epw(&text).unwrap()
        );
    }

    #[test]
    fn invalid_site_coordinates_are_not_solar_geometry() {
        let text = epw(HOURS_PER_YEAR).replacen(",57.7,", ",91,", 1);
        assert!(matches!(
            Climate::from_epw(&text),
            Err(ClimateError::Malformed { line: 1, .. })
        ));
    }

    #[test]
    fn the_design_temperatures_match_the_published_boverket_and_smhi_series() {
        let temperatures = |place| {
            Climate::from_library(place)
                .unwrap()
                .design_temperatures_c
                .unwrap()
        };
        assert_eq!(temperatures("goteborg")[3], -8.5);
        assert_eq!(temperatures("kiruna")[3], -26.8);
        assert_eq!(temperatures("stockholm").last(), Some(&-7.0));
    }

    #[test]
    fn design_days_match_the_library_exactly() {
        let mut lines = DVUT.lines().skip(1);
        let header = lines.next().unwrap();
        let days = header
            .split(';')
            .skip(1)
            .map(|d| d.parse::<usize>().unwrap());
        assert!(days.eq(1..=DESIGN_DAYS));
        assert_eq!(lines.count(), LIBRARY.len());
        for place in LIBRARY {
            let (_, values) = design_temperatures(place.name).unwrap();
            assert!(values.is_sorted());
        }
    }

    #[test]
    fn a_similar_name_cannot_silently_supply_another_towns_design_weather() {
        assert!(design_temperatures("Stockholm-Bromma").is_err());
        assert!(design_temperatures("Göte").is_err());
    }
}
