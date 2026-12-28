//! Writes `dvut.csv`: the design winter temperatures of every municipality, from Boverket's file.

use std::collections::HashMap;
use std::fmt::Write as _;

use anyhow::{Context, Result, ensure};

use crate::smhi::Client;

const SOURCE: &str =
    "https://www.boverket.se/contentassets/78ea1170505245b8b105e163b56dff27/dvut_1991_2020.csv";
const DAYS: usize = 30;

/// Municipalities whose place has another name in Boverket's file. Boxholm has none, so it gets
/// the nearest one, Mjölby.
const PLACE_IN: [(&str, &str); 44] = [
    ("Ale", "Nödinge-Nol"),
    ("Berg", "Svenstavik"),
    ("Botkyrka", "Tumba"),
    ("Boxholm", "Mjölby"),
    ("Burlöv", "Arlöv"),
    ("Dals-Ed", "Ed"),
    ("Eda", "Charlottenberg"),
    ("Ekerö", "Adelsö"),
    ("Essunga", "Nossebro"),
    ("Gagnef", "Djurås"),
    ("Gotland", "Visby"),
    ("Gullspång", "Hova"),
    ("Hammarö", "Skoghall"),
    ("Haninge", "Västerhaninge"),
    ("Heby", "Tärnsjö"),
    ("Hylte", "Hyltebruk"),
    ("Håbo", "Bålsta"),
    ("Härjedalen", "Sveg"),
    ("Härryda", "Mölnlycke"),
    ("Järfälla", "Jakobsberg"),
    ("Kinda", "Kisa"),
    ("Krokom", "Föllinge"),
    ("Lekeberg", "Fjugesta"),
    ("Ljusnarsberg", "Kopparberg"),
    ("Malung-Sälen", "Malung"),
    ("Mark", "Kinna"),
    ("Nordanstig", "Bergsjö"),
    ("Orust", "Henån"),
    ("Ovanåker", "Edsbyn"),
    ("Ragunda", "Hammarstrand"),
    ("Sotenäs", "Kungshamn"),
    ("Tanum", "Tanumshede"),
    ("Tjörn", "Skärhamn"),
    ("Upplands-Bro", "Bro"),
    ("Upplands-Väsby", "Upplands Väsby"),
    ("Uppvidinge", "Åseda"),
    ("Valdemarsvik", "Valdermarsvik"),
    ("Vellinge", "Falsterbo"),
    ("Värmdö", "Gustavsberg"),
    ("Ydre", "Österbymo"),
    ("Åsele", "Fredrika"),
    ("Älvkarleby", "Skutskär"),
    ("Österåker", "Åkersberga"),
    ("Östra Göinge", "Broby"),
];

pub fn table(client: &Client, municipalities: &str) -> Result<String> {
    convert(&client.get(SOURCE)?, municipalities)
}

fn convert(source: &str, municipalities: &str) -> Result<String> {
    let places: HashMap<&str, Vec<&str>> = source
        .lines()
        .skip(2)
        .filter_map(|line| {
            let (name, values) = line.split_once(';')?;
            Some((name, values.split(';').collect()))
        })
        .collect();
    let mut table = String::from("source;DVUT 1991–2020 från Boverket och SMHI\n");
    write!(table, "municipality;place;latitude_deg;longitude_deg")?;
    for day in 1..=DAYS {
        write!(table, ";{day}")?;
    }
    table.push('\n');
    for line in municipalities.lines().skip(1) {
        let municipality = line.split(';').next().unwrap_or_default();
        let place = PLACE_IN
            .iter()
            .find(|(name, _)| *name == municipality)
            .map_or(municipality, |(_, place)| place);
        let cells = places
            .get(place)
            .with_context(|| format!("Boverket's file has no {place}"))?;
        // Number, latitude, longitude and one temperature for each length of cold spell.
        ensure!(cells.len() == 3 + DAYS, "{place} has {} cells", cells.len());
        writeln!(table, "{municipality};{place};{}", cells[1..].join(";"))?;
    }
    Ok(table)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_municipality_gets_the_values_of_its_place() {
        let days = vec!["-5"; DAYS].join(";");
        let source =
            format!("# text\nOrt;Ortnr\nSala;1;59.9;16.6;{days}\nVisby;2;57.6;18.3;{days}\n");
        let table = convert(&source, "municipality;factor\nGotland;0.9\nSala;1.1\n").unwrap();
        let rows: Vec<&str> = table.lines().skip(2).collect();
        assert!(rows[0].starts_with("Gotland;Visby;57.6;18.3;-5;"));
        assert!(rows[1].starts_with("Sala;Sala;59.9;16.6;-5;"));
        assert!(convert(&source, "municipality;factor\nMora;1.1\n").is_err());
    }
}
