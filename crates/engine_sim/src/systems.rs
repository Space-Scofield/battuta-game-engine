//! Sistemas de la simulación. Cada uno lee pocos componentes y escribe en
//! uno o dos, para que el scheduler pueda paralelizar los independientes.

use bevy_ecs::message::{Message, Messages};
use bevy_ecs::prelude::*;
use engine_core::rng::symmetric_fixed;
use engine_core::{CountryId, Fixed, ProvinceId, RngStream, math::scale_i64};

use crate::command::{CommandQueue, SimCommand};
use crate::components::{
    Country, GrowthRate, Population, Province, ProvinceCount, ProvinceOwner, Treasury,
};
use crate::military;
use crate::resources::{
    CountryIndex, DeterministicRng, EconomyRules, ProvinceIndex, ProvinceOwnerChanged,
    SimulationClock,
};

/// Flujo de RNG del crecimiento demográfico.
pub const POPULATION_STREAM: RngStream = RngStream(0x504F_5055); // "POPU"

/// Aplica los comandos programados para el tick actual, en orden de clave.
///
/// Es un sistema exclusivo (`&mut World`): los comandos pueden crear
/// entidades y deben verse entre sí en orden estricto (p. ej. `SpawnArmy`
/// seguido de `MoveArmy` en el mismo tick). La fase es diminuta, así que
/// renunciar al paralelismo aquí no cuesta nada.
pub fn apply_commands_system(world: &mut World) {
    let tick = world.resource::<SimulationClock>().tick();
    let due = world.resource_mut::<CommandQueue>().drain_due(tick);
    for (_key, command) in due {
        match command {
            SimCommand::TransferProvince { province, to } => transfer_province(world, province, to),
            SimCommand::SpawnArmy {
                owner,
                province,
                men,
            } => {
                military::spawn_army(world, owner, province, men);
            }
            SimCommand::MoveArmy { army, to } => {
                military::order_move(world, army, to);
            }
        }
    }
}

fn transfer_province(world: &mut World, province: ProvinceId, to: Option<CountryId>) {
    // Validado al encolar; un fallo aquí indica estado corrupto.
    let Some(entity) = world.resource::<ProvinceIndex>().get(province) else {
        return;
    };
    let Some(mut owner) = world.get_mut::<ProvinceOwner>(entity) else {
        return;
    };
    if owner.0 == to {
        return;
    }
    let previous = owner.0;
    owner.0 = to;
    world
        .resource_mut::<Messages<ProvinceOwnerChanged>>()
        .write(ProvinceOwnerChanged {
            province,
            previous,
            new: to,
        });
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
