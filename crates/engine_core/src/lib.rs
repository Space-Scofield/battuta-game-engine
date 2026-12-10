//! # engine_core
//!
//! Tipos base compartidos por todo el motor. Nada en este crate usa punto
//! flotante ni fuentes de entropía no deterministas: todo lo que se construye
//! aquí debe producir resultados idénticos bit a bit en cualquier plataforma.
//! El sistema de archivos virtual ([`vfs`]) es la única puerta de entrada a
//! datos externos y se usa solo durante la carga, nunca dentro de un tick.

pub mod clock;
pub mod hash;
pub mod ids;
pub mod math;
pub mod rng;
pub mod vfs;

pub use clock::{GameDate, SimulationClock, TICKS_PER_DAY, TICKS_PER_MONTH, TICKS_PER_YEAR};
pub use hash::{StableHash, StateHash, StateHasher};
pub use ids::{ArmyId, CountryId, ProvinceId, RegionId};
pub use math::Fixed;
pub use rng::{DeterministicRng, RngStream};
pub use vfs::{VfsError, VirtualFs};
