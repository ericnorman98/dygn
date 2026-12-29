//! Dygn's interface: input on the left, the page in the middle, key figures on the right.

#![recursion_limit = "256"]

extern crate gpui_kit as gpui;

// rust-i18n reads the file at compile time but does not tell Cargo to watch it.
const _: &str = include_str!("../locales/sv.yml");
rust_i18n::i18n!("locales", fallback = "sv");

mod app;
mod charts;
mod detail;
mod export;
mod fields;
mod figures;
mod flows;
mod form;
mod format;
mod lists;
mod nav;
mod pages;
mod recovery;
mod results;
mod session;
mod text;
mod theme;

pub use app::{ExportReport, FetchYear, Find, MainWindow, NewProject, init, window_options};
pub use nav::{List, Page, Target, ZonePart};
pub use recovery::folder as recovery_folder;
pub use session::{Session, Status};
pub use text::tr;
pub use theme::toggle as toggle_theme;
