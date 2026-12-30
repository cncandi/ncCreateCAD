//! Mendy CAD document model — pure data and math, no rendering, no kernel.

pub mod assembly;
pub mod config;
pub mod define;
pub mod document;
pub mod drawing;
pub mod dynamics;
pub mod equation;
pub mod export;
pub mod extra;
pub mod files;
pub mod hardware;
pub mod import;
pub mod looks;
pub mod motion;
pub mod planes;
pub mod plot;
pub mod profile;
pub mod repair;
pub mod shapes;
pub mod silhouette;
pub mod simulation;
pub mod sketch;
pub mod sketch3d;
pub mod sketch_ops;
pub mod solver;
pub mod spline;
pub mod text;
pub mod units;
pub mod weld;

/// Puts what a document keeps (names of features, the title block) in the
/// language of the interface. Set by the program; without it, English.
pub static SAY: std::sync::OnceLock<fn(&str) -> Option<String>> = std::sync::OnceLock::new();

pub fn say(text: &str) -> String {
    SAY.get().and_then(|f| f(text)).unwrap_or_else(|| text.into())
}

/// Of the words in capitals on a sheet: "SCALE" there is not the command.
pub fn on_sheet(text: &str) -> String {
    SAY.get().and_then(|f| f(&format!("{text} [sheet]"))).unwrap_or_else(|| text.into())
}

/// "Sketch1", in that language.
pub fn numbered(base: &str, n: impl std::fmt::Display) -> String {
    format!("{}{n}", say(base))
}

pub use document::*;
pub use glam::{DMat3, DQuat, DVec2, DVec3};
