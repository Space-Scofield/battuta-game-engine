//! Generadores de mapas sintéticos para tests, benchmarks y prototipos.
//!
//! Todo es aritmética entera con hashes deterministas: el mismo `seed`
//! produce exactamente el mismo mapa en cualquier plataforma, aunque la
//! rasterización se reparta entre hilos con `rayon` (cada píxel es
//! independiente y se escribe en su propia posición).

use engine_core::{ProvinceId, RegionId};
use rayon::prelude::*;

use crate::graph::{MapError, ProvinceGraph, ProvinceGraphBuilder};
use crate::idmap::{IdMap, MapTopology, build_topology};

/// Coste de cruzar una frontera en los mapas de malla.
pub const GRID_EDGE_COST: u32 = 10;

/// Malla rectangular `width × height` con vecindad 4 y regiones cuadradas de
/// `region_size × region_size` provincias. El id de la provincia `(x, y)` es
/// `y * width + x`.
///
/// # Panics
/// Si algún parámetro es cero o el mapa no cabe en ids de 32 bits.
#[must_use]
pub fn grid(width: u32, height: u32, region_size: u32) -> ProvinceGraph {
    assert!(
        width > 0 && height > 0 && region_size > 0,
        "grid: dimensiones nulas"
    );
    let count = width
        .checked_mul(height)
        .expect("grid: demasiadas provincias");
    let regions_x = width.div_ceil(region_size);
    let mut b = ProvinceGraphBuilder::new(count);
    for y in 0..height {
        for x in 0..width {
            let id = ProvinceId(y * width + x);
            b.set_region(
                id,
                RegionId((y / region_size) * regions_x + x / region_size),
            );
            if x + 1 < width {
                b.add_edge(id, ProvinceId(id.0 + 1), GRID_EDGE_COST);
            }
            if y + 1 < height {
                b.add_edge(id, ProvinceId(id.0 + width), GRID_EDGE_COST);
            }
        }
    }
    b.build()
        .expect("grid: la construcción sintética es siempre válida")
}

/// Parámetros del generador Voronoi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoronoiParams {
    /// Ancho de la imagen en píxeles.
    pub width: u32,
    /// Alto de la imagen en píxeles.
    pub height: u32,
    /// Lado de la celda de la que sale cada semilla (≈ tamaño de provincia).
    pub cell_size: u32,
    /// Lado, en celdas, de cada región administrativa.
    pub region_cells: u32,
    /// Amplitud máxima (píxeles) de la deformación de fronteras.
    pub warp: u32,
}

impl Default for VoronoiParams {
    fn default() -> Self {
        Self {
            width: 2048,
            height: 1024,
            cell_size: 32,
            region_cells: 4,
            warp: 8,
        }
    }
}

/// Mapa generado: imagen, regiones y topología derivada.
#[derive(Debug, Clone)]
pub struct GeneratedMap {
    pub id_map: IdMap,
    pub regions: Vec<RegionId>,
    pub topology: MapTopology,
}

