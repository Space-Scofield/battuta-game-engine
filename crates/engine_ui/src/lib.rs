//! # engine_ui
//!
//! Interfaz inmediata con `egui`: barra de control temporal, inspector de
//! provincias/países y modos de mapa. La UI **nunca** muta la simulación:
//! lee snapshots y devuelve [`UiAction`]s que la aplicación convierte en
//! comandos deterministas.

#![allow(
    clippy::float_arithmetic,
    reason = "capa de presentación: floats permitidos"
)]

pub mod colors;
pub mod map_modes;
pub mod panels;
pub mod state;

pub use map_modes::{MapMode, build_visuals};
pub use panels::draw;
pub use state::{AvSettings, FrameStats, SimSpeed, Tool, UiAction, UiState};
