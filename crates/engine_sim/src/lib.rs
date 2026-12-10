//! # engine_sim
//!
//! Simulación headless sobre `bevy_ecs`. No depende de ventana, GPU ni
//! reloj de pared: avanzar un tick es una función pura del estado anterior
//! y de los comandos programados para ese tick.
//!
//! ```text
//! step(): clock.advance() → Commands → Economy → Movement → Combat → Cleanup
//! ```
//!
//! El schedule se construye con detección de ambigüedades en modo error: dos
//! sistemas con acceso conflictivo y sin orden explícito hacen fallar la
//! construcción, porque su orden de ejecución no sería determinista.

pub mod command;
pub mod components;
pub mod hash;
pub mod military;
pub mod resources;
pub mod scenario;
pub mod schedule;
pub mod simulation;
pub mod systems;

pub use command::{CommandError, CommandKey, IssuerId, ScheduledCommand, SimCommand};
pub use scenario::{
    ArmySetup, CountrySetup, ProvinceSetup, Scenario, ScenarioError, procedural_scenario,
};
pub use schedule::SimPhase;
pub use simulation::{ArmySnapshot, CountrySnapshot, ProvinceSnapshot, SimError, Simulation};
