//! Mapa de IDs de provincia (el equivalente a un `provinces.bmp`).
//!
//! Cada píxel guarda el [`ProvinceId`] al que pertenece. A partir de él se
//! deriva la topología ([`build_topology`]): dos provincias son adyacentes si
//! comparten al menos un borde de píxel (vecindad 4). En GPU la misma imagen
//! se sube como textura `R32Uint` para dibujar el mapa y sus fronteras.

use std::collections::BTreeMap;

use engine_core::{ProvinceId, RegionId};

use crate::graph::{MapError, ProvinceGraph, ProvinceGraphBuilder};

/// Imagen de ids de provincia, almacenada fila a fila.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdMap {
    width: u32,
    height: u32,
    ids: Vec<u32>,
}

impl IdMap {
    /// Crea el mapa validando dimensiones.
    ///
    /// # Errors
    /// [`MapError::InvalidImage`] si `ids.len() != width * height` o alguna
    /// dimensión es cero.
    pub fn new(width: u32, height: u32, ids: Vec<u32>) -> Result<Self, MapError> {
        let expected = u64::from(width) * u64::from(height);
        if width == 0 || height == 0 || ids.len() as u64 != expected {
            return Err(MapError::InvalidImage {
                width,
                height,
                pixels: ids.len(),
            });
        }
        Ok(Self { width, height, ids })
    }

    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Provincia en el píxel `(x, y)`, o `None` fuera de la imagen.
    #[must_use]
    pub fn get(&self, x: u32, y: u32) -> Option<ProvinceId> {
        (x < self.width && y < self.height)
            .then(|| ProvinceId(self.ids[(y as usize) * self.width as usize + x as usize]))
    }

    /// Píxeles crudos (para subir a GPU).
    #[must_use]
    pub fn as_raw(&self) -> &[u32] {
        &self.ids
    }

    /// Mayor id presente más uno (número mínimo de provincias que describe).
    #[must_use]
    pub fn province_count(&self) -> u32 {
        self.ids.iter().max().map_or(0, |m| m + 1)
    }
}

/// Datos geométricos derivados de la imagen, por provincia.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ProvinceGeometry {
    /// Número de píxeles.
    pub area: u32,
    /// Centroide en píxeles (redondeado hacia abajo). `(0, 0)` si `area == 0`.
    pub centroid: (u32, u32),
}

/// Topología derivada de un [`IdMap`].
#[derive(Debug, Clone)]
pub struct MapTopology {
    pub graph: ProvinceGraph,
    pub geometry: Vec<ProvinceGeometry>,
}

