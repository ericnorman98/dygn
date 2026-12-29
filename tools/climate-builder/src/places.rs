//! The places in the climate library, and the SMHI stations that describe them.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Position {
    pub latitude_deg: f64,
    pub longitude_deg: f64,
    pub height_m: f64,
}

impl Position {
    pub fn distance_km(&self, other: &Self) -> f64 {
        self.on_the_map().distance_km(&other.on_the_map())
    }

    fn on_the_map(self) -> dygn_smhi::Position {
        dygn_smhi::Position {
            latitude_deg: self.latitude_deg,
            longitude_deg: self.longitude_deg,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reading {
    Hourly,
    MorningAndEvening,
}

/// A station that measures temperature in or around Västmanland.
pub struct Station {
    pub number: u32,
    pub name: &'static str,
    pub reading: Reading,
    pub position: Position,
    /// Whether `check` hides it to see how close the others come. The rest lie too far out: they
    /// have neighbours on one side only.
    pub near_the_county: bool,
}

const fn station(
    number: u32,
    name: &'static str,
    reading: Reading,
    [latitude_deg, longitude_deg, height_m]: [f64; 3],
    near_the_county: bool,
) -> Station {
    Station {
        number,
        name,
        reading,
        position: Position {
            latitude_deg,
            longitude_deg,
            height_m,
        },
        near_the_county,
    }
}

pub const STATIONS: [Station; 12] = [
    station(
        96560,
        "Sala A",
        Reading::Hourly,
        [59.9093, 16.6843, 56.6],
        true,
    ),
    station(
        96190,
        "Eskilstuna A",
        Reading::Hourly,
        [59.3825, 16.4522, 10.4],
        true,
    ),
    station(
        97370,
        "Enköping",
        Reading::Hourly,
        [59.65, 17.12, 24.6],
        true,
    ),
    station(
        95540,
        "Kloten A",
        Reading::Hourly,
        [59.8703, 15.2522, 283.2],
        false,
    ),
    station(
        97510,
        "Uppsala Aut",
        Reading::Hourly,
        [59.8471, 17.632, 23.5],
        false,
    ),
    station(
        95130,
        "Örebro Flygplats",
        Reading::Hourly,
        [59.2289, 15.0455, 53.0],
        false,
    ),
    station(
        105260,
        "Borlänge Flygplats",
        Reading::Hourly,
        [60.4294, 15.5079, 152.0],
        false,
    ),
    station(
        106160,
        "Kerstinbo A",
        Reading::Hourly,
        [60.2683, 16.9738, 55.7],
        false,
    ),
    station(
        96040,
        "Floda A",
        Reading::Hourly,
        [59.0558, 16.3944, 31.3],
        false,
    ),
    station(
        96350,
        "Västerås",
        Reading::MorningAndEvening,
        [59.5972, 16.6001, 15.8],
        true,
    ),
    station(
        106070,
        "Avesta",
        Reading::MorningAndEvening,
        [60.1413, 16.1715, 99.0],
        true,
    ),
    station(
        106040,
        "Brovallen",
        Reading::MorningAndEvening,
        [60.0989, 16.3026, 100.2],
        true,
    ),
];

/// Where the temperature of a place comes from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Temperature {
    /// The station in the place measures every hour.
    Measured,
    /// The station with this number in the place is read morning and evening.
    MorningAndEvening(u32),
    /// The place has no station: worked out from the nearest ones, for this height.
    Around { height_m: f64 },
}

/// A place in the climate library.
pub struct Place {
    pub id: &'static str,
    pub name: &'static str,
    /// The station that measures wind, and temperature if that is `Measured`.
    pub station: u32,
    pub latitude_deg: f64,
    pub longitude_deg: f64,
    pub temperature: Temperature,
}

const fn place(
    id: &'static str,
    name: &'static str,
    station: u32,
    latitude_deg: f64,
    longitude_deg: f64,
    temperature: Temperature,
) -> Place {
    Place {
        id,
        name,
        station,
        latitude_deg,
        longitude_deg,
        temperature,
    }
}

const fn around(height_m: f64) -> Temperature {
    Temperature::Around { height_m }
}

const SALA: u32 = 96560;
const ESKILSTUNA: u32 = 96190;
const KLOTEN: u32 = 95540;

/// Heights are those of SMHI's present and former stations in each town. Hallstahammar never had
/// one: its height is from the Copernicus elevation model.
pub const PLACES: [Place; 44] = [
    place(
        "helsingborg",
        "Helsingborg",
        62040,
        56.0304,
        12.7628,
        Temperature::Measured,
    ),
    place(
        "ronneby",
        "Ronneby",
        65160,
        56.2670,
        15.2650,
        Temperature::Measured,
    ),
    place(
        "vastervik",
        "Västervik",
        76420,
        57.7068,
        16.4526,
        Temperature::Measured,
    ),
    place(
        "linkoping",
        "Linköping",
        85240,
        58.3980,
        15.5230,
        Temperature::Measured,
    ),
    place(
        "satenas",
        "Såtenäs",
        82260,
        58.4280,
        12.7110,
        Temperature::Measured,
    ),
    place(
        "eskilstuna",
        "Eskilstuna",
        96190,
        59.3825,
        16.4522,
        Temperature::Measured,
    ),
    place(
        "norrtalje",
        "Norrtälje",
        98490,
        59.8317,
        18.6313,
        Temperature::Measured,
    ),
    place(
        "arvika",
        "Arvika",
        92410,
        59.6743,
        12.6354,
        Temperature::Measured,
    ),
    place(
        "gavle",
        "Gävle",
        107420,
        60.7161,
        17.1607,
        Temperature::Measured,
    ),
    place(
        "mora",
        "Mora",
        104580,
        60.9601,
        14.5041,
        Temperature::Measured,
    ),
    place(
        "sveg",
        "Sveg",
        124030,
        62.0462,
        14.4069,
        Temperature::Measured,
    ),
    place(
        "ornskoldsvik",
        "Örnsköldsvik",
        138240,
        63.4119,
        18.9797,
        Temperature::Measured,
    ),
    place(
        "lycksele",
        "Lycksele",
        148330,
        64.5481,
        18.7130,
        Temperature::Measured,
    ),
    place(
        "skelleftea",
        "Skellefteå",
        151380,
        64.6244,
        21.0717,
        Temperature::Measured,
    ),
    place(
        "vilhelmina",
        "Vilhelmina",
        146350,
        64.5798,
        16.8386,
        Temperature::Measured,
    ),
    place(
        "lulea",
        "Luleå",
        162860,
        65.5430,
        22.1240,
        Temperature::Measured,
    ),
    place(
        "haparanda",
        "Haparanda",
        163960,
        65.8237,
        24.1112,
        Temperature::Measured,
    ),
    place(
        "gallivare",
        "Gällivare",
        180760,
        67.1407,
        20.6413,
        Temperature::Measured,
    ),
    place(
        "malmo",
        "Malmö",
        52350,
        55.5715,
        13.0708,
        Temperature::Measured,
    ),
    place(
        "vaxjo",
        "Växjö",
        64510,
        56.8463,
        14.8296,
        Temperature::Measured,
    ),
    place(
        "kalmar",
        "Kalmar",
        66420,
        56.6784,
        16.2922,
        Temperature::Measured,
    ),
    place(
        "visby",
        "Visby",
        78400,
        57.6678,
        18.3516,
        Temperature::Measured,
    ),
    place(
        "goteborg",
        "Göteborg",
        71420,
        57.7156,
        11.9924,
        Temperature::Measured,
    ),
    place(
        "jonkoping",
        "Jönköping",
        74460,
        57.7514,
        14.0733,
        Temperature::Measured,
    ),
    place(
        "norrkoping",
        "Norrköping",
        86340,
        58.5828,
        16.147,
        Temperature::Measured,
    ),
    place(
        "orebro",
        "Örebro",
        95130,
        59.2289,
        15.0455,
        Temperature::Measured,
    ),
    place(
        "stockholm",
        "Stockholm",
        97200,
        59.3537,
        17.9513,
        Temperature::Measured,
    ),
    place(
        "karlstad",
        "Karlstad",
        93220,
        59.4446,
        13.3374,
        Temperature::Measured,
    ),
    place(
        "uppsala",
        "Uppsala",
        97510,
        59.8471,
        17.632,
        Temperature::Measured,
    ),
    place(
        "borlange",
        "Borlänge",
        105260,
        60.4294,
        15.5079,
        Temperature::Measured,
    ),
    place(
        "sundsvall",
        "Sundsvall",
        127310,
        62.5246,
        17.441,
        Temperature::Measured,
    ),
    place(
        "ostersund",
        "Östersund",
        134110,
        63.1981,
        14.4869,
        Temperature::Measured,
    ),
    place(
        "umea",
        "Umeå",
        140480,
        63.7931,
        20.28,
        Temperature::Measured,
    ),
    place(
        "kiruna",
        "Kiruna",
        180940,
        67.827,
        20.3387,
        Temperature::Measured,
    ),
    place(
        "arboga",
        "Arboga",
        ESKILSTUNA,
        59.3921,
        15.8546,
        around(15.0),
    ),
    place(
        "kungsor",
        "Kungsör",
        ESKILSTUNA,
        59.4236,
        16.0961,
        around(17.0),
    ),
    place(
        "koping",
        "Köping",
        ESKILSTUNA,
        59.5113,
        16.0137,
        around(15.0),
    ),
    place(
        "vasteras",
        "Västerås",
        ESKILSTUNA,
        59.5972,
        16.6001,
        Temperature::MorningAndEvening(96350),
    ),
    place(
        "hallstahammar",
        "Hallstahammar",
        ESKILSTUNA,
        59.6136,
        16.2292,
        around(31.0),
    ),
    place(
        "surahammar",
        "Surahammar",
        SALA,
        59.7072,
        16.2222,
        around(55.0),
    ),
    place(
        "skinnskatteberg",
        "Skinnskatteberg",
        KLOTEN,
        59.8319,
        15.6936,
        around(106.0),
    ),
    place(
        "sala",
        "Sala",
        SALA,
        59.9093,
        16.6843,
        Temperature::Measured,
    ),
    place(
        "fagersta",
        "Fagersta",
        KLOTEN,
        59.9973,
        15.8095,
        around(100.0),
    ),
    place("norberg", "Norberg", SALA, 60.0833, 15.95, around(135.4)),
];
