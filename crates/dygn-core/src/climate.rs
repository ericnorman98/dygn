//! Typical-year climate, from the built-in Swedish library or EnergyPlus weather files (EPW), and the
//! design winter temperatures of every municipality.

use std::fmt::Write as _;

use thiserror::Error;

use crate::HOURS_PER_YEAR;
use crate::validate;

/// Boverket and SMHI's open data, one place for each municipality: `climate-builder design`.
/// https://www.boverket.se/sv/om-boverket/oppna-data/dvut-1991-2020/
const DVUT: &str = include_str!("../data/dvut.csv");
const DESIGN_DAYS: usize = 30;
/// The place of 29 February among the days of a leap year, from 0.
const LEAP_DAY: usize = 59;
/// The code for no value in weather files (EPW data dictionary).
const MISSING_HUMIDITY_PERCENT: f64 = 999.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weather {
    pub temperature_c: f64,
    pub wind_speed_m_s: f64,
    /// Where the wind comes from, clockwise from north.
    pub wind_direction_deg: f64,
    pub global_horizontal_w_m2: f64,
    pub direct_normal_w_m2: f64,
    /// From 0 to 1. `None` in files that don't tell: then nothing is worked out about moisture.
    pub relative_humidity: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Climate {
    pub name: String,
    pub source: String,
    pub latitude_deg: f64,
    pub longitude_deg: f64,
    pub utc_offset_h: f64,
    /// The year when this was the weather. `None` for a typical year.
    pub actual_year: Option<i32>,
    pub hours: Vec<Weather>,
}

/// What a value in a weather file tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    Temperature,
    WindSpeed,
    WindDirection,
    GlobalRadiation,
    DirectRadiation,
    Humidity,
}

#[derive(Debug, Error, PartialEq)]
pub enum ClimateError {
    #[error("the climate library has no place with id {0}")]
    UnknownPlace(String),
    #[error("line {line}: {problem}")]
    Malformed { line: usize, problem: String },
    #[error("line {line}: {reading:?} is missing or impossible")]
    BadReading { line: usize, reading: Reading },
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
        /// The built-in places in alphabetical order.
        pub const LIBRARY: &[LibraryPlace] = &[$(LibraryPlace {
            id: $id,
            name: $name,
            csv: include_str!(concat!("../data/climate/", $id, ".csv")),
        }),*];
    };
}

library! {
    "arboga" => "Arboga",
    "arvika" => "Arvika",
    "borlange" => "Borlänge",
    "eskilstuna" => "Eskilstuna",
    "fagersta" => "Fagersta",
    "gallivare" => "Gällivare",
    "gavle" => "Gävle",
    "goteborg" => "Göteborg",
    "hallstahammar" => "Hallstahammar",
    "haparanda" => "Haparanda",
    "helsingborg" => "Helsingborg",
    "jonkoping" => "Jönköping",
    "kalmar" => "Kalmar",
    "karlstad" => "Karlstad",
    "kiruna" => "Kiruna",
    "kungsor" => "Kungsör",
    "koping" => "Köping",
    "linkoping" => "Linköping",
    "lulea" => "Luleå",
    "lycksele" => "Lycksele",
    "malmo" => "Malmö",
    "mora" => "Mora",
    "norberg" => "Norberg",
    "norrkoping" => "Norrköping",
    "norrtalje" => "Norrtälje",
    "ronneby" => "Ronneby",
    "sala" => "Sala",
    "skelleftea" => "Skellefteå",
    "skinnskatteberg" => "Skinnskatteberg",
    "stockholm" => "Stockholm",
    "sundsvall" => "Sundsvall",
    "surahammar" => "Surahammar",
    "sveg" => "Sveg",
    "satenas" => "Såtenäs",
    "umea" => "Umeå",
    "uppsala" => "Uppsala",
    "vilhelmina" => "Vilhelmina",
    "visby" => "Visby",
    "vastervik" => "Västervik",
    "vasteras" => "Västerås",
    "vaxjo" => "Växjö",
    "orebro" => "Örebro",
    "ornskoldsvik" => "Örnsköldsvik",
    "ostersund" => "Östersund",
}

