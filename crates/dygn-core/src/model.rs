//! What a project contains: the building, how it is used and its installations.

use std::cmp::Ordering;

use serde::{Deserialize, Deserializer, Serialize};

use crate::conduction::Slab;
use crate::solar::Orientation;

/// Refers to something else in the same project.
pub type Id = u32;

/// Which limit for the energy performance figure applies (annex 2, tables 1-3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Level {
    NewNearlyZeroEnergy,
    NewZeroEmission,
    Existing,
}

/// Leaves values out of the file that older versions didn't have, when they change nothing.
#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde calls it with a reference"
)]
fn is_zero(value: &f64) -> bool {
    *value == 0.0
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    /// Older projects did not record the level. Never inherit it from another building.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<Level>,
    pub info: Info,
    pub site: Site,
    pub constructions: Vec<Construction>,
    pub window_types: Vec<WindowType>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shades: Vec<Shade>,
    pub operating_cases: Vec<OperatingCase>,
    pub air_handling_units: Vec<AirHandlingUnit>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub details: Vec<Detail>,
    pub zones: Vec<Zone>,
    pub plant: Plant,
    #[serde(default)]
    pub deductions: Deductions,
    /// `None` when the cost of the energy isn't asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prices: Option<Prices>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prices {
    /// At most one for each carrier.
    pub carriers: Vec<Price>,
    pub sold_electricity_kr_kwh: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Price {
    pub carrier: EnergyCarrier,
    pub energy_kr_kwh: f64,
    /// Each month, for its highest power during an hour.
    pub power_kr_kw_month: f64,
    pub fixed_kr_year: f64,
}

/// What efficient installations save of the air and hot water in typical use. The rules allow it,
/// but give no figures (BFS 2026:9, chapter 1, sections 10 and 17).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Deductions {
    pub outdoor_air_share: f64,
    pub hot_water_share: f64,
    pub reason: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Info {
    pub name: String,
    pub property: String,
    pub number: String,
    pub engineer: String,
    pub company: String,
    pub notes: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ClimateChoice {
    /// A place in the built-in library.
    Library(String),
    /// The path of an EPW file.
    File(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Site {
    pub climate: ClimateChoice,
    pub municipality: String,
    /// Wind at the building as a share of the wind at the weather station.
    pub wind_share: f64,
    pub ground_reflectance: f64,
    pub ground_conductivity_w_mk: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Material {
    pub name: String,
    pub conductivity_w_mk: f64,
    pub density_kg_m3: f64,
    pub specific_heat_j_kgk: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layer {
    pub material: Material,
    pub thickness_m: f64,
    /// The most that pipes or cables cast in the layer give off. `None` without any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heated_w_m2: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Construction {
    pub id: Id,
    pub name: String,
    /// From the outside in.
    pub layers: Vec<Layer>,
    /// Added to the U-value for fasteners and gaps in the insulation.
    pub extra_u_w_m2k: f64,
    pub solar_absorptance: f64,
    /// Air leakage at a pressure difference of 50 Pa.
    pub leakage_50pa_l_sm2: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WindowType {
    pub id: Id,
    pub name: String,
    /// The whole window, frame included.
    pub u_w_m2k: f64,
    /// Share of the sun on the glass that ends up as heat indoors, straight on.
    pub solar_factor: f64,
    pub glazed_share: f64,
    pub shading: Option<Shading>,
    pub leakage_50pa_l_sm2: f64,
}

/// A blind or awning that is lowered when both limits are passed.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shading {
    /// Share of the solar heat that still gets in.
    pub transmitted_share: f64,
    pub above_irradiance_w_m2: f64,
    pub above_indoor_c: f64,
}

/// What is on the other side of a building part.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Exposure {
    Outdoor(Orientation),
    /// Slab on ground: the outer edge of the floor sets how much heat it loses.
    Ground {
        perimeter_m: f64,
    },
    /// Unheated space. 0 is as warm as indoors, 1 as cold as outdoors.
    Unheated {
        reduction: f64,
    },
    /// Inside the zone: stores heat but loses none.
    Internal,
    /// Another zone of the building. The part belongs to both, but is entered in one of them.
    Zone {
        id: Id,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    pub name: String,
    pub construction: Id,
    pub area_m2: f64,
    pub exposure: Exposure,
    /// Height of the middle of the part above the ground.
    pub height_m: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Window {
    pub name: String,
    pub window_type: Id,
    pub area_m2: f64,
    pub orientation: Orientation,
    pub height_m: f64,
    /// Height of what stands along the front of the window, as an angle. The sun is hidden below it
    /// in every direction.
    pub horizon_deg: f64,
    /// What else shades the window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shade: Option<Id>,
    /// The position among the zone's parts of the one whose area the window is a part of. `None`
    /// when that part has been entered without the window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sits_in: Option<usize>,
}

/// What shades a window at some hours and not at others. Several windows can share it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shade {
    pub id: Id,
    pub name: String,
    /// The size of one opening, which a window with an area of several has more of. Only used with
    /// something that sticks out.
    pub opening_width_m: f64,
    pub opening_height_m: f64,
    pub overhang: Option<Overhang>,
    /// Left and right are seen from outside.
    pub left: Option<SideScreen>,
    pub right: Option<SideScreen>,
    pub obstacles: Vec<Obstacle>,
}

/// Eaves, a balcony or the top of a recess.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Overhang {
    /// How far it sticks out from the glass.
    pub depth_m: f64,
    /// From the top of the opening up to it.
    pub distance_m: f64,
    /// How far it goes on past the opening on each side.
    pub past_sides_m: f64,
}

/// A wall, a screen or the side of a recess. It is taken to be so tall that no light comes in over
/// it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SideScreen {
    pub depth_m: f64,
    /// From the side of the opening.
    pub distance_m: f64,
}

/// Something around the building that hides the sun and the sky in some directions.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Obstacle {
    pub name: String,
    /// It reaches clockwise from one direction to the other, seen from the window.
    pub from_deg: f64,
    pub to_deg: f64,
    /// How high it reaches, as an angle.
    pub height_deg: f64,
}

impl Shade {
    pub fn sticks_out(&self) -> bool {
        self.overhang.is_some() || self.left.is_some() || self.right.is_some()
    }

    /// Nobody has said yet what it is.
    pub fn is_empty(&self) -> bool {
        !self.sticks_out() && self.obstacles.is_empty()
    }
}

impl Obstacle {
    /// Whether it stands in a direction from 0 up to 360.
    pub fn is_towards(&self, azimuth_deg: f64) -> bool {
        let is_after = azimuth_deg >= self.from_deg;
        let is_before = azimuth_deg <= self.to_deg;
        if self.from_deg <= self.to_deg {
            is_after && is_before
        } else {
            // Past north.
            is_after || is_before
        }
    }
}

/// A rectangle measured on a drawing. Those of the same thing add up to its area, which then
/// replaces the one that was typed in.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Measure {
    pub of: Measured,
    /// How many there are: a half for a triangle, and less than zero for what is taken away.
    pub count: f64,
    pub width_m: f64,
    pub height_m: f64,
}

/// Parts and windows by their position in the zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Measured {
    Floor,
    Part(usize),
    Window(usize),
}

impl Measure {
    pub fn area_m2(&self) -> f64 {
        self.count * self.width_m * self.height_m
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThermalBridge {
    pub name: String,
    pub psi_w_mk: f64,
    /// For a point, how many there are.
    pub length_m: f64,
    /// The detail that `psi_w_mk` is worked out from. What stands there itself isn't used then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<Id>,
}

impl ThermalBridge {
    pub fn loss_w_k(&self) -> f64 {
        self.psi_w_mk * self.length_m
    }
}

/// How the parts of a building meet, drawn as boxes, to work out the thermal bridge there.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Detail {
    pub id: Id,
    pub name: String,
    /// A point, such as a fastener, is drawn in three dimensions. Otherwise the detail is a line.
    pub is_point: bool,
    /// Whether the areas of the building parts are measured past the ends of floors and inner
    /// walls, or only up to them.
    pub passes_partitions: bool,
    /// Where boxes overlap, the last one counts.
    pub blocks: Vec<DetailBlock>,
    /// What else to take away, such as a floor on the ground, whose U-value isn't in the drawing.
    pub deductions: Vec<Deduction>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DetailBlock {
    pub fill: Fill,
    /// From the left.
    pub x_m: f64,
    pub width_m: f64,
    /// From the bottom.
    pub y_m: f64,
    pub height_m: f64,
    /// From the front. Only for a point.
    pub z_m: f64,
    pub depth_m: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Fill {
    Solid(Material),
    /// Air, with the resistance of the surfaces against it.
    Indoors {
        surface_m2k_w: f64,
    },
    Outdoors {
        surface_m2k_w: f64,
    },
}

/// A U-value and a length, a U-value and an area, or a ψ-value and a length.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Deduction {
    pub name: String,
    pub value: f64,
    pub size: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Category {
    SmallHouse,
    Apartments,
    Office,
    Education,
    Hospital,
    LodgingRestaurant,
    Sports,
    RetailCulture,
    Other,
    /// Worship, industry, workshops and farming. The rules leave them out of the energy and
    /// power figures, but not out of the envelope's (chapter 1, sections 7, 14 and 15).
    NotCounted,
}

/// How a zone is used during some of its hours.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OperatingCase {
    pub id: Id,
    pub name: String,
    pub heat_to_c: f64,
    /// `None` when the zone isn't cooled.
    pub cool_to_c: Option<f64>,
    /// Windows are opened above this. `None` when nobody opens them.
    pub air_out_above_c: Option<f64>,
    /// Electricity for the activity in the building. Becomes heat, but isn't building energy.
    pub activity_electricity_w_m2: f64,
    /// Electricity for the building itself, such as common lighting, that heats the zone.
    pub building_electricity_w_m2: f64,
    pub people_w_m2: f64,
    pub hot_water_w_m2: f64,
    /// Water vapour from people, cooking and washing.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub moisture_g_h_m2: f64,
    /// Share of the full air flow.
    pub ventilation_share: f64,
    /// What people do and wear, to judge how they experience the climate. `None` when it isn't
    /// judged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<Activity>,
}

/// What decides whether a temperature is comfortable (SS-EN ISO 7730).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Activity {
    pub activity_met: f64,
    /// People choose their clothing between these.
    pub lightest_clo: f64,
    pub warmest_clo: f64,
    pub air_speed_m_s: f64,
}

/// Uses another operating case at certain times. Later rules win over earlier ones.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScheduleRule {
    pub operating_case: Id,
    /// Days of the year from 1 to 365, both included. A first day after the last spans New Year.
    pub first_day: u16,
    pub last_day: u16,
    /// From Monday to Sunday.
    pub weekdays: [bool; 7],
    /// Hours of the day from 0 to 24, the last not included.
    pub from_hour: u8,
    pub to_hour: u8,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Zone {
    pub id: Id,
    pub name: String,
    pub category: Category,
    /// Area heated to more than 10 °C, measured to the inside of the envelope.
    pub floor_area_m2: f64,
    pub air_volume_m3: f64,
    /// Of the whole building, which sets the limit for a small house.
    pub storeys: u16,
    pub parts: Vec<Part>,
    pub windows: Vec<Window>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub measures: Vec<Measure>,
    pub thermal_bridges: Vec<ThermalBridge>,
    pub operating_case: Id,
    pub schedule: Vec<ScheduleRule>,
    pub air_handling_unit: Option<Id>,
    pub supply_air_l_s: f64,
    pub exhaust_air_l_s: f64,
    /// Air led here from other zones, such as through a door. It flows all the time.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub air_from: Vec<AirFrom>,
    /// `None` when the air flow only follows the operating case.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boost: Option<Boost>,
    /// `None` when the heating always keeps up.
    pub max_heating_w: Option<f64>,
    pub max_cooling_w: Option<f64>,
    /// How cold the surface is that cools the room. `None` when no water condenses on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooler_surface_c: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub humidifier: Option<Humidifier>,
}

/// Keeps the air in a zone from getting too dry.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Humidifier {
    /// From 0 to 1.
    pub lowest_relative_humidity: f64,
    pub heat: HumidifierHeat,
}

/// Where the heat that evaporates the water comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HumidifierHeat {
    /// Water is boiled with electricity.
    Electricity,
    /// Water evaporates in the air, which the heating system then has to warm again.
    HeatingSystem,
}

