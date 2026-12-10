//! Generadores de mapas sintéticos para tests, benchmarks y prototipos.

use engine_core::{ProvinceId, RegionId};

use crate::graph::{ProvinceGraph, ProvinceGraphBuilder};

/// Coste de cruzar una frontera en los mapas sintéticos.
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
}
