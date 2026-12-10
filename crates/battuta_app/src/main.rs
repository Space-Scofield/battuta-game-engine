//! Ejecutable del motor Battuta.
//!
//! ```text
//! battuta [--seed N] [--countries N] [--speed 0-5] [--screenshot RUTA.png [--frames N]]
//! ```
//!
//! Controles: clic derecho con un ejército seleccionado para moverlo;
//! arrastrar (cualquier botón) o WASD/flechas para mover la cámara,
//! rueda para zoom, clic para seleccionar, espacio para pausar, 1-5 para la
//! velocidad, F1-F3 para los modos de mapa, F12 para capturar, Esc para
//! deseleccionar.

#![allow(
    clippy::float_arithmetic,
    reason = "capa de presentación: floats permitidos"
)]

mod app;
mod army_view;
mod config;
mod effects;
mod frame_clock;
mod graphics;
mod input;

use anyhow::Context as _;
use winit::event_loop::{ControlFlow, EventLoop};

fn main() -> anyhow::Result<()> {
    let config = config::Config::from_args(std::env::args().skip(1))?;
    let mut app = app::App::new(config).context("inicializando el mundo")?;
    let event_loop = EventLoop::new().context("creando el bucle de eventos")?;
    event_loop.set_control_flow(ControlFlow::Poll);
    event_loop.run_app(&mut app).context("bucle de eventos")?;
    app.into_result()
}