/// Hash entero de 64 bits (finalizador de SplitMix64) para ruido y semillas.
#[must_use]
pub const fn hash64(seed: u64, a: u64, b: u64) -> u64 {
    let mut z = seed
        .wrapping_add(a.wrapping_mul(0x9E37_79B9_7F4A_7C15))
        .wrapping_add(b.wrapping_mul(0xC2B2_AE3D_27D4_EB4F));
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Ruido de valor 2D con interpolación bilineal entera, en `[-amp, amp]`.
fn value_noise(seed: u64, x: i64, y: i64, lattice: i64, amp: i64) -> i64 {
    let (gx, gy) = (x.div_euclid(lattice), y.div_euclid(lattice));
    let (fx, fy) = (x.rem_euclid(lattice), y.rem_euclid(lattice));
    let corner = |cx: i64, cy: i64| {
        let h = hash64(seed, cx as u64, cy as u64);
        (h % (2 * amp as u64 + 1)) as i64 - amp
    };
    let top = corner(gx, gy) * (lattice - fx) + corner(gx + 1, gy) * fx;
    let bottom = corner(gx, gy + 1) * (lattice - fx) + corner(gx + 1, gy + 1) * fx;
    (top * (lattice - fy) + bottom * fy) / (lattice * lattice)
}

/// Genera un mapa de provincias tipo Voronoi con fronteras deformadas.
///
/// Cada celda de `cell_size × cell_size` aporta una semilla desplazada
/// aleatoriamente; cada píxel (tras aplicar un desplazamiento de ruido)
/// pertenece a la semilla más cercana en distancia euclídea al cuadrado.
///
/// # Errors
/// Si los parámetros son nulos o la imagen resultante es inválida.
pub fn voronoi(params: VoronoiParams, seed: u64) -> Result<GeneratedMap, MapError> {
    let VoronoiParams {
        width,
        height,
        cell_size,
        region_cells,
        warp,
    } = params;
    if width == 0 || height == 0 || cell_size < 4 || region_cells == 0 {
        return Err(MapError::InvalidImage {
            width,
            height,
            pixels: 0,
        });
    }
    let cells_x = width.div_ceil(cell_size);
    let cells_y = height.div_ceil(cell_size);
    let count = cells_x.checked_mul(cells_y).ok_or(MapError::TooLarge)?;

    // Semillas desplazadas dentro de su celda dejando un margen de 1/4.
    let margin = cell_size / 4;
    let span = u64::from(cell_size - 2 * margin);
    let seeds: Vec<(i64, i64)> = (0..count)
        .map(|i| {
            let (cx, cy) = (i % cells_x, i / cells_x);
            let h = hash64(seed, 0x5EED, u64::from(i));
            let ox = u64::from(margin) + (h % span);
            let oy = u64::from(margin) + ((h >> 32) % span);
            (
                i64::from(cx * cell_size) + ox as i64,
                i64::from(cy * cell_size) + oy as i64,
            )
        })
        .collect();

    let regions_x = cells_x.div_ceil(region_cells);
    let regions: Vec<RegionId> = (0..count)
        .map(|i| {
            let (cx, cy) = (i % cells_x, i / cells_x);
            RegionId((cy / region_cells) * regions_x + cx / region_cells)
        })
        .collect();

    let lattice = i64::from(cell_size.max(8));
    let amp = i64::from(warp.min(cell_size / 2));
    let (w, h) = (i64::from(width), i64::from(height));
    let cs = i64::from(cell_size);
    let mut ids = vec![0_u32; width as usize * height as usize];
    ids.par_chunks_mut(width as usize)
        .enumerate()
        .for_each(|(y, row)| {
            let y = y as i64;
            for (x, out) in row.iter_mut().enumerate() {
                let x = x as i64;
                let (wx, wy) = if amp > 0 {
                    (
                        (x + value_noise(seed ^ 0xA, x, y, lattice, amp)).clamp(0, w - 1),
                        (y + value_noise(seed ^ 0xB, x, y, lattice, amp)).clamp(0, h - 1),
                    )
                } else {
                    (x, y)
                };
                let (cx, cy) = (wx / cs, wy / cs);
                let mut best = (i64::MAX, u32::MAX);
                for ny in (cy - 1).max(0)..=(cy + 1).min(i64::from(cells_y) - 1) {
                    for nx in (cx - 1).max(0)..=(cx + 1).min(i64::from(cells_x) - 1) {
                        let id = (ny * i64::from(cells_x) + nx) as u32;
                        let (sx, sy) = seeds[id as usize];
                        let d = (sx - wx).pow(2) + (sy - wy).pow(2);
                        // Empates por id menor: resultado independiente del recorrido.
                        if (d, id) < best {
                            best = (d, id);
                        }
                    }
                }
                *out = best.1;
            }
        });

    let id_map = IdMap::new(width, height, ids)?;
    let topology = build_topology(&id_map, &regions)?;
    Ok(GeneratedMap {
        id_map,
        regions,
        topology,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_shape() {
        let g = grid(4, 3, 2);
        assert_eq!(g.province_count(), 12);
        assert_eq!(g.edge_count(), 3 * 3 + 4 * 2);
        assert_eq!(g.region_count(), 4);
        assert_eq!(
            g.region_members(RegionId(0)),
            &[ProvinceId(0), ProvinceId(1), ProvinceId(4), ProvinceId(5)]
        );
        assert_eq!(
            g.neighbors(ProvinceId(5)),
            &[ProvinceId(1), ProvinceId(4), ProvinceId(6), ProvinceId(9)]
        );
    }

    fn small() -> VoronoiParams {
        VoronoiParams {
            width: 256,
            height: 128,
            cell_size: 16,
            region_cells: 4,
            warp: 4,
        }
    }

    #[test]
    fn voronoi_is_deterministic() -> Result<(), MapError> {
        let a = voronoi(small(), 1)?;
        let b = voronoi(small(), 1)?;
        let c = voronoi(small(), 2)?;
        assert_eq!(a.id_map, b.id_map);
        assert_ne!(a.id_map, c.id_map);
        Ok(())
    }

    #[test]
    fn voronoi_covers_every_province_and_is_connected() -> Result<(), MapError> {
        let m = voronoi(small(), 7)?;
        let g = &m.topology.graph;
        assert_eq!(g.province_count(), 16 * 8);
        assert!(
            m.topology.geometry.iter().all(|p| p.area > 0),
            "provincias vacías"
        );
        assert_eq!(g.region_count(), 4 * 2);
        let last = ProvinceId(g.province_count() as u32 - 1);
        assert!(crate::find_path(g, ProvinceId(0), last).is_some());
        Ok(())
    }
}
