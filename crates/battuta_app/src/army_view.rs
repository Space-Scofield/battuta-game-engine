//! Traducción de ejércitos simulados a marcadores en pantalla.
//!
//! La simulación avanza a saltos de tick; aquí se **interpola** la posición
//! de cada ejército entre su provincia y la siguiente usando el progreso de
//! viaje acumulado más la fracción de tick transcurrida (`alpha`), para que
//! el movimiento se vea continuo a cualquier velocidad.

use std::collections::BTreeMap;

use engine_core::{ArmyId, ProvinceId};
use engine_map::ProvinceGeometry;
use engine_render::{Camera2D, MarkerKind, UnitInstance};
use engine_sim::{ArmySnapshot, Simulation};
use engine_ui::colors::country_color;

const ARMY_SIZE_PX: f32 = 18.0;
const PATH_DOT_PX: f32 = 7.0;
const DESTINATION_PX: f32 = 16.0;
/// Separación en pantalla entre ejércitos apilados en una provincia.
const STACK_SPACING_PX: f32 = 14.0;
/// Radio de clic sobre un marcador.
pub const PICK_RADIUS_PX: f32 = 12.0;

/// Posición en mundo de un ejército dibujado (para la selección por clic).
#[derive(Debug, Clone, Copy)]
pub struct ArmyMarker {
    pub id: ArmyId,
    pub world: [f32; 2],
    /// Color del país dueño (para estelas y efectos).
    pub rgb: [u8; 3],
    /// `true` si está en marcha (deja estela).
    pub moving: bool,
}

/// Centros de provincia en coordenadas de mundo (centro del píxel).
pub fn centroids(geometry: &[ProvinceGeometry]) -> Vec<[f32; 2]> {
    geometry
        .iter()
        .map(|g| [g.centroid.0 as f32 + 0.5, g.centroid.1 as f32 + 0.5])
        .collect()
}

/// Fracción `[0, 1]` recorrida de la arista actual, incluyendo la parte del
/// tick en curso (`alpha ∈ [0, 1)`).
pub fn step_fraction(army: &ArmySnapshot, alpha: f32) -> f32 {
    if army.next_step.is_none() || army.step_cost == 0 {
        return 0.0;
    }
    ((army.progress as f32 + army.speed as f32 * alpha) / army.step_cost as f32).clamp(0.0, 1.0)
}

fn lerp(a: [f32; 2], b: [f32; 2], t: f32) -> [f32; 2] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

/// Construye las instancias del frame y las posiciones para el *picking*.
pub fn build(
    sim: &Simulation,
    centroids: &[[f32; 2]],
    camera: &Camera2D,
    alpha: f32,
    selected: Option<ArmyId>,
    instances: &mut Vec<UnitInstance>,
    markers: &mut Vec<ArmyMarker>,
) {
    instances.clear();
    markers.clear();
    let at = |p: ProvinceId| centroids.get(p.index()).copied().unwrap_or([0.0, 0.0]);
    let armies = sim.armies();

    // Ejércitos parados en la misma provincia se colocan en fila.
    let mut stacks: BTreeMap<ProvinceId, (u32, u32)> = BTreeMap::new();
    for a in armies.iter().filter(|a| a.next_step.is_none()) {
        stacks.entry(a.location).or_default().0 += 1;
    }

    let mut selected_instance = None;
    for army in &armies {
        let mut world = match army.next_step {
            Some(next) => lerp(at(army.location), at(next), step_fraction(army, alpha)),
            None => at(army.location),
        };
        if army.next_step.is_none()
            && let Some((count, index)) = stacks.get_mut(&army.location)
        {
            let offset =
                (*index as f32 - (*count as f32 - 1.0) * 0.5) * STACK_SPACING_PX / camera.zoom;
            world[0] += offset;
            *index += 1;
        }
        let color = country_color(army.owner.0);
        markers.push(ArmyMarker {
            id: army.id,
            world,
            rgb: color,
            moving: army.destination.is_some(),
        });
        if Some(army.id) == selected {
            // Ruta pendiente bajo el marcador.
            let route = sim.army_route(army.id);
            for (i, &p) in route.iter().enumerate() {
                let kind = if i + 1 == route.len() {
                    MarkerKind::Destination
                } else {
                    MarkerKind::PathDot
                };
                let size = if kind == MarkerKind::Destination {
                    DESTINATION_PX
                } else {
                    PATH_DOT_PX
                };
                instances.push(UnitInstance::new(at(p), size, [255, 225, 120], kind));
            }
            selected_instance = Some(UnitInstance::new(
                world,
                ARMY_SIZE_PX,
                color,
                MarkerKind::ArmySelected,
            ));
        } else {
            instances.push(UnitInstance::new(
                world,
                ARMY_SIZE_PX,
                color,
                MarkerKind::Army,
            ));
        }
    }
    // El seleccionado se dibuja el último (encima de todo).
    instances.extend(selected_instance);
}

/// Ejército bajo el cursor (el más cercano dentro del radio de clic).
pub fn pick(
    markers: &[ArmyMarker],
    camera: &Camera2D,
    cursor: [f32; 2],
    viewport: [f32; 2],
) -> Option<ArmyId> {
    markers
        .iter()
        .map(|m| {
            let s = camera.world_to_screen(m.world, viewport);
            (m.id, (s[0] - cursor[0]).hypot(s[1] - cursor[1]))
        })
        .filter(|&(_, d)| d <= PICK_RADIUS_PX)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(id, _)| id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_core::CountryId;

    fn army(progress: u32, cost: u32, moving: bool) -> ArmySnapshot {
        ArmySnapshot {
            id: ArmyId(0),
            owner: CountryId(0),
            location: ProvinceId(0),
            men: 1,
            speed: 2,
            next_step: moving.then_some(ProvinceId(1)),
            progress,
            step_cost: cost,
            destination: moving.then_some(ProvinceId(1)),
        }
    }

    #[test]
    fn fraction_interpolates_within_tick() {
        assert_eq!(step_fraction(&army(0, 10, false), 0.5), 0.0);
        assert!((step_fraction(&army(4, 10, true), 0.0) - 0.4).abs() < 1e-6);
        assert!((step_fraction(&army(4, 10, true), 0.5) - 0.5).abs() < 1e-6);
        assert_eq!(step_fraction(&army(9, 10, true), 0.99), 1.0);
    }

    #[test]
    fn picks_nearest_marker() {
        let cam = Camera2D {
            center: [0.0, 0.0],
            zoom: 1.0,
            ..Default::default()
        };
        let vp = [100.0, 100.0];
        let markers = [
            ArmyMarker {
                id: ArmyId(1),
                world: [0.0, 0.0],
                rgb: [0; 3],
                moving: false,
            },
            ArmyMarker {
                id: ArmyId(2),
                world: [8.0, 0.0],
                rgb: [0; 3],
                moving: false,
            },
        ];
        assert_eq!(pick(&markers, &cam, [57.0, 50.0], vp), Some(ArmyId(2)));
        assert_eq!(pick(&markers, &cam, [51.0, 50.0], vp), Some(ArmyId(1)));
        assert_eq!(pick(&markers, &cam, [90.0, 90.0], vp), None);
    }
}