/// Fans that speed up when a zone gets warm. Between the two temperatures the flow rises evenly,
/// from that of the operating case. Fans that the operating case has stopped stay still.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Boost {
    /// The largest flow, as a share of the full air flow of the zone.
    pub largest_share: f64,
    pub from_c: f64,
    pub to_c: f64,
}

/// Air that a zone gets from another. Two zones that mix their air each get some of the other's.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AirFrom {
    pub zone: Id,
    pub flow_l_s: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AirHandlingUnit {
    pub id: Id,
    pub name: String,
    /// The most of the supply air that is taken from the rooms instead of from outdoors.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub recirculated_share: f64,
    /// Whether that share is kept in mild weather too, instead of letting in more outdoor air. Set
    /// for typical use, as the rules decide the outdoor air flow. No project has it.
    #[serde(skip)]
    pub holds_outdoor_air: bool,
    /// Temperature efficiency of the heat recovery, `None` without one.
    pub heat_recovery: Option<f64>,
    /// Moisture efficiency of the heat recovery. 0 for a plate exchanger.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub moisture_recovery: f64,
    /// The recovery is held back so that exhaust air never leaves colder than this.
    pub coldest_exhaust_c: f64,
    /// The heating coil warms the supply air to this. `None` without a coil.
    pub heat_supply_to_c: Option<f64>,
    pub cool_supply_to_c: Option<f64>,
    /// How cold the cooling coil is. `None` when no water condenses on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coil_surface_c: Option<f64>,
    /// Specific fan power for each air stream.
    pub supply_fan_kw_per_m3_s: f64,
    pub exhaust_fan_kw_per_m3_s: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum EnergyCarrier {
    Electricity,
    DistrictHeating,
    DistrictCooling,
    RenewableFuel,
    FossilFuel,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum HeatSource {
    /// From outdoor air, whose temperature follows the weather.
    OutdoorAir,
    /// From boreholes or ground loops. The temperature is steady, unless the plant tells how its
    /// boreholes are made.
    Ground { brine_c: f64 },
    /// From the exhaust air, never cooled below the given temperature.
    ExhaustAir { coldest_c: f64 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeatPump {
    pub source: HeatSource,
    /// Heat output and coefficient of performance at the rated temperatures.
    pub rated_heat_w: f64,
    pub rated_cop: f64,
    pub rated_source_c: f64,
    pub rated_supply_c: f64,
    pub makes_hot_water: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Boiler {
    pub carrier: EnergyCarrier,
    /// Heat delivered per unit of bought energy.
    pub efficiency: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum CoolingSource {
    Chiller {
        cop: f64,
        /// Where the figure applies. `None` when it is the mean of the year.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rated: Option<ChillerRating>,
    },
    DistrictCooling,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChillerRating {
    pub outdoor_c: f64,
    /// The water that leaves the chiller.
    pub water_c: f64,
}

/// Cooling without a compressor, used before the cooling source.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FreeCooling {
    pub source: FreeCoolingSource,
    pub max_power_w: f64,
    /// The source cools for as long as it is colder than this.
    pub warmest_source_c: f64,
    /// Cooling for each unit of electricity to pumps and fans.
    pub cop: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FreeCoolingSource {
    OutdoorAir,
    /// Leads the heat of the building down into the boreholes.
    Boreholes,
}

/// Boreholes in even rows, with the same heat taken from each.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Boreholes {
    pub rows: u16,
    pub per_row: u16,
    pub spacing_m: f64,
    /// Of each borehole, below the water table.
    pub depth_m: f64,
    /// Of the ground before anything was taken from it, as a mean over the depth.
    pub undisturbed_c: f64,
    pub conductivity_w_mk: f64,
    /// Between the fluid and the wall of the borehole.
    pub resistance_mk_w: f64,
    /// The year that is calculated, counted from when the boreholes were taken into use.
    pub years_in_use: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SolarCollector {
    pub area_m2: f64,
    pub orientation: Orientation,
    pub zero_loss_efficiency: f64,
    pub loss_w_m2k: f64,
    pub tank_l: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SolarCells {
    pub peak_power_w: f64,
    pub orientation: Orientation,
    /// Everything lost between the cells' rating and the socket.
    pub performance_ratio: f64,
}

/// Keeps solar electricity that nobody needs at the moment.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Battery {
    /// What can be used between full and empty.
    pub capacity_wh: f64,
    pub max_power_w: f64,
    /// What comes out for each unit put in.
    pub efficiency: f64,
}

/// Older projects have at most one of what there now can be several of.
fn one_or_several<'de, D, T>(from: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Stored<T> {
        Several(Vec<T>),
        One(Option<T>),
    }
    Ok(match Stored::deserialize(from)? {
        Stored::Several(all) => all,
        Stored::One(one) => one.into_iter().collect(),
    })
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plant {
    /// Used in this order, each up to its capacity.
    #[serde(default, alias = "heat_pump", deserialize_with = "one_or_several")]
    pub heat_pumps: Vec<HeatPump>,
    /// What the ground heat pumps and the free cooling have in common.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boreholes: Option<Boreholes>,
    /// Covers what the heat pumps don't.
    pub boiler: Boiler,
    /// Covers what the free cooling doesn't.
    pub cooling: Option<CoolingSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub free_cooling: Option<FreeCooling>,
    /// Water temperature to the heating system on the coldest day and at 20 °C outdoors.
    pub supply_c_coldest: f64,
    pub supply_c_warmest: f64,
    pub hot_water_c: f64,
    /// Heat lost all year from hot water circulation, and the share of it that heats the zones.
    pub circulation_loss_w: f64,
    pub circulation_loss_useful_share: f64,
    /// Electricity for pumps and controls, all year.
    pub auxiliary_electricity_w: f64,
    pub solar_collector: Option<SolarCollector>,
    #[serde(default, deserialize_with = "one_or_several")]
    pub solar_cells: Vec<SolarCells>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub battery: Option<Battery>,
}

impl Layer {
    pub fn slab(&self) -> Slab {
        Slab {
            thickness_m: self.thickness_m,
            conductivity_w_mk: self.material.conductivity_w_mk,
            density_kg_m3: self.material.density_kg_m3,
            specific_heat_j_kgk: self.material.specific_heat_j_kgk,
            full_heat_w_m2: self.heated_w_m2.unwrap_or(0.0),
        }
    }
}

impl Construction {
    /// The most that pipes and cables in its layers give off, W/m².
    pub fn full_heat_w_m2(&self) -> f64 {
        self.layers
            .iter()
            .filter_map(|layer| layer.heated_w_m2)
            .sum()
    }

    pub fn slabs(&self) -> Vec<Slab> {
        self.layers.iter().map(Layer::slab).collect()
    }
}

impl AirHandlingUnit {
    /// How cold the cooling coil is, when there is one and water condenses on it.
    pub fn condensing_c(&self) -> Option<f64> {
        self.cool_supply_to_c.and(self.coil_surface_c)
    }
}

impl ScheduleRule {
    /// `day` counts from 0 for 1 January, `weekday` from 0 for Monday.
    pub fn applies(&self, day: u16, weekday: usize, hour: u8) -> bool {
        let day = day + 1;
        let in_period = if self.first_day <= self.last_day {
            (self.first_day..=self.last_day).contains(&day)
        } else {
            day >= self.first_day || day <= self.last_day
        };
        in_period
            && self.weekdays.get(weekday).copied().unwrap_or(false)
            && (self.from_hour..self.to_hour).contains(&hour)
    }
}

/// Where a row ends up when the one at `removed` goes away.
fn position_after(removed: usize, position: usize) -> Option<usize> {
    match position.cmp(&removed) {
        Ordering::Less => Some(position),
        Ordering::Equal => None,
        Ordering::Greater => Some(position - 1),
    }
}

impl Zone {
    /// The operating cases that the zone can be in.
    pub fn case_ids(&self) -> impl Iterator<Item = Id> + '_ {
        let scheduled = self.schedule.iter().map(|rule| rule.operating_case);
        std::iter::once(self.operating_case).chain(scheduled)
    }

    pub fn is_measured(&self, what: Measured) -> bool {
        self.measures.iter().any(|measure| measure.of == what)
    }

    /// The area that the measurements of something give together, when it has any.
    pub fn measured_area_m2(&self, what: Measured) -> Option<f64> {
        let areas = self.measures.iter().filter(|m| m.of == what);
        self.is_measured(what)
            .then(|| areas.map(Measure::area_m2).sum())
    }

    /// Removes a part with its measurements. The windows in it stay, but sit in no part.
    pub fn remove_part(&mut self, index: usize) {
        self.parts.remove(index);
        for window in &mut self.windows {
            window.sits_in = window.sits_in.and_then(|part| position_after(index, part));
        }
        self.keep_measures(|of| match of {
            Measured::Part(part) => position_after(index, part).map(Measured::Part),
            Measured::Floor | Measured::Window(_) => Some(of),
        });
    }

    /// Removes a window with its measurements.
    pub fn remove_window(&mut self, index: usize) {
        self.windows.remove(index);
        self.keep_measures(|of| match of {
            Measured::Window(window) => position_after(index, window).map(Measured::Window),
            Measured::Floor | Measured::Part(_) => Some(of),
        });
    }

    fn keep_measures(&mut self, new_place: impl Fn(Measured) -> Option<Measured>) {
        self.measures.retain_mut(|measure| {
            let place = new_place(measure.of);
            measure.of = place.unwrap_or(measure.of);
            place.is_some()
        });
    }

    /// Count the hours of each actual case, including overrides, before weighting the loads.
    pub(crate) fn mean_building_electricity_w_m2(&self, project: &Project) -> f64 {
        let mut hours = std::collections::BTreeMap::new();
        for hour in 0..crate::HOURS_PER_YEAR {
            *hours.entry(self.case_at(hour)).or_insert(0_u32) += 1;
        }
        hours
            .into_iter()
            .filter_map(|(id, count)| {
                let case = project.operating_case(id)?;
                Some(case.building_electricity_w_m2 * f64::from(count))
            })
            .sum::<f64>()
            / crate::HOURS_PER_YEAR as f64
    }

    /// The operating case for an hour of the typical year, which starts on a Monday.
    pub fn case_at(&self, hour_of_year: usize) -> Id {
        self.case_on(hour_of_year / 24 % 7, hour_of_year)
    }

    /// The operating case for an hour of a year where that day is this weekday, from 0 for Monday.
    pub fn case_on(&self, weekday: usize, hour_of_year: usize) -> Id {
        let day = (hour_of_year / 24) as u16;
        let hour = (hour_of_year % 24) as u8;
        self.schedule
            .iter()
            .rev()
            .find(|rule| rule.applies(day, weekday, hour))
            .map_or(self.operating_case, |rule| rule.operating_case)
    }
}

impl Project {
    /// Whether the results depend on how humid it is outdoors.
    pub fn needs_humidity(&self) -> bool {
        let zones = self.zones.iter();
        let mut damp = zones.map(|z| z.cooler_surface_c.is_some() || z.humidifier.is_some());
        let mut coils = self.air_handling_units.iter();
        let mut cases = self.zones.iter().flat_map(|zone| self.cases_of(zone));
        damp.any(|is_damp| is_damp)
            || coils.any(|unit| unit.condensing_c().is_some())
            || cases.any(|case| case.activity.is_some())
    }

    pub fn construction(&self, id: Id) -> Option<&Construction> {
        self.constructions.iter().find(|c| c.id == id)
    }

    pub fn window_type(&self, id: Id) -> Option<&WindowType> {
        self.window_types.iter().find(|w| w.id == id)
    }

    pub fn shade(&self, id: Id) -> Option<&Shade> {
        self.shades.iter().find(|s| s.id == id)
    }

    pub fn operating_case(&self, id: Id) -> Option<&OperatingCase> {
        self.operating_cases.iter().find(|c| c.id == id)
    }

    /// The operating cases that a zone can be in.
    pub fn cases_of<'a>(&'a self, zone: &'a Zone) -> impl Iterator<Item = &'a OperatingCase> {
        zone.case_ids().filter_map(|id| self.operating_case(id))
    }

    pub fn detail(&self, id: Id) -> Option<&Detail> {
        self.details.iter().find(|d| d.id == id)
    }

    pub fn air_handling_unit(&self, id: Id) -> Option<&AirHandlingUnit> {
        self.air_handling_units.iter().find(|a| a.id == id)
    }

    /// The place of a zone among the zones.
    pub fn zone_index(&self, id: Id) -> Option<usize> {
        self.zones.iter().position(|z| z.id == id)
    }

    pub fn floor_area_m2(&self) -> f64 {
        let sum: f64 = self.zones.iter().map(|z| z.floor_area_m2).sum();
        // Areas such as 10.2 + 21.9 + 17.9 must reach a limit of 50 exactly.
        (sum * 1e6).round() / 1e6
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(first_day: u16, last_day: u16) -> ScheduleRule {
        ScheduleRule {
            operating_case: 2,
            first_day,
            last_day,
            weekdays: [true, true, true, true, true, false, false],
            from_hour: 8,
            to_hour: 17,
        }
    }

    #[test]
    fn a_rule_applies_within_its_days_weekdays_and_hours() {
        let rule = rule(1, 31);
        assert!(rule.applies(0, 0, 8));
        assert!(rule.applies(30, 0, 16));
        assert!(!rule.applies(31, 0, 8), "after the last day");
        assert!(!rule.applies(0, 5, 8), "on a Saturday");
        assert!(!rule.applies(0, 0, 7), "before the first hour");
        assert!(!rule.applies(0, 0, 17), "the last hour is not included");
    }

    #[test]
    fn a_period_can_span_new_year() {
        let rule = rule(350, 10);
        assert!(rule.applies(349, 0, 8));
        assert!(rule.applies(9, 0, 8));
        assert!(!rule.applies(100, 0, 8));
    }
}
