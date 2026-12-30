//! A starting point for new projects: common materials, building parts and an example house.
//!
//! The values are generic ones for each kind of product (SS-EN ISO 10456 and textbook values).
//! A real project replaces them with the declared values of the products used.

use crate::model::{
    AirHandlingUnit, Boiler, Category, ClimateChoice, Construction, CoolingSource, Deductions,
    Detail, DetailBlock, EnergyCarrier, Exposure, Fill, HeatPump, HeatSource, Id, Info, Layer,
    Level, Material, OperatingCase, Part, Plant, Project, ScheduleRule, Shading, Site,
    ThermalBridge, Window, WindowType, Zone,
};
use crate::solar::Orientation;

/// Name, conductivity (W/mK), density (kg/m³) and specific heat (J/kgK).
const MATERIALS: &[(&str, f64, f64, f64)] = &[
    ("Betong", 1.7, 2300.0, 1000.0),
    ("Lättbetong", 0.12, 500.0, 1000.0),
    ("Lättklinkerblock", 0.21, 650.0, 1000.0),
    ("Tegel", 0.6, 1500.0, 1000.0),
    ("Puts", 1.0, 1800.0, 1000.0),
    ("Furu och gran", 0.13, 500.0, 1600.0),
    ("Massivträ", 0.12, 470.0, 1600.0),
    ("Plywood", 0.13, 500.0, 1600.0),
    ("Spånskiva", 0.14, 650.0, 1700.0),
    ("Gipsskiva", 0.25, 700.0, 1000.0),
    ("Mineralull 33", 0.033, 40.0, 1030.0),
    ("Mineralull 36", 0.036, 25.0, 1030.0),
    ("Mineralull 36 med träreglar cc 600", 0.044, 60.0, 1100.0),
    ("Cellulosa, lösfylld", 0.039, 45.0, 1600.0),
    ("Träfiberisolering", 0.038, 50.0, 2100.0),
    ("Cellplast EPS", 0.036, 20.0, 1450.0),
    ("Cellplast XPS", 0.035, 33.0, 1450.0),
    ("PIR", 0.023, 32.0, 1400.0),
    ("Cellglas", 0.041, 115.0, 1000.0),
    ("Luftspalt 25 mm, oventilerad", 0.139, 0.0, 0.0),
    ("Stål", 50.0, 7800.0, 450.0),
    ("Rostfritt stål", 17.0, 7900.0, 500.0),
    ("Aluminium", 160.0, 2800.0, 880.0),
    ("Makadam", 2.0, 1800.0, 1000.0),
    ("Klinker", 1.3, 2300.0, 840.0),
    ("Mark av sand eller grus", 2.0, 2000.0, 1000.0),
    ("Mark av lera eller silt", 1.5, 1500.0, 2000.0),
];

pub fn materials() -> Vec<Material> {
    MATERIALS
        .iter()
        .map(
            |(name, conductivity_w_mk, density_kg_m3, specific_heat_j_kgk)| Material {
                name: (*name).to_owned(),
                conductivity_w_mk: *conductivity_w_mk,
                density_kg_m3: *density_kg_m3,
                specific_heat_j_kgk: *specific_heat_j_kgk,
            },
        )
        .collect()
}

fn layers(list: &[(&str, f64)]) -> Vec<Layer> {
    let all = materials();
    list.iter()
        .filter_map(|(name, thickness_m)| {
            let material = all.iter().find(|m| m.name == *name)?.clone();
            Some(Layer {
                heated_w_m2: None,
                material,
                thickness_m: *thickness_m,
            })
        })
        .collect()
}

fn construction(id: Id, name: &str, list: &[(&str, f64)]) -> Construction {
    Construction {
        id,
        name: name.to_owned(),
        layers: layers(list),
        extra_u_w_m2k: 0.005,
        solar_absorptance: 0.6,
        leakage_50pa_l_sm2: 0.3,
    }
}

