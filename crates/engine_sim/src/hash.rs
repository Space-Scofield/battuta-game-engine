//! Hash del estado completo del mundo para tests de determinismo y
//! detección de desync en lockstep.

use bevy_ecs::prelude::*;
use engine_core::{StableHash, StateHash, StateHasher};

use crate::command::CommandQueue;
use crate::components::{
    Country, GrowthRate, Population, Province, ProvinceCount, ProvinceOwner, Treasury,
};
use crate::military::{Army, ArmyOwner, Location, Movement, NextArmyId, Speed, Strength};
use crate::resources::{DeterministicRng, EconomyRules, SimulationClock, WorldMapGraph};

/// Calcula el hash BLAKE3 del estado simulado.
///
/// Las entidades se recorren ordenadas por su id estable, nunca por el orden
/// interno del ECS (que depende del historial de spawns/arquetipos).
pub fn world_state_hash(world: &mut World) -> StateHash {
    let mut h = StateHasher::new();

    h.domain("clock");
    if let Some(clock) = world.get_resource::<SimulationClock>() {
        h.add(&clock.tick());
        h.add(&clock.start_year());
    }
    h.domain("rng");
    if let Some(rng) = world.get_resource::<DeterministicRng>() {
        h.add(rng);
    }
    h.domain("rules");
    if let Some(rules) = world.get_resource::<EconomyRules>() {
        h.add(&rules.daily_tax_per_capita);
        h.add(&rules.growth_jitter);
    }
    h.domain("map");
    if let Some(map) = world.get_resource::<WorldMapGraph>() {
        h.add(&map.0);
    }
    h.domain("commands");
    if let Some(queue) = world.get_resource::<CommandQueue>() {
        h.add(queue);
    }

    h.domain("provinces");
    let mut provinces: Vec<_> = world
        .query::<(&Province, &ProvinceOwner, &Population, &GrowthRate)>()
        .iter(world)
        .map(|(p, o, pop, g)| (p.id, o.0, pop.count, g.0))
        .collect();
    provinces.sort_unstable_by_key(|row| row.0);
    h.add(&(provinces.len() as u64));
    for (id, owner, pop, growth) in &provinces {
        h.add(id);
        h.add(owner);
        h.add(pop);
        h.add(growth);
    }

    h.domain("countries");
    let mut countries: Vec<_> = world
        .query::<(&Country, &Treasury, &ProvinceCount)>()
        .iter(world)
        .map(|(c, t, n)| (c.id, t.gold, n.0))
        .collect();
    countries.sort_unstable_by_key(|row| row.0);
    h.add(&(countries.len() as u64));
    for (id, gold, count) in &countries {
        id.stable_hash(&mut h);
        h.add(gold);
        h.add(count);
    }

    h.domain("armies");
    if let Some(next) = world.get_resource::<NextArmyId>() {
        h.add(&next.0);
    }
    let mut armies: Vec<_> = world
        .query::<(&Army, &ArmyOwner, &Location, &Strength, &Speed, &Movement)>()
        .iter(world)
        .map(|(a, o, l, s, v, m)| (a.id, o.0, l.0, s.men, v.0, m.clone()))
        .collect();
    armies.sort_unstable_by_key(|row| row.0);
    h.add(&(armies.len() as u64));
    for (id, owner, location, men, speed, movement) in &armies {
        h.add(id);
        h.add(owner);
        h.add(location);
        h.add(men);
        h.add(speed);
        h.add(&movement.path);
        h.add(&movement.next);
        h.add(&movement.progress);
    }

    h.finish()
}
