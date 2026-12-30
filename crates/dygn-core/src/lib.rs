//! Energy calculation for buildings, hour by hour over a typical year.
//!
//! Times are Swedish standard time (UTC+1) all year. Hour 0 is 1 January 00:00, and every value
//! describes the hour centred on its time.

pub mod airflow;
mod boreholes;
pub mod climate;
pub mod comfort;
pub mod compliance;
pub mod conduction;
mod conduction_grid;
pub mod costs;
pub mod details;
pub mod doubts;
pub mod file;
pub mod ground;
pub mod library;
pub mod model;
pub mod moist_air;
mod moisture;
pub mod resolve;
pub mod results;
pub mod shade;
pub mod simulate;
pub mod solar;
pub mod systems;
pub mod validate;

/// Hours in the typical year, which never has a leap day.
pub const HOURS_PER_YEAR: usize = 8760;
pub const MONTH_DAYS: [usize; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
pub const SECONDS_PER_HOUR: f64 = 3600.0;
