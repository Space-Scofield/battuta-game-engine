//! Descripción del estado inicial de una partida.

use core::cmp::Reverse;
use std::collections::BinaryHeap;

use engine_core::math::ratio;
use engine_core::{CountryId, Fixed, ProvinceId};
use engine_map::generators::hash64;
use engine_map::{ProvinceGeometry, ProvinceGraph};
use thiserror::Error;

/// Estado inicial de una provincia (en el mismo orden que el grafo).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProvinceSetup {
    pub owner: Option<CountryId>,
    pub population: i64,
    pub growth_rate: Fixed,
}

/// Estado inicial de un país (su id es su posición en la lista).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CountrySetup {
    pub treasury: Fixed,
}

/// Todo lo necesario para crear una [`crate::Simulation`].
#[derive(Debug, Clone)]
pub struct Scenario {
    pub seed: u64,
    pub start_year: i32,
    pub map: ProvinceGraph,
    pub provinces: Vec<ProvinceSetup>,
    pub countries: Vec<CountrySetup>,
    /// Ejércitos iniciales.
    pub armies: Vec<ArmySetup>,
    /// Geometría por provincia para la heurística de rutas (vacía = sin
    /// heurística). Solo afecta a qué ruta se elige entre las de igual coste,
    /// nunca al determinismo.
    pub geometry: Vec<ProvinceGeometry>,
}

/// Ejército inicial.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArmySetup {
    pub owner: CountryId,
    pub province: ProvinceId,
    pub men: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ScenarioError {
    #[error("el mapa tiene {map} provincias pero el escenario define {setup}")]
    ProvinceCountMismatch { map: usize, setup: usize },
    #[error("la provincia {province} pertenece a un país inexistente {country}")]
    UnknownOwner { province: u32, country: CountryId },
    #[error("la provincia {0} tiene población negativa")]
    NegativePopulation(u32),
    #[error("demasiados países para ids de 32 bits")]
    TooManyCountries,
    #[error("el ejército inicial {0} es inválido (país, provincia o efectivos)")]
    InvalidArmy(usize),
}

impl Scenario {
    /// Comprueba la coherencia interna del escenario.
    ///
    /// # Errors
    /// Ver [`ScenarioError`].
    pub fn validate(&self) -> Result<(), ScenarioError> {
        if self.map.province_count() != self.provinces.len() {
            return Err(ScenarioError::ProvinceCountMismatch {
                map: self.map.province_count(),
                setup: self.provinces.len(),
            });
        }
        u32::try_from(self.countries.len()).map_err(|_| ScenarioError::TooManyCountries)?;
        for (i, p) in self.provinces.iter().enumerate() {
            let i = i as u32;
            if let Some(country) = p.owner
                && country.index() >= self.countries.len()
            {
                return Err(ScenarioError::UnknownOwner {
                    province: i,
                    country,
                });
            }
            if p.population < 0 {
                return Err(ScenarioError::NegativePopulation(i));
            }
        }
        for (i, a) in self.armies.iter().enumerate() {
            if a.owner.index() >= self.countries.len()
                || !self.map.contains(a.province)
                || a.men <= 0
            {
                return Err(ScenarioError::InvalidArmy(i));
            }
        }
        Ok(())
    }
}

/// Genera un escenario de prueba sobre un mapa: `country_count` países
/// contiguos que crecen desde capitales en regiones distintas (Dijkstra
/// multi-origen hasta un coste `reach`), dejando sin dueño lo que queda lejos.
/// Determinista para un mismo `(map, seed)`.
#[must_use]
pub fn procedural_scenario(
    map: ProvinceGraph,
    seed: u64,
    country_count: u32,
    reach: u64,
) -> Scenario {
    let n = map.province_count();
    let mut capitals: Vec<ProvinceId> = Vec::new();
    let mut used_regions = Vec::new();
    let mut attempt = 0_u64;
    while capitals.len() < country_count as usize && attempt < 64 * u64::from(country_count) + 64 {
        let p = ProvinceId((hash64(seed, 0xCA9, attempt) % n.max(1) as u64) as u32);
        attempt += 1;
        let region = map.region_of(p);
        if !used_regions.contains(&region) {
            used_regions.push(region);
            capitals.push(p);
        }
    }

    let mut dist = vec![u64::MAX; n];
    let mut owner: Vec<Option<CountryId>> = vec![None; n];
    let mut open = BinaryHeap::new();
    for (i, &c) in capitals.iter().enumerate() {
        dist[c.index()] = 0;
        owner[c.index()] = Some(CountryId(i as u32));
        open.push(Reverse((0_u64, i as u32, c)));
    }
    while let Some(Reverse((d, country, p))) = open.pop() {
        if d > dist[p.index()] || owner[p.index()] != Some(CountryId(country)) {
            continue;
        }
        for (next, cost) in map.edges(p) {
            let nd = d + u64::from(cost);
            if nd <= reach && nd < dist[next.index()] {
                dist[next.index()] = nd;
                owner[next.index()] = Some(CountryId(country));
                open.push(Reverse((nd, country, next)));
            }
        }
    }

    let provinces = (0..n)
        .map(|i| ProvinceSetup {
            owner: owner[i],
            population: 2_000 + (hash64(seed, 0x909, i as u64) % 48_000) as i64,
            growth_rate: if owner[i].is_some() {
                ratio(2, 1000)
            } else {
                ratio(1, 1000)
            },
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
            capitals.len()
        ],
        armies: capitals
            .iter()
            .enumerate()
            .map(|(i, &province)| ArmySetup {
                owner: CountryId(i as u32),
                province,
                men: 10_000,
            })
            .collect(),
        geometry: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_map::generators::grid;

    #[test]
    fn procedural_is_valid_and_deterministic() {
        let a = procedural_scenario(grid(32, 32, 4), 5, 8, 60);
        let b = procedural_scenario(grid(32, 32, 4), 5, 8, 60);
        assert_eq!(a.validate(), Ok(()));
        assert_eq!(a.countries.len(), 8);
        assert_eq!(a.provinces, b.provinces);
        for c in 0..8 {
            assert!(a.provinces.iter().any(|p| p.owner == Some(CountryId(c))));
        }
        assert!(
            a.provinces.iter().any(|p| p.owner.is_none()),
            "queda tierra libre"
        );
    }
}
