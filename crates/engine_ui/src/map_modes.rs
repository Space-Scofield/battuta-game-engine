//! Modos de mapa: traducen el estado simulado a datos visuales por provincia.

use engine_core::ProvinceId;
use engine_render::ProvinceVisual;
use engine_sim::Simulation;

use crate::colors::{UNOWNED, country_color, heat, region_color};

/// Qué información colorea el mapa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapMode {
    /// Color del país propietario; fronteras de país.
    Political,
    /// Densidad de población; fronteras de país.
    Population,
    /// Regiones administrativas; fronteras de región.
    Regions,
}

impl MapMode {
    pub const ALL: [Self; 3] = [Self::Political, Self::Population, Self::Regions];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Political => "Político",
            Self::Population => "Población",
            Self::Regions => "Regiones",
        }
    }
}

/// Rellena `out` con un [`ProvinceVisual`] por provincia (indexado por id).
pub fn build_visuals(mode: MapMode, sim: &Simulation, out: &mut Vec<ProvinceVisual>) {
    let n = sim.province_count();
    out.clear();
    out.reserve(n);
    let max_pop = if mode == MapMode::Population {
        (0..n as u32)
            .filter_map(|i| sim.province(ProvinceId(i)))
            .map(|p| p.population)
            .max()
            .unwrap_or(1)
            .max(1)
    } else {
        1
    };
    for i in 0..n as u32 {
        let id = ProvinceId(i);
        let Some(p) = sim.province(id) else {
            out.push(ProvinceVisual::new(UNOWNED, ProvinceVisual::NO_GROUP));
            continue;
        };
        let group = p.owner.map_or(ProvinceVisual::NO_GROUP, |c| c.0);
        let visual = match mode {
            MapMode::Political => {
                ProvinceVisual::new(p.owner.map_or(UNOWNED, |c| country_color(c.0)), group)
            }
            MapMode::Population => {
                let t = (p.population as f32 / max_pop as f32).sqrt();
                ProvinceVisual::new(heat(t), group)
            }
            MapMode::Regions => {
                let r = sim.map().region_of(id).0;
                ProvinceVisual::new(region_color(r), r)
            }
        };
        out.push(visual);
    }
}
