//! Sistemas de la simulación. Cada uno lee pocos componentes y escribe en
//! uno o dos, para que el scheduler pueda paralelizar los independientes.

use bevy_ecs::message::{Message, Messages};
use bevy_ecs::prelude::*;
use engine_core::rng::symmetric_fixed;
use engine_core::{Fixed, RngStream, math::scale_i64};

use crate::command::{CommandQueue, SimCommand};
use crate::components::{
    Country, GrowthRate, Population, Province, ProvinceCount, ProvinceOwner, Treasury,
};
use crate::resources::{
    CountryIndex, DeterministicRng, EconomyRules, ProvinceIndex, ProvinceOwnerChanged,
    SimulationClock,
};

/// Flujo de RNG del crecimiento demográfico.
pub const POPULATION_STREAM: RngStream = RngStream(0x504F_5055); // "POPU"

/// Aplica los comandos programados para el tick actual, en orden de clave.
pub fn apply_commands_system(
    clock: Res<SimulationClock>,
    mut queue: ResMut<CommandQueue>,
    index: Res<ProvinceIndex>,
    mut owners: Query<&mut ProvinceOwner>,
    mut changed: MessageWriter<ProvinceOwnerChanged>,
) {
    for (_key, command) in queue.drain_due(clock.tick()) {
        match command {
            SimCommand::TransferProvince { province, to } => {
                // Validado al encolar; un fallo aquí indica estado corrupto.
                let Some(mut owner) = index.get(province).and_then(|e| owners.get_mut(e).ok())
                else {
                    continue;
                };
                if owner.0 != to {
                    changed.write(ProvinceOwnerChanged {
                        province,
                        previous: owner.0,
                        new: to,
                    });
                    owner.0 = to;
                }
            }
        }
    }
}

/// Mantiene la caché [`ProvinceCount`] a partir de los cambios de dueño.
pub fn update_province_counts_system(
    mut changes: MessageReader<ProvinceOwnerChanged>,
    index: Res<CountryIndex>,
    mut counts: Query<&mut ProvinceCount>,
) {
    for change in changes.read() {
        if let Some(mut c) = change
            .previous
            .and_then(|id| index.get(id))
            .and_then(|e| counts.get_mut(e).ok())
        {
            c.0 = c.0.saturating_sub(1);
        }
        if let Some(mut c) = change
            .new
            .and_then(|id| index.get(id))
            .and_then(|e| counts.get_mut(e).ok())
        {
            c.0 += 1;
        }
    }
}

/// Diario: cada provincia con dueño aporta impuestos a su país.
///
/// Patrón DOD: se acumula primero en un vector denso indexado por
/// `CountryId` y luego se escribe una sola vez por país. La suma en punto
/// fijo es entera y por tanto independiente del orden de iteración.
pub fn collect_taxes_system(
    rules: Res<EconomyRules>,
    provinces: Query<(&ProvinceOwner, &Population)>,
    mut countries: Query<(&Country, &mut Treasury)>,
    mut income: Local<Vec<Fixed>>,
) {
    income.clear();
    for (owner, pop) in &provinces {
        let Some(country) = owner.0 else { continue };
        let i = country.index();
        if income.len() <= i {
            income.resize(i + 1, Fixed::ZERO);
        }
        income[i] =
            income[i].saturating_add(rules.daily_tax_per_capita.saturating_mul_int(pop.count));
    }
    for (country, mut treasury) in &mut countries {
        if let Some(&gain) = income.get(country.id.index()) {
            treasury.gold = treasury.gold.saturating_add(gain);
        }
    }
}

/// Mensual: crecimiento demográfico con variación aleatoria por provincia.
///
/// Cada provincia deriva su propio generador a partir de su `ProvinceId`,
/// así que el resultado no depende del orden de iteración del ECS.
pub fn grow_population_system(
    clock: Res<SimulationClock>,
    rng: Res<DeterministicRng>,
    rules: Res<EconomyRules>,
    mut provinces: Query<(&Province, &GrowthRate, &mut Population)>,
) {
    let tick = clock.tick();
    for (province, rate, mut pop) in &mut provinces {
        let mut r = rng.stream_for(tick, POPULATION_STREAM, u64::from(province.id.0));
        let effective = rate.0 + symmetric_fixed(&mut r, rules.growth_jitter);
        pop.count = pop
            .count
            .saturating_add(scale_i64(pop.count, effective))
            .max(0);
    }
}

/// Rota el doble búfer de un tipo de mensaje al final del tick.
pub fn update_messages_system<M: Message>(mut messages: ResMut<Messages<M>>) {
    messages.update();
}