pub fn constructions() -> Vec<Construction> {
    vec![
        construction(
            1,
            "Yttervägg, träregel 290",
            &[
                ("Mineralull 33", 0.05),
                ("Mineralull 36 med träreglar cc 600", 0.195),
                ("Mineralull 36 med träreglar cc 600", 0.045),
                ("Gipsskiva", 0.013),
            ],
        ),
        construction(
            2,
            "Yttervägg, betong",
            &[("Puts", 0.01), ("Mineralull 33", 0.2), ("Betong", 0.15)],
        ),
        construction(
            3,
            "Vindsbjälklag, lösull 500",
            &[
                ("Cellulosa, lösfylld", 0.5),
                ("Furu och gran", 0.028),
                ("Gipsskiva", 0.013),
            ],
        ),
        construction(
            4,
            "Platta på mark, 300 cellplast",
            &[
                ("Cellplast EPS", 0.3),
                ("Betong", 0.1),
                ("Furu och gran", 0.014),
            ],
        ),
        construction(
            5,
            "Innervägg, gips",
            &[
                ("Gipsskiva", 0.013),
                ("Mineralull 36 med träreglar cc 600", 0.07),
                ("Gipsskiva", 0.013),
            ],
        ),
        construction(
            6,
            "Mellanbjälklag, trä",
            &[
                ("Gipsskiva", 0.013),
                ("Mineralull 36 med träreglar cc 600", 0.22),
                ("Spånskiva", 0.022),
                ("Furu och gran", 0.014),
            ],
        ),
        construction(7, "Mellanbjälklag, betong", &[("Betong", 0.25)]),
    ]
}

pub fn window_types() -> Vec<WindowType> {
    let window = |id, name: &str, u_w_m2k, solar_factor, glazed_share, shading| WindowType {
        id,
        name: name.to_owned(),
        u_w_m2k,
        solar_factor,
        glazed_share,
        shading,
        leakage_50pa_l_sm2: 0.6,
    };
    let blind = Shading {
        transmitted_share: 0.35,
        above_irradiance_w_m2: 200.0,
        above_indoor_c: 23.0,
    };
    vec![
        window(1, "Fönster, 3-glas energi", 0.9, 0.5, 0.75, None),
        window(
            2,
            "Fönster, 3-glas med utvändig screen",
            0.9,
            0.5,
            0.75,
            Some(blind),
        ),
        window(3, "Fönster, 2-glas äldre", 2.7, 0.75, 0.7, None),
        window(4, "Ytterdörr, isolerad", 1.0, 0.0, 0.0, None),
    ]
}

pub fn operating_cases() -> Vec<OperatingCase> {
    vec![
        OperatingCase {
            id: 1,
            name: "Boende".to_owned(),
            heat_to_c: 21.0,
            cool_to_c: None,
            air_out_above_c: Some(24.0),
            activity_electricity_w_m2: 2.6,
            building_electricity_w_m2: 0.0,
            people_w_m2: 1.1,
            hot_water_w_m2: 2.3,
            moisture_g_h_m2: 0.0,
            activity: None,
            ventilation_share: 1.0,
        },
        OperatingCase {
            id: 2,
            name: "Kontor, arbetstid".to_owned(),
            heat_to_c: 21.0,
            cool_to_c: Some(24.0),
            air_out_above_c: None,
            activity_electricity_w_m2: 10.0,
            building_electricity_w_m2: 1.5,
            people_w_m2: 4.0,
            hot_water_w_m2: 0.8,
            moisture_g_h_m2: 0.0,
            activity: None,
            ventilation_share: 1.0,
        },
        OperatingCase {
            id: 3,
            name: "Kontor, övrig tid".to_owned(),
            heat_to_c: 20.0,
            cool_to_c: None,
            air_out_above_c: None,
            activity_electricity_w_m2: 1.5,
            building_electricity_w_m2: 0.3,
            people_w_m2: 0.0,
            hot_water_w_m2: 0.1,
            moisture_g_h_m2: 0.0,
            activity: None,
            ventilation_share: 0.2,
        },
    ]
}

pub fn air_handling_units() -> Vec<AirHandlingUnit> {
    /// A plate exchanger freezes when the exhaust air does.
    const PLATE_C: f64 = 1.0;
    /// A rotary one hardly before -20 °C outdoors, when it cools the exhaust air to about this.
    /// Grønbæk and Jenssen (2011), Frostsikker varmegjenvinning, osti.gov/etdeweb/biblio/1008065
    const ROTARY_C: f64 = -12.0;
    let unit = |id, name: &str, recovery: Option<(f64, f64)>, heat_supply_to_c, fans: [f64; 2]| {
        AirHandlingUnit {
            id,
            name: name.to_owned(),
            recirculated_share: 0.0,
            holds_outdoor_air: false,
            heat_recovery: recovery.map(|(share, _)| share),
            moisture_recovery: 0.0,
            coldest_exhaust_c: recovery.map_or(PLATE_C, |(_, coldest_c)| coldest_c),
            heat_supply_to_c,
            cool_supply_to_c: None,
            coil_surface_c: None,
            supply_fan_kw_per_m3_s: fans[0],
            exhaust_fan_kw_per_m3_s: fans[1],
        }
    };
    vec![
        unit(
            1,
            "FTX, roterande växlare",
            Some((0.82, ROTARY_C)),
            Some(17.0),
            [0.75; 2],
        ),
        unit(
            2,
            "FTX, plattväxlare",
            Some((0.75, PLATE_C)),
            Some(17.0),
            [0.8; 2],
        ),
        unit(3, "Frånluft", None, None, [0.0, 0.6]),
    ]
}

