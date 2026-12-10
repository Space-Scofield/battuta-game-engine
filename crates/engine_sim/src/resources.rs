//! Recursos globales del mundo simulado.

use bevy_ecs::entity::Entity;
use bevy_ecs::message::Message;
use bevy_ecs::resource::Resource;
use engine_core::{CountryId, Fixed, ProvinceId};
use engine_map::ProvinceGraph;

pub use engine_core::{DeterministicRng, SimulationClock};

/// Topología estática del mapa.
#[derive(Resource, Debug, Clone)]
pub struct WorldMapGraph(pub ProvinceGraph);

/// `ProvinceId` → `Entity`, indexado densamente.
#[derive(Resource, Debug, Clone, Default)]
pub struct ProvinceIndex(pub Vec<Entity>);

impl ProvinceIndex {
    #[must_use]
    pub fn get(&self, id: ProvinceId) -> Option<Entity> {
        self.0.get(id.index()).copied()
    }
}

/// `CountryId` → `Entity`, indexado densamente.
#[derive(Resource, Debug, Clone, Default)]
pub struct CountryIndex(pub Vec<Entity>);

impl CountryIndex {
    #[must_use]
    pub fn get(&self, id: CountryId) -> Option<Entity> {
        self.0.get(id.index()).copied()
    }
}

/// Parámetros económicos globales (vendrán de `game_data/` en la fase 5).
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct EconomyRules {
    /// Oro recaudado por habitante y día.
    pub daily_tax_per_capita: Fixed,
    /// Variación aleatoria máxima (±) añadida a la tasa de crecimiento mensual.
    pub growth_jitter: Fixed,
}

impl Default for EconomyRules {
    fn default() -> Self {
        Self {
            daily_tax_per_capita: Fixed::from_bits(7), // ≈ 0.0001
            growth_jitter: Fixed::from_bits(66),       // ≈ 0.001
        }
    }
}

/// Emitido cuando una provincia cambia de dueño.
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProvinceOwnerChanged {
    pub province: ProvinceId,
    pub previous: Option<CountryId>,
    pub new: Option<CountryId>,
}