fn malformed(line: usize, problem: impl Into<String>) -> ClimateError {
    ClimateError::Malformed {
        line: line + 1,
        problem: problem.into(),
    }
}

fn bad(line: usize, reading: Reading) -> ClimateError {
    ClimateError::BadReading {
        line: line + 1,
        reading,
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

/// The winter that heating is designed for in a municipality.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DesignWinter {
    /// The place in the municipality that the temperatures belong to.
    pub place: &'static str,
    /// The lowest mean temperature expected over 1-30 days.
    pub temperatures_c: [f64; DESIGN_DAYS],
    pub latitude_deg: f64,
    pub longitude_deg: f64,
}

impl DesignWinter {
    pub const SOURCE: &str = "DVUT 1991–2020 från Boverket och SMHI";

    pub fn of(municipality: &str) -> Option<Self> {
        let (line, row) = DVUT.lines().enumerate().skip(2).find(|(_, row)| {
            row.split_once(';')
                .is_some_and(|(name, _)| name == municipality)
        })?;
        let mut cells = row.split(';').skip(1);
        let place = cells.next()?;
        let [latitude_deg] = numbers(line, &[cells.next()?]).ok()?;
        let [longitude_deg] = numbers(line, &[cells.next()?]).ok()?;
        Some(Self {
            place,
            temperatures_c: numbers(line, &cells.collect::<Vec<_>>()).ok()?,
            latitude_deg,
            longitude_deg,
        })
    }

    /// The temperature for a building that keeps its heat for this long: the more days, the milder.
    pub fn temperature_c(&self, time_constant_h: f64) -> f64 {
        let days = (time_constant_h / 24.0)
            .round()
            .clamp(1.0, DESIGN_DAYS as f64) as usize;
        self.temperatures_c[days - 1]
    }
}

impl LibraryPlace {
    /// The place whose weather lies nearest to a municipality.
    pub fn nearest_to(municipality: &str) -> Option<&'static Self> {
        let winter = DesignWinter::of(municipality)?;
        let distance = |place: &Self| {
            let [latitude_deg, longitude_deg] = place.position()?;
            let north = latitude_deg - winter.latitude_deg;
            let east =
                (longitude_deg - winter.longitude_deg) * winter.latitude_deg.to_radians().cos();
            Some(north.hypot(east))
        };
        LIBRARY
            .iter()
            .filter_map(|place| Some((place, distance(place)?)))
            .min_by(|(_, a), (_, b)| a.total_cmp(b))
            .map(|(place, _)| place)
    }

    fn position(&self) -> Option<[f64; 2]> {
        let mut lines = self.csv.lines().skip(1);
        let mut value = |key: &str| {
            let text = lines.next()?.strip_prefix(key)?.strip_prefix(';')?;
            text.parse().ok()
        };
        Some([value("latitude_deg")?, value("longitude_deg")?])
    }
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
        let mut lines = csv.trim_end().lines().enumerate();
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
        let (line, cells) = header("chosen_years")?;
        let years: Option<Vec<i32>> = cells.iter().map(|cell| cell.trim().parse().ok()).collect();
        let years: [i32; 12] = years
            .and_then(|years| years.try_into().ok())
            .ok_or_else(|| malformed(line, "expected a year for each month"))?;
        header("temperature_c")?;

        let mut hours = Vec::with_capacity(HOURS_PER_YEAR);
        for (line, text) in lines {
            let cells: Vec<&str> = text.split(';').collect();
            let (humidity, cells) = cells
                .split_last()
                .ok_or_else(|| malformed(line, "the row is empty"))?;
            let [
                temperature_c,
                wind_speed_m_s,
                wind_direction_deg,
                global_horizontal_w_m2,
                direct_normal_w_m2,
            ] = numbers(line, cells)?;
            let hour = Weather {
                temperature_c,
                wind_speed_m_s,
                wind_direction_deg,
                global_horizontal_w_m2,
                direct_normal_w_m2,
                relative_humidity: match humidity.trim() {
                    "" => None,
                    percent => Some(number(line, percent)? / 100.0),
                },
            };
            validate::weather(&hour).map_err(|reading| bad(line, reading))?;
            hours.push(hour);
        }
        Self {
            name,
            source,
            latitude_deg,
            longitude_deg,
            utc_offset_h: 1.0,
            // A typical year is put together from months of different years.
            actual_year: years.iter().all(|y| *y == years[0]).then_some(years[0]),
            hours,
        }
        .checked()
    }

    /// The climate as a file of Dygn's own kind. `chosen_years` tells which year each month is from.
    pub fn to_library_csv(&self, chosen_years: [i32; 12]) -> String {
        let mut csv = format!(
            "name;{}\nlatitude_deg;{}\nlongitude_deg;{}\nsource;{}\nchosen_years",
            self.name, self.latitude_deg, self.longitude_deg, self.source
        );
        for year in chosen_years {
            let _ = write!(csv, ";{year}");
        }
        csv += "\ntemperature_c;wind_speed_m_s;wind_direction_deg;global_horizontal_w_m2;direct_normal_w_m2;relative_humidity_percent\n";
        for hour in &self.hours {
            let humidity = hour
                .relative_humidity
                .map_or_else(String::new, |share| format!("{:.0}", share * 100.0));
            let _ = writeln!(
                csv,
                "{:.1};{:.1};{:.0};{:.0};{:.0};{humidity}",
                hour.temperature_c,
                hour.wind_speed_m_s,
                hour.wind_direction_deg,
                hour.global_horizontal_w_m2,
                hour.direct_normal_w_m2,
            );
        }
        csv
    }

    /// Opens a weather file from its bytes: an EnergyPlus file, or one of Dygn's own. Older programs
    /// write names such as Växjö in Latin-1.
    pub fn from_file(content: &[u8]) -> Result<Self, ClimateError> {
        let latin_1;
        let text = if let Ok(text) = std::str::from_utf8(content) {
            text.trim_start_matches('\u{feff}')
        } else {
            latin_1 = content.iter().copied().map(char::from).collect::<String>();
            &latin_1
        };
        if text.starts_with("name;") {
            Self::from_library_csv(text)
        } else {
            Self::from_epw(text)
        }
    }

    /// Reads an EnergyPlus weather file. Its rows describe the hour that ends at their time, so
    /// each value is moved half an hour to the centre used here.
    pub fn from_epw(text: &str) -> Result<Self, ClimateError> {
        const HEADER_LINES: usize = 8;
        let mut lines = text.trim_end().lines().enumerate();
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
            let value = |column: usize, reading| {
                number(line, cells[column]).map_err(|_| bad(line, reading))
            };
            let weather = Weather {
                temperature_c: value(6, Reading::Temperature)?,
                global_horizontal_w_m2: value(13, Reading::GlobalRadiation)?,
                direct_normal_w_m2: value(14, Reading::DirectRadiation)?,
                wind_direction_deg: value(20, Reading::WindDirection)?,
                wind_speed_m_s: value(21, Reading::WindSpeed)?,
                // 999 and an empty cell both mean that nobody measured it.
                relative_humidity: match cells[8].trim() {
                    "" => None,
                    _ => Some(value(8, Reading::Humidity)?)
                        .filter(|percent| *percent < MISSING_HUMIDITY_PERCENT)
                        .map(|percent| percent / 100.0),
                },
            };
            validate::weather(&weather).map_err(|reading| bad(line, reading))?;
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
            actual_year: None,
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

    /// Whether every hour tells how humid the air is.
    pub fn knows_humidity(&self) -> bool {
        self.hours.iter().all(|h| h.relative_humidity.is_some())
    }

    /// The weekday of a day of the year, both from 0, where 0 is Monday. A typical year starts on
    /// a Monday. An actual year has its own weekdays, although 29 February is left out.
    pub fn weekday(&self, day: usize) -> usize {
        let Some(year) = self.actual_year else {
            return day % 7;
        };
        let is_leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let is_after_leap_day = is_leap && day >= LEAP_DAY;
        let before = i64::from(year) - 1;
        // Year 1 started on a Monday in this calendar.
        let new_year = before * 365 + before / 4 - before / 100 + before / 400;
        let days = new_year + day as i64 + i64::from(is_after_leap_day);
        days.rem_euclid(7) as usize
    }

    pub fn is_in_sweden(&self) -> bool {
        (55.0..69.5).contains(&self.latitude_deg) && (10.5..24.5).contains(&self.longitude_deg)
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
            assert!(climate.is_in_sweden(), "{}", place.id);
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
    fn opens_files_from_older_programs_and_with_blank_lines_at_the_end() {
        let text = epw(HOURS_PER_YEAR).replacen("Test", "Växjö", 1);
        let expected = Climate::from_epw(&text).unwrap();
        assert_eq!(expected.name, "Växjö");
        let latin: Vec<u8> = text.chars().map(|c| c as u32 as u8).collect();
        for content in [
            latin,
            format!("\u{feff}{text}").into_bytes(),
            format!("{text}\r\n \r\n").into_bytes(),
        ] {
            assert_eq!(Climate::from_file(&content).unwrap(), expected);
        }
    }

    #[test]
    fn humidity_is_read_when_somebody_has_measured_it() {
        let text = epw(HOURS_PER_YEAR);
        let climate = Climate::from_epw(&text).unwrap();
        assert!(climate.knows_humidity());
        assert_eq!(climate.hours[1].relative_humidity, Some(0.8));

        let first = "2020,1,1,1,60,x,0.0,0,80,";
        let with = |humidity: &str| {
            let changed = first.replace("80", humidity);
            Climate::from_epw(&text.replacen(first, &changed, 1))
        };
        for missing in ["999", "", " "] {
            let climate = with(missing).unwrap();
            assert_eq!(climate.hours[1].relative_humidity, None, "{missing:?}");
            assert!(!climate.knows_humidity());
        }
        for wrong in ["-1", "130", "damp"] {
            let expected = Err(ClimateError::BadReading {
                line: 9,
                reading: Reading::Humidity,
            });
            assert_eq!(with(wrong), expected, "{wrong}");
        }
    }

    #[test]
    fn a_climate_survives_being_saved_as_a_file_and_opened_again() {
        let mut climate = Climate::from_library("lulea").unwrap();
        climate.hours[5].relative_humidity = None;
        let mut years = [2021; 12];
        years[3] = 2017;
        let file = climate.to_library_csv(years);
        assert!(file.contains("\nchosen_years;2021;2021;2021;2017;"));
        assert_eq!(Climate::from_file(file.as_bytes()), Ok(climate.clone()));
        let with_blank_lines = format!("\u{feff}{file}\r\n\n");
        assert_eq!(Climate::from_file(with_blank_lines.as_bytes()), Ok(climate));

        let short: String = file.lines().take(100).map(|l| format!("{l}\n")).collect();
        let error = Climate::from_file(short.as_bytes());
        assert_eq!(error, Err(ClimateError::WrongLength(94)));
    }

    #[test]
    fn an_actual_year_has_its_own_weekdays() {
        let typical = Climate::from_library("lulea").unwrap();
        assert_eq!((typical.actual_year, typical.weekday(8)), (None, 1));
        let of = |year| {
            let file = typical.to_library_csv([year; 12]);
            Climate::from_file(file.as_bytes()).unwrap()
        };
        assert_eq!(of(2023).actual_year, Some(2023));
        let [monday, thursday, friday, sunday] = [0, 3, 4, 6];
        for (year, day, weekday) in [
            (2023, 0, sunday),
            (2023, 364, sunday),
            (2024, 0, monday),
            // 28 February and 1 March 2024, which are neighbours here.
            (2024, 58, 2),
            (2024, 59, friday),
            (2024, 364, 1),
            (2026, 0, thursday),
        ] {
            assert_eq!(of(year).weekday(day), weekday, "{year} {day}");
        }
        for wrong in ["", ";2021", ";a;b;c;d;e;f;g;h;i;j;k;l"] {
            let file = typical.to_library_csv([2021; 12]);
            let file = file.replacen(&";2021".repeat(12), wrong, 1);
            assert!(matches!(
                Climate::from_file(file.as_bytes()),
                Err(ClimateError::Malformed { line: 5, .. })
            ));
        }
    }

    #[test]
    fn a_time_zone_from_another_part_of_the_world_is_refused() {
        // Without its minus sign, Boston would have the sun up at night.
        let of = |place: &str| epw(HOURS_PER_YEAR).replacen("57.7,12.0,1.0", place, 1);
        assert!(Climate::from_epw(&of("42.4,71.0,-5.0")).is_err());
        assert!(Climate::from_epw(&of("42.4,-71.0,-5.0")).is_ok());
        // Kiritimati lies on the other side of the date line from its clocks.
        assert!(Climate::from_epw(&of("1.9,-157.4,14.0")).is_ok());
    }

    #[test]
    fn rejects_an_epw_file_that_is_not_a_whole_year() {
        assert_eq!(
            Climate::from_epw(&epw(100)),
            Err(ClimateError::WrongLength(100))
        );
    }

    #[test]
    fn names_the_line_and_the_value_that_is_not_a_number() {
        let text = epw(HOURS_PER_YEAR).replace(",5.0,0,80", ",warm,0,80");
        assert_eq!(
            Climate::from_epw(&text),
            Err(ClimateError::BadReading {
                line: 14,
                reading: Reading::Temperature
            })
        );
    }

    #[test]
    fn missing_weather_codes_are_rejected_before_shifting_or_averaging() {
        let text = epw(HOURS_PER_YEAR);
        let first = text.lines().nth(8).unwrap();
        for (index, missing, reading) in [
            (6, "99.9", Reading::Temperature),
            (13, "9999", Reading::GlobalRadiation),
            (14, "9999", Reading::DirectRadiation),
            (20, "999", Reading::WindDirection),
            (21, "999", Reading::WindSpeed),
        ] {
            let mut cells: Vec<_> = first.split(',').collect();
            cells[index] = missing;
            let file = text.replacen(first, &cells.join(","), 1);
            assert_eq!(
                Climate::from_epw(&file),
                Err(ClimateError::BadReading { line: 9, reading })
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
        let temperatures = |municipality| DesignWinter::of(municipality).unwrap().temperatures_c;
        assert_eq!(temperatures("Göteborg")[3], -8.5);
        assert_eq!(temperatures("Kiruna")[3], -26.8);
        assert_eq!(temperatures("Stockholm").last(), Some(&-7.0));
        assert_eq!(temperatures("Västerås")[..3], [-17.1, -16.0, -15.1]);
    }

    #[test]
    fn every_municipality_has_a_design_winter_and_weather() {
        for (municipality, _) in crate::compliance::municipalities() {
            let winter = DesignWinter::of(municipality).unwrap();
            let is_plausible = |t: &f64| (-45.0..0.0).contains(t);
            assert!(winter.temperatures_c.is_sorted(), "{municipality}");
            assert!(winter.temperatures_c.iter().all(is_plausible));
            assert!(LibraryPlace::nearest_to(municipality).is_some());
        }
        assert_eq!(DesignWinter::of("Gotland").unwrap().place, "Visby");
    }

    #[test]
    fn a_similar_name_cannot_silently_supply_another_towns_design_weather() {
        assert_eq!(DesignWinter::of("Stockholm-Bromma"), None);
        assert_eq!(DesignWinter::of("Göte"), None);
    }

    #[test]
    fn a_heavier_building_is_designed_for_a_longer_and_milder_spell() {
        let winter = DesignWinter::of("Västerås").unwrap();
        assert_eq!(winter.temperature_c(5.0), winter.temperatures_c[0]);
        assert_eq!(winter.temperature_c(72.0), winter.temperatures_c[2]);
        assert_eq!(winter.temperature_c(5000.0), winter.temperatures_c[29]);
    }

    #[test]
    fn every_municipality_in_vastmanland_has_weather_of_its_own() {
        for name in [
            "Arboga",
            "Fagersta",
            "Hallstahammar",
            "Kungsör",
            "Köping",
            "Norberg",
            "Sala",
            "Skinnskatteberg",
            "Surahammar",
            "Västerås",
        ] {
            assert_eq!(LibraryPlace::nearest_to(name).unwrap().name, name);
            assert_eq!(DesignWinter::of(name).unwrap().place, name);
        }
    }
}
