//! Game Progress, layers 1 and 2: where an installed Steam game keeps its saves (from the
//! save-places manifest, with Windows paths placed in the game's Proton prefix) and what each
//! session changed in them (sizes and modification times only). Nothing is written to a save.

pub mod engine;
pub mod folder;
pub mod manifest;
mod owned;
pub mod pattern;
pub mod places;
pub mod protocol;
pub mod reach;
pub mod signals;
pub mod steam_library;
pub mod vdf;
mod windows;
pub mod yaml;

pub use engine::GameProgress;
