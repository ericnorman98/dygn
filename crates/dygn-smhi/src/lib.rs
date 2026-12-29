//! Weather from SMHI's open data. The climate library is built from it, and the program fetches
//! single years with it, to compare a calculation with measured use.

mod client;
pub mod humidity;
pub mod series;
mod stations;
pub mod year;

pub use client::{Client, Observation, Position, Radiation, SmhiError, Station};
pub use series::{Hour, Series};
pub use stations::Month;
