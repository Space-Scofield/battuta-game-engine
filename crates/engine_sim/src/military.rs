//! Ejércitos: componentes, recursos, mensajes y movimiento sobre el grafo.
//!
//! Un ejército avanza acumulando **puntos de viaje** ([`Speed`]) cada tick;
//! cuando superan el coste de la frontera hacia la siguiente provincia de su
//! ruta, entra en ella. Todo es aritmética entera.

use std::collections::BTreeMap;

use bevy_ecs::prelude::*;
use engine_core::{ArmyId, CountryId, ProvinceId};
use engine_map::{
    HierarchicalPathfinder, Path, PortalPolicy, ProvinceGeometry, ProvinceGraph, centroid_distance,
};

use crate::resources::WorldMapGraph;

/// Puntos de viaje por tick de un ejército recién creado.
pub const DEFAULT_ARMY_SPEED: u32 = 1;

/// Identidad estable del ejército.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Army {
    pub id: ArmyId,
}

/// País al que pertenece.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArmyOwner(pub CountryId);

/// Provincia en la que se encuentra.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Location(pub ProvinceId);

/// Efectivos.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Strength {
    pub men: i64,
}

/// Puntos de viaje por tick.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Speed(pub u32);

/// Ruta pendiente. Inactivo si `next >= path.len()`. Se mantiene siempre en
/// la entidad (sin añadir/quitar componentes) para no mover arquetipos.
#[derive(Component, Debug, Clone, PartialEq, Eq, Default)]
pub struct Movement {
    /// Provincias por recorrer, sin incluir la ubicación actual.
    pub path: Vec<ProvinceId>,
    /// Índice del siguiente paso en `path`.
    pub next: u32,
    /// Puntos de viaje acumulados hacia `path[next]`.
    pub progress: u32,
}

impl Movement {
    /// Siguiente provincia, si está en marcha.
    #[must_use]
    pub fn next_step(&self) -> Option<ProvinceId> {
        self.path.get(self.next as usize).copied()
    }

    /// Destino final, si está en marcha.
    #[must_use]
    pub fn destination(&self) -> Option<ProvinceId> {
        self.next_step().and(self.path.last().copied())
    }

    /// Pasos restantes (incluido el siguiente).
    #[must_use]
    pub fn remaining(&self) -> &[ProvinceId] {
        self.path.get(self.next as usize..).unwrap_or(&[])
    }

    fn stop(&mut self) {
        self.path.clear();
        self.next = 0;
        self.progress = 0;
    }
}

/// `ArmyId` → `Entity`. Disperso (los ejércitos se crean y destruyen), así
/// que se usa un `BTreeMap` para iterar en orden determinista.
#[derive(Resource, Debug, Clone, Default)]
pub struct ArmyIndex(pub BTreeMap<ArmyId, Entity>);

/// Siguiente id de ejército a asignar.
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NextArmyId(pub u32);

/// Buscador de rutas precalculado para el mapa del mundo.
#[derive(Resource, Debug, Clone)]
pub struct WorldPathfinder {
    hpa: HierarchicalPathfinder,
    /// Geometría para la heurística A*; vacía = sin heurística (Dijkstra).
    geometry: Vec<ProvinceGeometry>,
}

impl WorldPathfinder {
    /// HPA* con entradas escasas + refinado por corredor (ver `engine_map::hpa`).
    #[must_use]
    pub fn new(graph: &ProvinceGraph, geometry: Vec<ProvinceGeometry>) -> Self {
        let geometry = if geometry.len() == graph.province_count() {
            geometry
        } else {
            Vec::new()
        };
        Self {
            hpa: HierarchicalPathfinder::with_policy(graph, PortalPolicy::Sparse { span: 6 }),
            geometry,
        }
    }

    /// Ruta entre dos provincias.
    #[must_use]
    pub fn find(&self, graph: &ProvinceGraph, from: ProvinceId, to: ProvinceId) -> Option<Path> {
        let geometry = &self.geometry;
        if geometry.is_empty() {
            self.hpa.find_path_corridor(graph, from, to, |_| 0)
        } else {
            self.hpa
                .find_path_corridor(graph, from, to, |p| centroid_distance(geometry, p, to))
        }
    }
}

/// Un ejército entró en una provincia.
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArmyMoved {
    pub army: ArmyId,
    pub from: ProvinceId,
    pub to: ProvinceId,
}

/// Un ejército llegó al destino de su orden.
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArmyArrived {
    pub army: ArmyId,
    pub province: ProvinceId,
}

/// Crea un ejército y devuelve su id.
pub(crate) fn spawn_army(
    world: &mut World,
    owner: CountryId,
    province: ProvinceId,
    men: i64,
) -> ArmyId {
    let mut next = world.resource_mut::<NextArmyId>();
    let id = ArmyId(next.0);
    next.0 += 1;
    let entity = world
        .spawn((
            Army { id },
            ArmyOwner(owner),
            Location(province),
            Strength { men },
            Speed(DEFAULT_ARMY_SPEED),
            Movement::default(),
        ))
        .id();
    world.resource_mut::<ArmyIndex>().0.insert(id, entity);
    id
}

/// Ordena a un ejército moverse a `to`. Devuelve `false` si el ejército no
/// existe o el destino es inalcanzable (la orden se ignora en todos los
/// clientes por igual).
pub(crate) fn order_move(world: &mut World, army: ArmyId, to: ProvinceId) -> bool {
    let Some(&entity) = world.resource::<ArmyIndex>().0.get(&army) else {
        return false;
    };
    let Some(from) = world.get::<Location>(entity).map(|l| l.0) else {
        return false;
    };
    let path = {
        let graph = &world.resource::<WorldMapGraph>().0;
        world.resource::<WorldPathfinder>().find(graph, from, to)
    };
    let Some(path) = path else { return false };
    let Some(mut movement) = world.get_mut::<Movement>(entity) else {
        return false;
    };
    // Una nueva orden reinicia el avance: el ejército parte de su provincia.
    movement.stop();
    movement.path.extend(path.provinces.into_iter().skip(1));
    true
}

/// Cada tick: avanza los ejércitos en marcha.
pub fn advance_armies_system(
    map: Res<WorldMapGraph>,
    mut armies: Query<(&Army, &Speed, &mut Location, &mut Movement)>,
    mut moved: MessageWriter<ArmyMoved>,
    mut arrived: MessageWriter<ArmyArrived>,
) {
    for (army, speed, mut location, mut movement) in &mut armies {
        let Some(mut step) = movement.next_step() else {
            continue;
        };
        movement.progress = movement.progress.saturating_add(speed.0);
        loop {
            let Some(cost) = map.0.edge_cost(location.0, step) else {
                // Ruta inválida (no debería ocurrir): se detiene.
                movement.stop();
                break;
            };
            if movement.progress < cost {
                break;
            }
            movement.progress -= cost;
            moved.write(ArmyMoved {
                army: army.id,
                from: location.0,
                to: step,
            });
            location.0 = step;
            movement.next += 1;
            match movement.next_step() {
                Some(s) => step = s,
                None => {
                    arrived.write(ArmyArrived {
                        army: army.id,
                        province: step,
                    });
                    movement.stop();
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn movement_accessors() {
        let mut m = Movement {
            path: vec![ProvinceId(3), ProvinceId(4)],
            next: 0,
            progress: 0,
        };
        assert_eq!(m.next_step(), Some(ProvinceId(3)));
        assert_eq!(m.destination(), Some(ProvinceId(4)));
        m.next = 2;
        assert_eq!(m.next_step(), None);
        assert_eq!(m.destination(), None);
        assert!(m.remaining().is_empty());
    }
}
