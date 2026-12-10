//! Grafo de provincias inmutable en formato CSR.

use engine_core::{ProvinceId, RegionId, StableHash, StateHasher};
use thiserror::Error;

/// Errores de construcción del grafo.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MapError {
    #[error("la provincia {province} no existe (el mapa tiene {count})")]
    ProvinceOutOfRange { province: ProvinceId, count: u32 },
    #[error("la provincia {0} no puede ser adyacente a sí misma")]
    SelfLoop(ProvinceId),
    #[error("arista duplicada entre {0} y {1}")]
    DuplicateEdge(ProvinceId, ProvinceId),
    #[error("la arista entre {0} y {1} tiene coste cero")]
    ZeroCost(ProvinceId, ProvinceId),
    #[error("la provincia {0} no tiene región asignada")]
    MissingRegion(ProvinceId),
    #[error("imagen de ids inválida: {width}x{height} con {pixels} píxeles")]
    InvalidImage {
        width: u32,
        height: u32,
        pixels: usize,
    },
    #[error("demasiados elementos para índices de 32 bits")]
    TooLarge,
}

/// Grafo no dirigido de provincias con coste por arista.
///
/// Invariantes (garantizadas por [`ProvinceGraphBuilder::build`]):
/// - `offsets.len() == province_count + 1` y es no decreciente.
/// - Los vecinos de cada provincia están ordenados por id (iteración y
///   búsqueda binaria deterministas).
/// - Toda arista aparece en ambos sentidos con el mismo coste.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvinceGraph {
    offsets: Vec<u32>,
    neighbors: Vec<ProvinceId>,
    costs: Vec<u32>,
    region_of: Vec<RegionId>,
    region_offsets: Vec<u32>,
    region_members: Vec<ProvinceId>,
}

impl ProvinceGraph {
    /// Número de provincias.
    #[must_use]
    pub fn province_count(&self) -> usize {
        self.region_of.len()
    }

    /// Número de regiones.
    #[must_use]
    pub fn region_count(&self) -> usize {
        self.region_offsets.len().saturating_sub(1)
    }

    /// Número de aristas no dirigidas.
    #[must_use]
    pub fn edge_count(&self) -> usize {
        self.neighbors.len() / 2
    }

    /// Iterador sobre todos los ids de provincia en orden.
    pub fn provinces(&self) -> impl ExactSizeIterator<Item = ProvinceId> + use<> {
        // `province_count` cabe en u32 por construcción.
        (0..self.province_count() as u32).map(ProvinceId)
    }

    /// `true` si el id pertenece al mapa.
    #[must_use]
    pub fn contains(&self, p: ProvinceId) -> bool {
        p.index() < self.province_count()
    }

    fn range(&self, p: ProvinceId) -> core::ops::Range<usize> {
        let i = p.index();
        self.offsets[i] as usize..self.offsets[i + 1] as usize
    }

    /// Vecinos de `p` ordenados por id.
    ///
    /// # Panics
    /// Si `p` no pertenece al mapa.
    #[must_use]
    pub fn neighbors(&self, p: ProvinceId) -> &[ProvinceId] {
        &self.neighbors[self.range(p)]
    }

    /// Vecinos de `p` junto al coste de cruzar cada arista.
    pub fn edges(&self, p: ProvinceId) -> impl Iterator<Item = (ProvinceId, u32)> + '_ {
        let r = self.range(p);
        self.neighbors[r.clone()]
            .iter()
            .copied()
            .zip(self.costs[r].iter().copied())
    }

    /// Coste de la arista `a — b`, si existe.
    #[must_use]
    pub fn edge_cost(&self, a: ProvinceId, b: ProvinceId) -> Option<u32> {
        if !self.contains(a) {
            return None;
        }
        let r = self.range(a);
        let i = self.neighbors[r.clone()].binary_search(&b).ok()?;
        Some(self.costs[r.start + i])
    }

    /// `true` si `a` y `b` comparten frontera.
    #[must_use]
    pub fn are_adjacent(&self, a: ProvinceId, b: ProvinceId) -> bool {
        self.edge_cost(a, b).is_some()
    }

    /// Región a la que pertenece `p`.
    ///
    /// # Panics
    /// Si `p` no pertenece al mapa.
    #[must_use]
    pub fn region_of(&self, p: ProvinceId) -> RegionId {
        self.region_of[p.index()]
    }

    /// Provincias de una región, ordenadas por id.
    ///
    /// # Panics
    /// Si la región no existe.
    #[must_use]
    pub fn region_members(&self, r: RegionId) -> &[ProvinceId] {
        let i = r.index();
        &self.region_members[self.region_offsets[i] as usize..self.region_offsets[i + 1] as usize]
    }
}

