//! Efectos visuales del mapa alimentados por el estado de la simulación.
//!
//! - **Estelas** detrás de los ejércitos en marcha.
//! - **Combate**: chispas, fogonazos y humo donde coinciden ejércitos de
//!   países distintos. Aún no hay mecánica de combate (fase 4): cuando
//!   exista, [`contact_sites`] se sustituirá por las batallas reales.
//!
//! Todo se actualiza con el `dt` del frame de render, nunca con el reloj de
//! simulación, y solo lee instantáneas: nada de aquí afecta a la simulación.

use std::collections::BTreeMap;

use engine_core::{ArmyId, CountryId, ProvinceId};
use engine_render::{Camera2D, ParticleInstance, VfxLayer};
use engine_sim::Simulation;

use crate::army_view::ArmyMarker;

/// Por debajo de este zoom (píxeles por unidad de mundo) no se emiten
/// chispas: serían subpíxel. El humo sí, porque es grande.
const SPARK_MIN_ZOOM: f32 = 0.3;
/// Separación entre puntos de estela, en píxeles de pantalla.
const TRAIL_SPACING_PX: f32 = 5.0;

/// Provincias con ejércitos de al menos dos países distintos, en orden.
pub fn contact_sites(sim: &Simulation) -> Vec<ProvinceId> {
    let mut first_owner: BTreeMap<ProvinceId, (CountryId, bool)> = BTreeMap::new();
    for army in sim.armies() {
        first_owner
            .entry(army.location)
            .and_modify(|(owner, mixed)| *mixed |= *owner != army.owner)
            .or_insert((army.owner, false));
    }
    first_owner
        .into_iter()
        .filter(|(_, (_, mixed))| *mixed)
        .map(|(p, _)| p)
        .collect()
}

#[derive(Default)]
pub struct MapEffects {
    pub layer: VfxLayer,
    pub instances: Vec<ParticleInstance>,
    /// Último punto de estela dejado por cada ejército.
    last_position: BTreeMap<ArmyId, [f32; 2]>,
    sites: Vec<ProvinceId>,
}

impl MapEffects {
    /// Recalcula los puntos de combate a partir del estado actual.
    pub fn refresh_sites(&mut self, sim: &Simulation) {
        self.sites = contact_sites(sim);
    }

    /// Emite, integra y vuelca las partículas del frame.
    pub fn update(
        &mut self,
        dt: f32,
        enabled: bool,
        markers: &[ArmyMarker],
        centroids: &[[f32; 2]],
        camera: &Camera2D,
        viewport: [f32; 2],
    ) {
        if !enabled {
            self.layer.clear();
            self.last_position.clear();
            self.instances.clear();
            return;
        }
        let zoom = camera.zoom.max(1e-3);
        let visible = |p: [f32; 2], margin: f32| {
            let s = camera.world_to_screen(p, viewport);
            s[0] > -margin
                && s[1] > -margin
                && s[0] < viewport[0] + margin
                && s[1] < viewport[1] + margin
        };

        // Estelas: desde el último punto dejado por cada ejército en marcha.
        let mut seen = BTreeMap::new();
        for m in markers {
            let last = match self.last_position.get(&m.id) {
                Some(&prev) if m.moving && visible(m.world, 64.0) => {
                    self.layer
                        .emit_trail(prev, m.world, m.rgb, TRAIL_SPACING_PX / zoom, 4.0 / zoom)
                }
                _ => m.world,
            };
            seen.insert(m.id, last);
        }
        self.last_position = seen;

        // Combate: solo los puntos en pantalla.
        for site in &self.sites {
            let Some(&at) = centroids.get(site.0 as usize) else {
                continue;
            };
            if !visible(at, 32.0) {
                continue;
            }
            if zoom >= SPARK_MIN_ZOOM {
                self.layer.emit_battle(at, 12.0, 1.5, dt);
            }
            self.layer.emit_smoke([at[0] + 6.0, at[1] - 6.0], 1.0, dt);
        }

        self.layer.update(dt);
        self.layer.write_instances(&mut self.instances);
    }
}
