//! Tests de determinismo obligatorios (CLAUDE.md §5): 1.000 ticks desde una
//! semilla fija y comparación del hash BLAKE3 del estado final.

use engine_core::math::ratio;
use engine_core::{ArmyId, CountryId, Fixed, ProvinceId, TICKS_PER_YEAR};
use engine_map::generators::grid;
use engine_sim::components::{Population, Province, ProvinceCount, ProvinceOwner, Treasury};
use engine_sim::{
    ArmySetup, CommandKey, CountrySetup, IssuerId, ProvinceSetup, Scenario, ScheduledCommand,
    SimCommand, Simulation,
};

const TICKS: u64 = 1_000;
const SEED: u64 = 0x0BA7_707A;

fn scenario(seed: u64) -> Scenario {
    let map = grid(16, 16, 4);
    let provinces = (0..map.province_count() as u32)
        .map(|i| ProvinceSetup {
            owner: (i % 5 != 0).then_some(CountryId(i % 4)),
            population: 10_000 + i64::from(i) * 137,
            growth_rate: ratio(2, 1000),
        })
        .collect();
    Scenario {
        seed,
        start_year: 1444,
        map,
        provinces,
        countries: vec![
            CountrySetup {
                treasury: Fixed::from_num(100)
            };
            4
        ],
        armies: vec![
            ArmySetup {
                owner: CountryId(1),
                province: ProvinceId(17),
                men: 8_000,
            },
            ArmySetup {
                owner: CountryId(2),
                province: ProvinceId(200),
                men: 12_000,
            },
        ],
        geometry: Vec::new(),
    }
}

fn command(tick: u64, seq: u32, command: SimCommand) -> ScheduledCommand {
    ScheduledCommand {
        key: CommandKey {
            tick,
            issuer: IssuerId(1),
            seq,
        },
        command,
    }
}

fn move_army(tick: u64, seq: u32, army: u32, to: u32) -> ScheduledCommand {
    command(
        tick,
        seq,
        SimCommand::MoveArmy {
            army: ArmyId(army),
            to: ProvinceId(to),
        },
    )
}

fn transfer(tick: u64, seq: u32, province: u32, to: Option<u32>) -> ScheduledCommand {
    ScheduledCommand {
        key: CommandKey {
            tick,
            issuer: IssuerId(1),
            seq,
        },
        command: SimCommand::TransferProvince {
            province: ProvinceId(province),
            to: to.map(CountryId),
        },
    }
}

fn run(seed: u64) -> Simulation {
    let mut sim = Simulation::new(scenario(seed)).expect("escenario de test válido");
    for (i, c) in [
        transfer(10, 0, 0, Some(1)),
        transfer(10, 1, 7, None),
        transfer(500, 0, 42, Some(3)),
        move_army(3, 0, 0, 255),
        move_army(20, 0, 1, 0),
        // Reordena a mitad de camino.
        move_army(300, 1, 1, 15),
        // Crear y mover en el mismo tick: el MoveArmy ve el ejército nuevo.
        command(
            50,
            0,
            SimCommand::SpawnArmy {
                owner: CountryId(3),
                province: ProvinceId(100),
                men: 5_000,
            },
        ),
        move_army(50, 1, 2, 110),
    ]
    .into_iter()
    .enumerate()
    {
        sim.submit(c).unwrap_or_else(|e| panic!("comando {i}: {e}"));
    }
    sim.run_ticks(TICKS);
    sim
}

#[test]
fn same_seed_same_hash_after_1000_ticks() {
    let a = run(SEED).state_hash();
    let b = run(SEED).state_hash();
    assert_eq!(a, b);
}

#[test]
fn different_seed_diverges() {
    assert_ne!(run(1).state_hash(), run(2).state_hash());
}

/// El hash no debe depender del orden de spawn de las entidades: se compara
/// con una simulación cuyas provincias se crean en orden inverso en el ECS.
#[test]
fn hash_is_independent_of_entity_layout() {
    let mut a = run(7);
    let mut b = run(7);
    // Fuerza otro layout interno: despawn y respawn de todas las provincias
    // con los mismos datos en orden inverso.
    let world = b.world_mut();
    let mut rows: Vec<_> = world
        .query::<(bevy_ecs::entity::Entity, &Province)>()
        .iter(world)
        .map(|(e, p)| (e, p.id))
        .collect();
    rows.sort_by_key(|r| core::cmp::Reverse(r.1));
    for (e, _) in rows {
        let snapshot = world.entity_mut(e).take::<(
            Province,
            ProvinceOwner,
            Population,
            engine_sim::components::GrowthRate,
        )>();
        world.despawn(e);
        if let Some(bundle) = snapshot {
            world.spawn(bundle);
        }
    }
    assert_eq!(a.state_hash(), b.state_hash());
}

