//! Dygn's interface: input on the left, the page in the middle, key figures on the right.

#![recursion_limit = "256"]

extern crate gpui_kit as gpui;

rust_i18n::i18n!("locales", fallback = "sv");

mod app;
mod charts;
mod export;
mod fields;
mod figures;
mod flows;
mod form;
mod format;
mod lists;
mod nav;
mod pages;
mod results;
mod session;
mod text;
mod theme;

pub use app::{ExportReport, MainWindow, init, window_options};
pub use nav::{List, Page};
pub use session::Status;
pub use theme::toggle as toggle_theme;