/// Construye el grafo de adyacencia y la geometría a partir de la imagen.
///
/// El coste de cada arista es la distancia euclídea entre centroides
/// redondeada **hacia arriba** (mínimo 1), calculada con enteros. Redondear
/// hacia arriba garantiza que [`centroid_distance`] (hacia abajo) sea una
/// heurística A* admisible.
///
/// # Errors
/// Si `regions.len()` no cubre todas las provincias de la imagen o el grafo
/// resultante es inválido.
pub fn build_topology(map: &IdMap, regions: &[RegionId]) -> Result<MapTopology, MapError> {
    let count = regions.len();
    if (map.province_count() as usize) > count {
        return Err(MapError::ProvinceOutOfRange {
            province: ProvinceId(map.province_count() - 1),
            count: count as u32,
        });
    }

    // Geometría: áreas y sumas de coordenadas en u64.
    let mut sums = vec![(0_u64, 0_u64, 0_u32); count];
    let w = map.width as usize;
    for (i, &id) in map.ids.iter().enumerate() {
        let s = &mut sums[id as usize];
        s.0 += (i % w) as u64;
        s.1 += (i / w) as u64;
        s.2 += 1;
    }
    let geometry: Vec<ProvinceGeometry> = sums
        .iter()
        .map(|&(sx, sy, area)| ProvinceGeometry {
            area,
            centroid: if area == 0 {
                (0, 0)
            } else {
                ((sx / u64::from(area)) as u32, (sy / u64::from(area)) as u32)
            },
        })
        .collect();

    // Adyacencias: pares (min, max) únicos en orden determinista.
    let mut borders: BTreeMap<(u32, u32), ()> = BTreeMap::new();
    for y in 0..map.height as usize {
        let row = &map.ids[y * w..(y + 1) * w];
        for x in 0..w {
            let a = row[x];
            if x + 1 < w && row[x + 1] != a {
                borders.insert((a.min(row[x + 1]), a.max(row[x + 1])), ());
            }
            if y + 1 < map.height as usize {
                let b = map.ids[(y + 1) * w + x];
                if b != a {
                    borders.insert((a.min(b), a.max(b)), ());
                }
            }
        }
    }

    let mut builder = ProvinceGraphBuilder::new(count as u32);
    for (i, &r) in regions.iter().enumerate() {
        builder.set_region(ProvinceId(i as u32), r);
    }
    for &(a, b) in borders.keys() {
        let (ax, ay) = geometry[a as usize].centroid;
        let (bx, by) = geometry[b as usize].centroid;
        let dx = u64::from(ax.abs_diff(bx));
        let dy = u64::from(ay.abs_diff(by));
        let cost = ceil_sqrt(dx * dx + dy * dy).max(1);
        builder.add_edge(
            ProvinceId(a),
            ProvinceId(b),
            u32::try_from(cost).unwrap_or(u32::MAX),
        );
    }
    Ok(MapTopology {
        graph: builder.build()?,
        geometry,
    })
}

/// Raíz cuadrada entera redondeada hacia arriba.
#[must_use]
pub const fn ceil_sqrt(v: u64) -> u64 {
    let r = v.isqrt();
    if r * r < v { r + 1 } else { r }
}

/// Distancia euclídea entre centroides redondeada hacia abajo: cota inferior
/// del coste de cualquier ruta entre dos provincias (heurística admisible).
#[must_use]
pub fn centroid_distance(geometry: &[ProvinceGeometry], a: ProvinceId, b: ProvinceId) -> u64 {
    let (ax, ay) = geometry[a.index()].centroid;
    let (bx, by) = geometry[b.index()].centroid;
    let dx = u64::from(ax.abs_diff(bx));
    let dy = u64::from(ay.abs_diff(by));
    (dx * dx + dy * dy).isqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ceil_sqrt_rounds_up() {
        assert_eq!(ceil_sqrt(0), 0);
        assert_eq!(ceil_sqrt(16), 4);
        assert_eq!(ceil_sqrt(17), 5);
        assert_eq!(ceil_sqrt(u64::MAX), 1 << 32);
    }

    #[test]
    fn rejects_bad_dimensions() {
        assert!(IdMap::new(2, 2, vec![0; 3]).is_err());
        assert!(IdMap::new(0, 0, vec![]).is_err());
    }

    #[test]
    fn topology_from_pixels() -> Result<(), MapError> {
        // 0 0 1
        // 2 2 1
        // 2 3 3
        let map = IdMap::new(3, 3, vec![0, 0, 1, 2, 2, 1, 2, 3, 3])?;
        let regions = vec![RegionId(0); 4];
        let topo = build_topology(&map, &regions)?;
        let g = &topo.graph;
        let p = ProvinceId;
        assert_eq!(g.neighbors(p(0)), &[p(1), p(2)]);
        assert_eq!(g.neighbors(p(1)), &[p(0), p(2), p(3)]);
        assert_eq!(g.neighbors(p(3)), &[p(1), p(2)]);
        assert!(!g.are_adjacent(p(0), p(3)));
        assert_eq!(topo.geometry[2].area, 3);
        assert_eq!(topo.geometry[2].centroid, (0, 1));
        Ok(())
    }

    #[test]
    fn missing_regions_are_an_error() -> Result<(), MapError> {
        let map = IdMap::new(2, 1, vec![0, 5])?;
        assert!(build_topology(&map, &[RegionId(0); 2]).is_err());
        Ok(())
    }
}
