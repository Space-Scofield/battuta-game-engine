//! Componentes ECS: datos planos sin lógica.

use bevy_ecs::component::Component;
use engine_core::{CountryId, Fixed, ProvinceId};

/// Identidad estable de una entidad provincia (el `Entity` de bevy no es
/// estable entre partidas; el `ProvinceId` sí).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Province {
    pub id: ProvinceId,
}

/// País que controla la provincia (`None` = territorio sin dueño).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ProvinceOwner(pub Option<CountryId>);

/// Población agregada de la provincia (número de habitantes).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Population {
    pub count: i64,
}

/// Tasa base de crecimiento mensual de la población (p. ej. 0.002 = 0.2 %).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GrowthRate(pub Fixed);

/// Identidad estable de una entidad país.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Country {
    pub id: CountryId,
}

/// Reservas monetarias del país.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Treasury {
    pub gold: Fixed,
}

/// Número de provincias controladas (caché derivada de [`ProvinceOwner`],
/// mantenida mediante mensajes `ProvinceOwnerChanged`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ProvinceCount(pub u32);