#[test]
fn mechanics_actually_run() {
    let base = Simulation::new(scenario(3)).expect("escenario válido");
    let total_pop = |s: &mut Simulation| -> i64 {
        let w = s.world_mut();
        w.query::<&Population>().iter(w).map(|p| p.count).sum()
    };
    let mut sim = run(3);
    let mut initial = base;
    assert_eq!(sim.tick(), TICKS);
    assert!(
        total_pop(&mut sim) > total_pop(&mut initial),
        "la población crece"
    );

    let w = sim.world_mut();
    let mut treasuries: Vec<_> = w.query::<&Treasury>().iter(w).map(|t| t.gold).collect();
    treasuries.sort();
    assert!(
        treasuries.iter().all(|g| *g > Fixed::from_num(100)),
        "se recaudan impuestos"
    );

    // Los comandos se aplicaron y la caché de recuento quedó coherente.
    let owner_of = |w: &mut bevy_ecs::world::World, id: u32| {
        w.query::<(&Province, &ProvinceOwner)>()
            .iter(w)
            .find(|(p, _)| p.id == ProvinceId(id))
            .map(|(_, o)| o.0)
    };
    assert_eq!(owner_of(w, 0), Some(Some(CountryId(1))));
    assert_eq!(owner_of(w, 7), Some(None));
    assert_eq!(owner_of(w, 42), Some(Some(CountryId(3))));
    let owned: u32 = w.query::<&ProvinceCount>().iter(w).map(|c| c.0).sum();
    let actual = w
        .query::<&ProvinceOwner>()
        .iter(w)
        .filter(|o| o.0.is_some())
        .count() as u32;
    assert_eq!(owned, actual);
}

#[test]
fn rejects_invalid_commands() {
    let mut sim = Simulation::new(scenario(0)).expect("escenario válido");
    sim.run_ticks(5);
    assert!(sim.submit(transfer(5, 0, 0, None)).is_err(), "tick pasado");
    assert!(
        sim.submit(transfer(9, 0, 9_999, None)).is_err(),
        "provincia inexistente"
    );
    assert!(
        sim.submit(transfer(9, 0, 0, Some(99))).is_err(),
        "país inexistente"
    );
    assert!(sim.submit(transfer(9, 0, 0, None)).is_ok());
    assert!(
        sim.submit(transfer(9, 0, 1, None)).is_err(),
        "clave duplicada"
    );
}

/// Un siglo de simulación headless (CI de balance/rendimiento).
#[test]
#[ignore = "lento en debug; ejecutar con --release --ignored"]
fn century_is_deterministic() {
    let go = || {
        let mut s = Simulation::new(scenario(99)).expect("escenario válido");
        s.run_ticks(TICKS_PER_YEAR * 100);
        s.state_hash()
    };
    assert_eq!(go(), go());
}

/// Hash de referencia del escenario de test. Debe coincidir en todas las
/// plataformas (x86_64, aarch64, wasm…). Si un cambio de mecánicas lo altera
/// a propósito, actualizarlo en el mismo commit explicando por qué.
#[test]
fn golden_hash_1000_ticks() {
    let hash = run(SEED).state_hash().to_string();
    assert_eq!(hash, GOLDEN, "el estado simulado cambió; ¿es intencionado?");
}

const GOLDEN: &str = "f6d4a1f50b0d7b95dd8a0b1970a8cd0b406404bf90ae8f3ab841eb2989572923";

#[test]
fn armies_follow_orders_at_the_expected_pace() {
    let mut sim = Simulation::new(scenario(1)).expect("escenario válido");
    // grid(16,16): de 17 (1,1) a 21 (5,1) son 4 pasos de coste 10 a velocidad 1.
    sim.submit(move_army(1, 0, 0, 21)).expect("orden válida");
    sim.step();
    let a = sim.army(ArmyId(0)).expect("ejército 0");
    assert_eq!(
        (a.location, a.next_step, a.destination),
        (ProvinceId(17), Some(ProvinceId(18)), Some(ProvinceId(21)))
    );
    assert_eq!(sim.army_route(ArmyId(0)).len(), 4);
    sim.run_ticks(9);
    assert_eq!(
        sim.army(ArmyId(0)).map(|a| a.location),
        Some(ProvinceId(18)),
        "10 ticks por paso"
    );
    sim.run_ticks(30);
    let a = sim.army(ArmyId(0)).expect("ejército 0");
    assert_eq!((a.location, a.destination), (ProvinceId(21), None));
    assert!(sim.army_route(ArmyId(0)).is_empty());
}

#[test]
fn army_orders_spawn_and_validation() {
    let mut sim = run(5);
    let armies = sim.armies();
    assert_eq!(armies.len(), 3);
    // El ejército 2 se creó y movió en el tick 50: llegó hace tiempo.
    assert_eq!(armies[2].location, ProvinceId(110));
    // El ejército 0 cruza toda la malla: (1,1) → (15,15) son 28 pasos × 10.
    assert_eq!(armies[0].location, ProvinceId(255));
    assert_eq!(armies[1].location, ProvinceId(15));

    let bad = command(
        2_000,
        0,
        SimCommand::SpawnArmy {
            owner: CountryId(0),
            province: ProvinceId(0),
            men: 0,
        },
    );
    assert!(sim.submit(bad).is_err());
    assert!(sim.submit(move_army(2_000, 1, 0, 9_999)).is_err());
    // Un ejército inexistente se ignora al ejecutar (igual en todos los clientes).
    sim.submit(move_army(1_001, 2, 77, 3))
        .expect("se valida al ejecutar");
    sim.step();
    assert_eq!(sim.armies().len(), 3);
}