fn wall(azimuth_deg: f64) -> Orientation {
    Orientation {
        azimuth_deg,
        tilt_deg: 90.0,
    }
}

/// A concrete floor that goes into the insulation of an outer wall, to start a drawing from.
pub fn detail() -> Detail {
    let block = |fill, [x_m, width_m, y_m, height_m]: [f64; 4]| DetailBlock {
        fill,
        x_m,
        width_m,
        y_m,
        height_m,
        z_m: 0.0,
        depth_m: 1.0,
    };
    let all = materials();
    let solid = |name: &str, place| {
        let material = all.iter().find(|material| material.name == name)?;
        Some(block(Fill::Solid(material.clone()), place))
    };
    let outdoors = Fill::Outdoors {
        surface_m2k_w: 0.04,
    };
    let indoors = Fill::Indoors {
        surface_m2k_w: 0.13,
    };
    Detail {
        id: 1,
        name: "Bjälklagskant i yttervägg".to_owned(),
        is_point: false,
        passes_partitions: true,
        blocks: [
            Some(block(outdoors, [0.0, 0.1, 0.0, 2.2])),
            solid("Mineralull 36", [0.1, 0.2, 0.0, 2.2]),
            solid("Betong", [0.3, 0.15, 0.0, 2.2]),
            Some(block(indoors, [0.45, 1.0, 0.0, 2.2])),
            solid("Betong", [0.2, 1.25, 1.0, 0.2]),
        ]
        .into_iter()
        .flatten()
        .collect(),
        deductions: Vec::new(),
    }
}

/// A made-up two-storey house of 160 m², 10 x 8 m, with a ground source heat pump.
pub fn example_house() -> Project {
    let part = |name: &str, construction, area_m2, exposure, height_m| Part {
        name: name.to_owned(),
        construction,
        area_m2,
        exposure,
        height_m,
    };
    let window = |name: &str, window_type, area_m2, azimuth_deg| Window {
        name: name.to_owned(),
        window_type,
        area_m2,
        orientation: wall(azimuth_deg),
        height_m: 2.5,
        horizon_deg: 10.0,
        shade: None,
        sits_in: None,
    };
    let bridge = |name: &str, psi_w_mk, length_m| ThermalBridge {
        name: name.to_owned(),
        psi_w_mk,
        detail: None,
        length_m,
    };
    let zone = Zone {
        id: 1,
        name: "Bostad".to_owned(),
        category: Category::SmallHouse,
        floor_area_m2: 160.0,
        air_volume_m3: 390.0,
        storeys: 2,
        parts: vec![
            part("Vägg söder", 1, 38.0, Exposure::Outdoor(wall(180.0)), 2.6),
            part("Vägg norr", 1, 46.0, Exposure::Outdoor(wall(0.0)), 2.6),
            part("Vägg öster", 1, 36.6, Exposure::Outdoor(wall(90.0)), 2.6),
            part("Vägg väster", 1, 34.6, Exposure::Outdoor(wall(270.0)), 2.6),
            part(
                "Vindsbjälklag",
                3,
                80.0,
                Exposure::Outdoor(Orientation {
                    azimuth_deg: 180.0,
                    tilt_deg: 0.0,
                }),
                5.2,
            ),
            part(
                "Platta på mark",
                4,
                80.0,
                Exposure::Ground { perimeter_m: 36.0 },
                0.0,
            ),
            part("Mellanbjälklag", 6, 76.0, Exposure::Internal, 2.6),
            part("Innerväggar", 5, 90.0, Exposure::Internal, 2.6),
        ],
        windows: vec![
            window("Fönster söder", 1, 14.0, 180.0),
            window("Fönster norr", 1, 4.0, 0.0),
            window("Fönster öster", 1, 5.0, 90.0),
            window("Fönster väster", 1, 7.0, 270.0),
            window("Entrédörr", 4, 2.0, 0.0),
        ],
        thermal_bridges: vec![
            bridge("Kantbalk", 0.12, 36.0),
            bridge("Mellanbjälklag", 0.05, 36.0),
            bridge("Takfot", 0.04, 36.0),
            bridge("Fönster och dörrar", 0.03, 84.0),
            bridge("Ytterhörn", 0.04, 20.8),
        ],
        operating_case: 1,
        schedule: Vec::new(),
        air_handling_unit: Some(1),
        supply_air_l_s: 54.0,
        exhaust_air_l_s: 56.0,
        air_from: Vec::new(),
        measures: Vec::new(),
        boost: None,
        max_heating_w: None,
        max_cooling_w: None,
        cooler_surface_c: None,
        humidifier: None,
    };
    Project {
        level: Some(Level::NewNearlyZeroEnergy),
        info: Info {
            name: "Exempelvilla".to_owned(),
            ..Info::default()
        },
        site: Site {
            climate: ClimateChoice::Library("goteborg".to_owned()),
            municipality: "Göteborg".to_owned(),
            wind_share: 0.6,
            ground_reflectance: 0.2,
            ground_conductivity_w_mk: 2.0,
        },
        constructions: constructions(),
        window_types: window_types(),
        shades: Vec::new(),
        operating_cases: operating_cases(),
        air_handling_units: air_handling_units(),
        details: Vec::new(),
        zones: vec![zone],
        deductions: Deductions::default(),
        prices: None,
        plant: Plant {
            heat_pumps: vec![HeatPump {
                source: HeatSource::Ground { brine_c: 0.0 },
                rated_heat_w: 5000.0,
                rated_cop: 4.5,
                rated_source_c: 0.0,
                rated_supply_c: 35.0,
                makes_hot_water: true,
            }],
            boreholes: None,
            boiler: Boiler {
                carrier: EnergyCarrier::Electricity,
                efficiency: 1.0,
            },
            cooling: None,
            free_cooling: None,
            supply_c_coldest: 38.0,
            supply_c_warmest: 24.0,
            hot_water_c: 55.0,
            circulation_loss_w: 40.0,
            circulation_loss_useful_share: 0.5,
            auxiliary_electricity_w: 30.0,
            solar_collector: None,
            solar_cells: Vec::new(),
            battery: None,
        },
    }
}

