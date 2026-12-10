//! Fases del paso de simulación y construcción del schedule.

use bevy_ecs::prelude::*;
use bevy_ecs::schedule::{LogLevel, ScheduleBuildSettings};

use crate::military::{self, ArmyArrived, ArmyMoved};
use crate::resources::{ProvinceOwnerChanged, SimulationClock};
use crate::systems;

/// Fases de un tick, ejecutadas estrictamente en este orden.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SimPhase {
    /// 1. Procesar comandos de jugadores / IA.
    Commands,
    /// 2. Economía y población.
    Economy,
    /// 3. Movimiento y pathfinding (fase 3).
    Movement,
    /// 4. Combate y diplomacia (fase 4).
    Combat,
    /// 5. Limpieza de mensajes y dirty flags.
    Cleanup,
}

/// Condición: el tick actual cierra un día.
pub fn on_new_day(clock: Res<SimulationClock>) -> bool {
    clock.is_day_boundary()
}

/// Condición: el tick actual cierra un mes.
pub fn on_new_month(clock: Res<SimulationClock>) -> bool {
    clock.is_month_boundary()
}

/// Construye el schedule principal de la simulación.
#[must_use]
pub fn build_schedule() -> Schedule {
    let mut schedule = Schedule::default();
    schedule.set_build_settings(ScheduleBuildSettings {
        ambiguity_detection: LogLevel::Error,
        ..Default::default()
    });
    schedule.configure_sets(
        (
            SimPhase::Commands,
            SimPhase::Economy,
            SimPhase::Movement,
            SimPhase::Combat,
            SimPhase::Cleanup,
        )
            .chain(),
    );
    schedule.add_systems((
        systems::apply_commands_system.in_set(SimPhase::Commands),
        systems::update_province_counts_system
            .in_set(SimPhase::Economy)
            .before(systems::collect_taxes_system),
        systems::collect_taxes_system
            .in_set(SimPhase::Economy)
            .run_if(on_new_day),
        systems::grow_population_system
            .in_set(SimPhase::Economy)
            .after(systems::collect_taxes_system)
            .run_if(on_new_month),
        military::advance_armies_system.in_set(SimPhase::Movement),
        (
            systems::update_messages_system::<ProvinceOwnerChanged>,
            systems::update_messages_system::<ArmyMoved>,
            systems::update_messages_system::<ArmyArrived>,
        )
            .in_set(SimPhase::Cleanup),
    ));
    schedule
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::Population;
    use bevy_ecs::schedule::{ScheduleBuildError, ScheduleBuildWarning};

    fn writer_a(mut q: Query<&mut Population>) {
        for mut p in &mut q {
            p.count += 1;
        }
    }

    fn writer_b(mut q: Query<&mut Population>) {
        for mut p in &mut q {
            p.count *= 2;
        }
    }

    /// Dos sistemas que escriben el mismo componente sin orden explícito
    /// darían resultados dependientes del scheduler: debe ser un error.
    #[test]
    fn ambiguous_systems_are_rejected() {
        let mut world = World::new();
        world.insert_resource(SimulationClock::default());
        let mut schedule = build_schedule();
        schedule.add_systems((writer_a, writer_b).in_set(SimPhase::Economy));
        let result = schedule.initialize(&mut world).map(|_| ());
        assert!(
            matches!(
                result,
                Err(ScheduleBuildError::Elevated(
                    ScheduleBuildWarning::Ambiguity(_)
                ))
            ),
            "{result:?}"
        );
    }
}