impl StableHash for ProvinceGraph {
    fn stable_hash(&self, h: &mut StateHasher) {
        h.domain("ProvinceGraph");
        self.offsets.stable_hash(h);
        self.neighbors.stable_hash(h);
        self.costs.stable_hash(h);
        self.region_of.stable_hash(h);
    }
}

/// Constructor validado de [`ProvinceGraph`].
#[derive(Debug, Clone, Default)]
pub struct ProvinceGraphBuilder {
    province_count: u32,
    edges: Vec<(ProvinceId, ProvinceId, u32)>,
    regions: Vec<Option<RegionId>>,
    out_of_range_region: Option<ProvinceId>,
}

impl ProvinceGraphBuilder {
    /// Mapa con `province_count` provincias sin aristas ni regiones.
    #[must_use]
    pub fn new(province_count: u32) -> Self {
        Self {
            province_count,
            edges: Vec::new(),
            regions: vec![None; province_count as usize],
            out_of_range_region: None,
        }
    }

    /// Añade una frontera no dirigida con su coste de travesía.
    pub fn add_edge(&mut self, a: ProvinceId, b: ProvinceId, cost: u32) -> &mut Self {
        self.edges.push((a, b, cost));
        self
    }

    /// Asigna una provincia a una región.
    ///
    /// Los ids fuera de rango se ignoran aquí y se reportan en `build`.
    pub fn set_region(&mut self, p: ProvinceId, r: RegionId) -> &mut Self {
        if let Some(slot) = self.regions.get_mut(p.index()) {
            *slot = Some(r);
        } else {
            self.out_of_range_region.get_or_insert(p);
        }
        self
    }