/// What a new project can start from. Only the example has a building in it. The others have the
/// systems and the use of their kind, and a zone without surfaces: sizes are never made up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    Example,
    House,
    Apartments,
    Office,
}

impl Start {
    pub const ALL: [Self; 4] = [Self::House, Self::Apartments, Self::Office, Self::Example];

    pub fn project(self) -> Project {
        let mut project = example_house();
        if self == Self::Example {
            return project;
        }
        project.info = Info::default();
        let zone = &mut project.zones[0];
        zone.floor_area_m2 = 0.0;
        zone.air_volume_m3 = 0.0;
        zone.storeys = 1;
        zone.supply_air_l_s = 0.0;
        zone.exhaust_air_l_s = 0.0;
        zone.parts.clear();
        zone.windows.clear();
        zone.thermal_bridges.clear();
        if self == Self::House {
            return project;
        }
        project.plant.heat_pumps.clear();
        project.plant.boiler.carrier = EnergyCarrier::DistrictHeating;
        zone.category = Category::Apartments;
        if self == Self::Office {
            zone.name = "Kontor".to_owned();
            zone.category = Category::Office;
            // The office is used on weekdays and rests the other hours.
            zone.operating_case = 3;
            zone.schedule.push(ScheduleRule {
                operating_case: 2,
                first_day: 1,
                last_day: 365,
                weekdays: [true, true, true, true, true, false, false],
                from_hour: 8,
                to_hour: 17,
            });
            project.plant.cooling = Some(CoolingSource::DistrictCooling);
        }
        project
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validate::{Problem, validate};

    #[test]
    fn everything_in_the_library_is_valid() {
        assert_eq!(validate(&example_house()), []);
    }

    #[test]
    fn a_new_project_only_lacks_the_sizes_of_the_building() {
        for start in Start::ALL {
            let mut project = start.project();
            let found = validate(&project)
                .into_iter()
                .map(|finding| finding.problem);
            let sizes = ["floor_area", "air_volume"].map(Problem::Missing);
            let expected = if start == Start::Example {
                &[][..]
            } else {
                &sizes
            };
            assert_eq!(found.collect::<Vec<_>>(), expected, "{start:?}");
            let example = example_house().zones.remove(0);
            let zone = &mut project.zones[0];
            zone.floor_area_m2 = example.floor_area_m2;
            zone.air_volume_m3 = example.air_volume_m3;
            zone.parts = example.parts;
            assert_eq!(validate(&project), [], "{start:?}");
        }
    }

    #[test]
    fn no_layer_is_lost_to_a_misspelled_material() {
        let counts: Vec<usize> = constructions().iter().map(|c| c.layers.len()).collect();
        assert_eq!(counts, [4, 3, 3, 3, 3, 4, 1]);
    }
}
