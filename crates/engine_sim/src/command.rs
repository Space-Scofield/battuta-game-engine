//! Comandos de jugadores e IA: la única vía de entrada externa al estado.
//!
//! En multijugador lockstep solo viajan por la red los [`ScheduledCommand`].
//! Se ejecutan en el tick indicado, ordenados por [`CommandKey`]
//! `(tick, issuer, seq)`, de modo que todos los clientes los aplican en el
//! mismo orden.

use std::collections::BTreeMap;

use bevy_ecs::resource::Resource;
use engine_core::{ArmyId, CountryId, ProvinceId, StableHash, StateHasher};
use thiserror::Error;

/// Emisor de un comando (jugador humano o IA).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IssuerId(pub u32);

/// Clave de orden total de los comandos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CommandKey {
    pub tick: u64,
    pub issuer: IssuerId,
    /// Número de secuencia asignado por el emisor.
    pub seq: u32,
}

/// Acciones que pueden alterar la simulación.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimCommand {
    /// Cambia el dueño de una provincia (herramienta de debug / guion).
    TransferProvince {
        province: ProvinceId,
        to: Option<CountryId>,
    },
    /// Crea un ejército (herramienta de debug / guion).
    SpawnArmy {
        owner: CountryId,
        province: ProvinceId,
        men: i64,
    },
    /// Ordena a un ejército marchar hacia una provincia.
    MoveArmy { army: ArmyId, to: ProvinceId },
}

impl StableHash for SimCommand {
    fn stable_hash(&self, h: &mut StateHasher) {
        match *self {
            Self::TransferProvince { province, to } => {
                0_u8.stable_hash(h);
                province.stable_hash(h);
                to.stable_hash(h);
            }
            Self::SpawnArmy {
                owner,
                province,
                men,
            } => {
                1_u8.stable_hash(h);
                owner.stable_hash(h);
                province.stable_hash(h);
                men.stable_hash(h);
            }
            Self::MoveArmy { army, to } => {
                2_u8.stable_hash(h);
                army.stable_hash(h);
                to.stable_hash(h);
            }
        }
    }
}

/// Comando con su momento de ejecución.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScheduledCommand {
    pub key: CommandKey,
    pub command: SimCommand,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CommandError {
    #[error("el comando es para el tick {tick}, pero la simulación ya está en {now}")]
    InThePast { tick: u64, now: u64 },
    #[error("ya existe un comando con la clave {0:?}")]
    Duplicate(CommandKey),
    #[error("provincia desconocida: {0}")]
    UnknownProvince(ProvinceId),
    #[error("país desconocido: {0}")]
    UnknownCountry(CountryId),
    #[error("los efectivos deben ser positivos: {0}")]
    InvalidStrength(i64),
}

/// Cola determinista de comandos pendientes.
#[derive(Resource, Debug, Clone, Default)]
pub struct CommandQueue {
    pending: BTreeMap<CommandKey, SimCommand>,
}

impl CommandQueue {
    pub(crate) fn insert(&mut self, cmd: ScheduledCommand) -> Result<(), CommandError> {
        if self.pending.contains_key(&cmd.key) {
            return Err(CommandError::Duplicate(cmd.key));
        }
        self.pending.insert(cmd.key, cmd.command);
        Ok(())
    }

    /// Extrae, en orden, los comandos programados hasta `tick` inclusive.
    pub fn drain_due(&mut self, tick: u64) -> Vec<(CommandKey, SimCommand)> {
        let split = CommandKey {
            tick: tick.saturating_add(1),
            issuer: IssuerId(0),
            seq: 0,
        };
        let later = self.pending.split_off(&split);
        let due = core::mem::replace(&mut self.pending, later);
        due.into_iter().collect()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.pending.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }
}

impl StableHash for CommandQueue {
    fn stable_hash(&self, h: &mut StateHasher) {
        (self.pending.len() as u64).stable_hash(h);
        for (k, c) in &self.pending {
            k.tick.stable_hash(h);
            k.issuer.0.stable_hash(h);
            k.seq.stable_hash(h);
            c.stable_hash(h);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(tick: u64, issuer: u32, seq: u32) -> ScheduledCommand {
        ScheduledCommand {
            key: CommandKey {
                tick,
                issuer: IssuerId(issuer),
                seq,
            },
            command: SimCommand::TransferProvince {
                province: ProvinceId(0),
                to: None,
            },
        }
    }

    #[test]
    fn drains_in_key_order_up_to_tick() -> Result<(), CommandError> {
        let mut q = CommandQueue::default();
        q.insert(cmd(5, 2, 0))?;
        q.insert(cmd(3, 9, 1))?;
        q.insert(cmd(5, 1, 7))?;
        q.insert(cmd(6, 0, 0))?;
        assert_eq!(
            q.insert(cmd(5, 1, 7)),
            Err(CommandError::Duplicate(cmd(5, 1, 7).key))
        );

        let keys: Vec<_> = q.drain_due(5).into_iter().map(|(k, _)| k).collect();
        assert_eq!(
            keys,
            vec![cmd(3, 9, 1).key, cmd(5, 1, 7).key, cmd(5, 2, 0).key]
        );
        assert_eq!(q.len(), 1);
        Ok(())
    }
}