    /// Valida y compacta el grafo.
    ///
    /// # Errors
    /// Ver [`MapError`].
    pub fn build(&self) -> Result<ProvinceGraph, MapError> {
        let n = self.province_count;
        let check = |p: ProvinceId| {
            if p.0 < n {
                Ok(())
            } else {
                Err(MapError::ProvinceOutOfRange {
                    province: p,
                    count: n,
                })
            }
        };
        if let Some(p) = self.out_of_range_region {
            check(p)?;
        }

        // Aristas dirigidas en ambos sentidos, ordenadas por (origen, destino).
        let mut directed = Vec::with_capacity(self.edges.len() * 2);
        for &(a, b, cost) in &self.edges {
            check(a)?;
            check(b)?;
            if a == b {
                return Err(MapError::SelfLoop(a));
            }
            if cost == 0 {
                return Err(MapError::ZeroCost(a, b));
            }
            directed.push((a, b, cost));
            directed.push((b, a, cost));
        }
        directed.sort_unstable_by_key(|&(a, b, _)| (a, b));
        if let Some(w) = directed
            .windows(2)
            .find(|w| (w[0].0, w[0].1) == (w[1].0, w[1].1))
        {
            let (a, b) = (w[0].0.min(w[0].1), w[0].0.max(w[0].1));
            return Err(MapError::DuplicateEdge(a, b));
        }
        u32::try_from(directed.len()).map_err(|_| MapError::TooLarge)?;

        let mut offsets = vec![0_u32; n as usize + 1];
        for &(a, _, _) in &directed {
            offsets[a.index() + 1] += 1;
        }
        for i in 0..n as usize {
            offsets[i + 1] += offsets[i];
        }
        let neighbors = directed.iter().map(|&(_, b, _)| b).collect();
        let costs = directed.iter().map(|&(_, _, c)| c).collect();

        let region_of = self
            .regions
            .iter()
            .enumerate()
            .map(|(i, r)| r.ok_or(MapError::MissingRegion(ProvinceId(i as u32))))
            .collect::<Result<Vec<_>, _>>()?;

        let region_count = region_of.iter().map(|r| r.0 + 1).max().unwrap_or(0) as usize;
        let mut region_offsets = vec![0_u32; region_count + 1];
        for r in &region_of {
            region_offsets[r.index() + 1] += 1;
        }
        for i in 0..region_count {
            region_offsets[i + 1] += region_offsets[i];
        }
        let mut cursor = region_offsets.clone();
        let mut region_members = vec![ProvinceId(0); region_of.len()];
        for (i, r) in region_of.iter().enumerate() {
            let slot = &mut cursor[r.index()];
            region_members[*slot as usize] = ProvinceId(i as u32);
            *slot += 1;
        }

        Ok(ProvinceGraph {
            offsets,
            neighbors,
            costs,
            region_of,
            region_offsets,
            region_members,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(i: u32) -> ProvinceId {
        ProvinceId(i)
    }

    fn triangle() -> ProvinceGraphBuilder {
        let mut b = ProvinceGraphBuilder::new(3);
        b.add_edge(p(2), p(0), 5)
            .add_edge(p(0), p(1), 3)
            .add_edge(p(1), p(2), 1);
        for i in 0..3 {
            b.set_region(p(i), RegionId(i / 2));
        }
        b
    }

    #[test]
    fn builds_symmetric_sorted_adjacency() -> Result<(), MapError> {
        let g = triangle().build()?;
        assert_eq!(g.province_count(), 3);
        assert_eq!(g.edge_count(), 3);
        assert_eq!(g.neighbors(p(0)), &[p(1), p(2)]);
        assert_eq!(g.neighbors(p(2)), &[p(0), p(1)]);
        assert_eq!(g.edge_cost(p(0), p(2)), Some(5));
        assert_eq!(g.edge_cost(p(2), p(0)), Some(5));
        assert!(!g.are_adjacent(p(0), p(0)));
        Ok(())
    }

    #[test]
    fn regions_are_indexed() -> Result<(), MapError> {
        let g = triangle().build()?;
        assert_eq!(g.region_count(), 2);
        assert_eq!(g.region_of(p(2)), RegionId(1));
        assert_eq!(g.region_members(RegionId(0)), &[p(0), p(1)]);
        assert_eq!(g.region_members(RegionId(1)), &[p(2)]);
        Ok(())
    }

    #[test]
    fn rejects_invalid_input() {
        let mut b = triangle();
        b.add_edge(p(1), p(0), 2);
        assert_eq!(b.build(), Err(MapError::DuplicateEdge(p(0), p(1))));

        let mut b = triangle();
        b.add_edge(p(1), p(1), 2);
        assert_eq!(b.build(), Err(MapError::SelfLoop(p(1))));

        let mut b = triangle();
        b.add_edge(p(0), p(9), 2);
        assert_eq!(
            b.build(),
            Err(MapError::ProvinceOutOfRange {
                province: p(9),
                count: 3
            })
        );

        let mut b = ProvinceGraphBuilder::new(2);
        b.set_region(p(0), RegionId(0));
        assert_eq!(b.build(), Err(MapError::MissingRegion(p(1))));

        let mut b = triangle();
        b.set_region(p(7), RegionId(0));
        assert_eq!(
            b.build(),
            Err(MapError::ProvinceOutOfRange {
                province: p(7),
                count: 3
            })
        );
    }

    #[test]
    fn edge_insertion_order_does_not_matter() -> Result<(), MapError> {
        let a = triangle().build()?;
        let mut b = ProvinceGraphBuilder::new(3);
        b.add_edge(p(1), p(2), 1)
            .add_edge(p(0), p(2), 5)
            .add_edge(p(1), p(0), 3);
        for i in 0..3 {
            b.set_region(p(i), RegionId(i / 2));
        }
        assert_eq!(a, b.build()?);
        Ok(())
    }
}
