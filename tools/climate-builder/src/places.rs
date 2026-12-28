/// A place in the climate library and the SMHI station that describes it.
pub struct Place {
    pub id: &'static str,
    pub name: &'static str,
    pub station: u32,
    pub latitude_deg: f64,
    pub longitude_deg: f64,
}

const fn place(
    id: &'static str,
    name: &'static str,
    station: u32,
    latitude_deg: f64,
    longitude_deg: f64,
) -> Place {
    Place {
        id,
        name,
        station,
        latitude_deg,
        longitude_deg,
    }
}

/// Stations that report temperature and wind every hour.
pub const PLACES: [Place; 16] = [
    place("malmo", "Malmö", 52350, 55.5715, 13.0708),
    place("vaxjo", "Växjö", 64510, 56.8463, 14.8296),
    place("kalmar", "Kalmar", 66420, 56.6784, 16.2922),
    place("visby", "Visby", 78400, 57.6678, 18.3516),
    place("goteborg", "Göteborg", 71420, 57.7156, 11.9924),
    place("jonkoping", "Jönköping", 74460, 57.7514, 14.0733),
    place("norrkoping", "Norrköping", 86340, 58.5828, 16.1470),
    place("orebro", "Örebro", 95130, 59.2289, 15.0455),
    place("stockholm", "Stockholm", 97200, 59.3537, 17.9513),
    place("karlstad", "Karlstad", 93220, 59.4446, 13.3374),
    place("uppsala", "Uppsala", 97510, 59.8471, 17.6320),
    place("borlange", "Borlänge", 105260, 60.4294, 15.5079),
    place("sundsvall", "Sundsvall", 127310, 62.5246, 17.4410),
    place("ostersund", "Östersund", 134110, 63.1981, 14.4869),
    place("umea", "Umeå", 140480, 63.7931, 20.2800),
    place("kiruna", "Kiruna", 180940, 67.8270, 20.3387),
];
