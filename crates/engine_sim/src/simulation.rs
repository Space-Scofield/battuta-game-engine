//! Punto de entrada de la simulación headless.

use bevy_ecs::message::Messages;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ScheduleBuildError;
use engine_core::{CountryId, DeterministicRng, Fixed, ProvinceId, SimulationClock, StateHash};
use engine_map::ProvinceGraph;
use thiserror::Error;

use crate::command::{CommandError, CommandQueue, ScheduledCommand, SimCommand};
use crate::components::{
    Country, GrowthRate, Population, Province, ProvinceCount, ProvinceOwner, Treasury,
};
use crate::hash::world_state_hash;
use crate::resources::{
    CountryIndex, EconomyRules, ProvinceIndex, ProvinceOwnerChanged, WorldMapGraph,
};
use crate::scenario::{Scenario, ScenarioError};
use crate::schedule::build_schedule;

/// Vista de solo lectura de una provincia (para UI y render).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProvinceSnapshot {
    pub id: ProvinceId,
    pub owner: Option<CountryId>,
    pub population: i64,
    pub growth_rate: Fixed,
}

/// Vista de solo lectura de un país.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CountrySnapshot {
    pub id: CountryId,
    pub treasury: Fixed,
    pub provinces: u32,
}

#[derive(Debug, Error)]
pub enum SimError {
    #[error("escenario inválido: {0}")]
    Scenario(#[from] ScenarioError),
    #[error("schedule inválido (¿sistemas con orden ambiguo?): {0}")]
    Schedule(#[from] ScheduleBuildError),
}

/// Mundo simulado más su schedule.
pub struct Simulation {
    world: World,
    schedule: Schedule,
}

impl Simulation {
    /// Construye la simulación a partir de un escenario.
    ///
    /// # Errors
    /// Si el escenario es incoherente o el schedule tiene ambigüedades.
    pub fn new(scenario: Scenario) -> Result<Self, SimError> {
        scenario.validate()?;
        let mut world = World::new();

        let mut owned = vec![0_u32; scenario.countries.len()];
        for p in &scenario.provinces {
            if let Some(c) = p.owner {
                owned[c.index()] += 1;
            }
        }
        let countries: Vec<Entity> = scenario
            .countries
            .iter()
            .enumerate()
            .map(|(i, c)| {
                world
                    .spawn((
                        Country {
                            id: CountryId(i as u32),
                        },
                        Treasury { gold: c.treasury },
                        ProvinceCount(owned[i]),
                    ))
                    .id()
            })
            .collect();
        let provinces: Vec<Entity> = scenario
            .provinces
            .iter()
            .enumerate()
            .map(|(i, p)| {
                world
                    .spawn((
                        Province {
                            id: ProvinceId(i as u32),
                        },
                        ProvinceOwner(p.owner),
                        Population {
                            count: p.population,
                        },
                        GrowthRate(p.growth_rate),
                    ))
                    .id()
            })
            .collect();

        world.insert_resource(SimulationClock::new(scenario.start_year));
        world.insert_resource(DeterministicRng::from_u64(scenario.seed));
        world.insert_resource(EconomyRules::default());
        world.insert_resource(WorldMapGraph(scenario.map));
        world.insert_resource(ProvinceIndex(provinces));
        world.insert_resource(CountryIndex(countries));
        world.insert_resource(CommandQueue::default());
        world.init_resource::<Messages<ProvinceOwnerChanged>>();

        let mut schedule = build_schedule();
        schedule.initialize(&mut world)?;
        Ok(Self { world, schedule })
    }

    /// Avanza exactamente un tick.
    pub fn step(&mut self) {
        self.world.resource_mut::<SimulationClock>().advance();
        self.schedule.run(&mut self.world);
    }

    /// Avanza `ticks` ticks.
    pub fn run_ticks(&mut self, ticks: u64) {
        for _ in 0..ticks {
            self.step();
        }
    }

    /// Tick actual (el último procesado).
    #[must_use]
    pub fn tick(&self) -> u64 {
        self.world.resource::<SimulationClock>().tick()
    }

    /// Programa un comando para un tick futuro.
    ///
    /// # Errors
    /// Si el tick ya pasó, la clave está repetida o el comando referencia
    /// entidades inexistentes.
    pub fn submit(&mut self, cmd: ScheduledCommand) -> Result<(), CommandError> {
        let now = self.tick();
        if cmd.key.tick <= now {
            return Err(CommandError::InThePast {
                tick: cmd.key.tick,
                now,
            });
        }
        match cmd.command {
            SimCommand::TransferProvince { province, to } => {
                if self
                    .world
                    .resource::<ProvinceIndex>()
                    .get(province)
                    .is_none()
                {
                    return Err(CommandError::UnknownProvince(province));
                }
                if let Some(c) = to
                    && self.world.resource::<CountryIndex>().get(c).is_none()
                {
                    return Err(CommandError::UnknownCountry(c));
                }
            }
        }
        self.world.resource_mut::<CommandQueue>().insert(cmd)
    }

    /// Hash BLAKE3 del estado completo.
    pub fn state_hash(&mut self) -> StateHash {
        world_state_hash(&mut self.world)
    }

    /// Reloj de la simulación.
    #[must_use]
    pub fn clock(&self) -> SimulationClock {
        *self.world.resource::<SimulationClock>()
    }

    /// Topología del mapa.
    #[must_use]
    pub fn map(&self) -> &ProvinceGraph {
        &self.world.resource::<WorldMapGraph>().0
    }

    /// Número de provincias.
    #[must_use]
    pub fn province_count(&self) -> usize {
        self.world.resource::<ProvinceIndex>().0.len()
    }

    /// Número de países.
    #[must_use]
    pub fn country_count(&self) -> usize {
        self.world.resource::<CountryIndex>().0.len()
    }

    /// Estado actual de una provincia.
    #[must_use]
    pub fn province(&self, id: ProvinceId) -> Option<ProvinceSnapshot> {
        let e = self.world.resource::<ProvinceIndex>().get(id)?;
        let w = &self.world;
        Some(ProvinceSnapshot {
            id,
            owner: w.get::<ProvinceOwner>(e)?.0,
            population: w.get::<Population>(e)?.count,
            growth_rate: w.get::<GrowthRate>(e)?.0,
        })
    }

    /// Estado actual de un país.
    #[must_use]
    pub fn country(&self, id: CountryId) -> Option<CountrySnapshot> {
        let e = self.world.resource::<CountryIndex>().get(id)?;
        let w = &self.world;
        Some(CountrySnapshot {
            id,
            treasury: w.get::<Treasury>(e)?.gold,
            provinces: w.get::<ProvinceCount>(e)?.0,
        })
    }

    /// Acceso de solo lectura al mundo (para render, UI y tests).
    #[must_use]
    pub fn world(&self) -> &World {
        &self.world
    }

    /// Acceso mutable al mundo. Usar solo para herramientas y tests: mutar el
    /// estado fuera de los comandos rompe el lockstep.
    pub fn world_mut(&mut self) -> &mut World {
        &mut self.world
    }
}
