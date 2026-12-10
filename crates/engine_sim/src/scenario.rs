//! Descripción del estado inicial de una partida.

use engine_core::{CountryId, Fixed};
use engine_map::ProvinceGraph;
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
        Ok(())
    }
}
