//! # engine_render
//!
//! Capa de presentación sobre `wgpu`. Es el único lugar (junto a la UI) donde
//! se permite punto flotante: nada de lo que ocurre aquí retroalimenta la
//! simulación.
//!
//! El mapa se dibuja con un único *draw call* de triángulo a pantalla completa:
//! - una textura `R32Uint` con el `ProvinceId` de cada píxel del mapa
//!   (inmutable), y
//! - un *storage buffer* con un [`ProvinceVisual`] de 8 bytes por provincia.
//!   Cambiar el color de una provincia actualiza solo su entrada, sin tocar
//!   geometría.
//!
//! Las fronteras se calculan en el fragment shader comparando ids vecinos,
//! con grosor constante en píxeles de pantalla a cualquier nivel de zoom.

#![allow(
    clippy::float_arithmetic,
    reason = "capa de presentación: floats permitidos"
)]

pub mod camera;
pub mod capture;
pub mod gpu;
mod instanced;
pub mod map;
pub mod units;
pub mod vfx;

pub use camera::Camera2D;
pub use capture::{CaptureError, OffscreenTarget};
pub use gpu::{FrameError, GpuContext, GpuError};
pub use map::{MapRenderer, MapStyle, ProvinceVisual};
pub use units::{MarkerKind, UnitInstance, UnitRenderer};
pub use vfx::{ParticleInstance, ParticleKind, VfxLayer, VfxRenderer};

/// Reexportado para que las capas superiores usen exactamente la misma versión.
pub use wgpu;
