//! HPA* (*Hierarchical Pathfinding A\**) sobre las regiones del mapa.
//!
//! ## Grafo abstracto
//! - **Entradas**: fronteras entre regiones elegidas según [`PortalPolicy`].
//!   Sus extremos son los **portales**.
//! - **Aristas intra-región**: entre cada par de portales de una región, con
//!   la distancia exacta recorriendo solo provincias de esa región
//!   (precalculada en paralelo con `rayon`).
//!
//! ## Consulta
//! 1. Dijkstra restringido a la región del origen (distancias a sus portales)
//!    y a la del destino.
//! 2. A* sobre el grafo abstracto (pocos nodos) con un nodo meta virtual.
//! 3. Refinamiento: cada tramo intra-región se resuelve con un Dijkstra
//!    restringido a esa región (grafo minúsculo).
//!
//! Con [`PortalPolicy::All`] todas las fronteras son entradas y las
//! distancias intra-región son exactas, así que el coste es **óptimo** (igual
//! al de Dijkstra): todo camino óptimo se descompone en tramos dentro de una
//! región que empiezan y terminan en portales (o en el origen/destino).
//! [`PortalPolicy::Sparse`] usa una sola entrada por par de regiones vecinas:
//! la ruta sigue siendo válida pero puede ser algo más larga.
//!
//! ## Rendimiento medido (`examples/bench_paths.rs`, 49 152 provincias)
//!
//! | Método (heurística de centroides)   | Consulta | Sobrecoste |
//! |-------------------------------------|----------|------------|
//! | A* plano                            | ~770 µs  | 0 %        |
//! | HPA* `All`                          | ~1,0 ms  | 0 %        |
//! | HPA* `Sparse{6}`, regiones 8×8      | ~370 µs  | +2,6 %     |
//! | HPA* `Sparse{6}` + corredor, 8×8    | ~610 µs  | +0,4 %     |
//! | HPA* `Sparse{6}` + corredor, 4×4    | ~780 µs  | +0,7 %     |
//!
//! Con un A* bien guiado, HPA* no es mucho más rápido a esta escala; su valor
//! está en acotar la búsqueda (memoria y casos inalcanzables) y en permitir
//! refinar solo el tramo actual. Los clústeres pequeños (regiones de 16
//! provincias) penalizan: muchas provincias acaban siendo portales.
//!
//! Los empates se rompen siempre por `(f, g, índice)`, de modo que la ruta
//! elegida es reproducible en cualquier plataforma.

use core::cmp::Reverse;
use std::collections::BinaryHeap;

use engine_core::{ProvinceId, RegionId};
use rayon::prelude::*;

use crate::graph::ProvinceGraph;
use crate::path::{Path, find_path_filtered};

const NONE: u32 = u32::MAX;

/// Resultado de un Dijkstra restringido a una región (índices locales).
struct RegionSearch {
    dist: Vec<u64>,
    parent: Vec<u32>,
}

/// Qué fronteras entre regiones se convierten en entradas del grafo abstracto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortalPolicy {
    /// Todas: rutas **óptimas**, pero con regiones pequeñas el grafo abstracto
    /// puede ser mayor que el original (útil como referencia y en tests).
    All,
    /// HPA* clásico: una entrada por cada tramo de hasta `span` fronteras
    /// consecutivas entre dos regiones vecinas. Grafo abstracto mucho menor a
    /// cambio de rutas algo más largas que la óptima (menos cuanto menor sea
    /// `span`; `span = 1` equivale a [`PortalPolicy::All`]).
    Sparse { span: u32 },
}

/// Grafo abstracto precalculado para un [`ProvinceGraph`] concreto.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HierarchicalPathfinder {
    province_count: usize,
    /// Posición de cada provincia dentro de `region_members` de su región.
    local_index: Vec<u32>,
    /// Índice de portal de cada provincia, o `NONE`.
    portal_of: Vec<u32>,
    /// Provincias portal, ordenadas por id.
    portals: Vec<ProvinceId>,
    /// Aristas abstractas en CSR, indexadas por portal.
    offsets: Vec<u32>,
    targets: Vec<u32>,
    costs: Vec<u64>,
}

impl HierarchicalPathfinder {
    /// Precalcula el grafo abstracto con [`PortalPolicy::All`] (exacto).
    #[must_use]
    pub fn new(graph: &ProvinceGraph) -> Self {
        Self::with_policy(graph, PortalPolicy::All)
    }

    /// Precalcula el grafo abstracto con la política de portales indicada.
    #[must_use]
    pub fn with_policy(graph: &ProvinceGraph, policy: PortalPolicy) -> Self {
        let n = graph.province_count();
        let mut local_index = vec![0_u32; n];
        for r in 0..graph.region_count() as u32 {
            for (i, p) in graph.region_members(RegionId(r)).iter().enumerate() {
                local_index[p.index()] = i as u32;
            }
        }

        // Fronteras entre regiones (a < b), agrupadas por par de regiones.
        let mut crossings: Vec<((RegionId, RegionId), ProvinceId, ProvinceId, u32)> = Vec::new();
        for a in graph.provinces() {
            let ra = graph.region_of(a);
            for (b, cost) in graph.edges(a) {
                let rb = graph.region_of(b);
                if a < b && ra != rb {
                    crossings.push(((ra.min(rb), ra.max(rb)), a, b, cost));
                }
            }
        }
        crossings.sort_unstable_by_key(|&(pair, a, b, _)| (pair, a, b));
        let entrances: Vec<(ProvinceId, ProvinceId, u32)> = match policy {
            PortalPolicy::All => crossings.iter().map(|&(_, a, b, c)| (a, b, c)).collect(),
            PortalPolicy::Sparse { span } => {
                let span = span.max(1) as usize;
                crossings
                    .chunk_by(|x, y| x.0 == y.0)
                    .flat_map(|group| {
                        // Se reparte la frontera en tramos de igual tamaño y se
                        // toma la arista central de cada uno.
                        let parts = group.len().div_ceil(span);
                        (0..parts).map(move |k| {
                            let lo = k * group.len() / parts;
                            let hi = (k + 1) * group.len() / parts;
                            let (_, a, b, c) = group[(lo + hi) / 2];
                            (a, b, c)
                        })
                    })
                    .collect()
            }
        };

        let mut portals: Vec<ProvinceId> = entrances.iter().flat_map(|&(a, b, _)| [a, b]).collect();
        portals.sort_unstable();
        portals.dedup();
        let mut portal_of = vec![NONE; n];
        for (i, p) in portals.iter().enumerate() {
            portal_of[p.index()] = i as u32;
        }

        // Aristas intra-región: una búsqueda por portal, regiones en paralelo.
        // `collect` conserva el orden de las regiones: resultado determinista.
        let intra: Vec<Vec<(u32, u32, u64)>> = (0..graph.region_count() as u32)
            .into_par_iter()
            .map(|r| {
                let region = RegionId(r);
                let members = graph.region_members(region);
                let region_portals: Vec<ProvinceId> = members
                    .iter()
                    .copied()
                    .filter(|p| portal_of[p.index()] != NONE)
                    .collect();
                let mut edges = Vec::new();
                for &a in &region_portals {
                    let search = region_dijkstra(graph, &local_index, a, None);
                    for &b in &region_portals {
                        let d = search.dist[local_index[b.index()] as usize];
                        if a != b && d != u64::MAX {
                            edges.push((portal_of[a.index()], portal_of[b.index()], d));
                        }
                    }
                }
                edges
            })
            .collect();

        let mut edges: Vec<(u32, u32, u64)> = intra.into_iter().flatten().collect();
        for &(a, b, cost) in &entrances {
            let (pa, pb) = (portal_of[a.index()], portal_of[b.index()]);
            edges.push((pa, pb, u64::from(cost)));
            edges.push((pb, pa, u64::from(cost)));
        }
        edges.sort_unstable_by_key(|&(a, b, _)| (a, b));

        let mut offsets = vec![0_u32; portals.len() + 1];
        for &(a, _, _) in &edges {
            offsets[a as usize + 1] += 1;
        }
        for i in 0..portals.len() {
            offsets[i + 1] += offsets[i];
        }
        Self {
            province_count: n,
            local_index,
            portal_of,
            portals,
            targets: edges.iter().map(|e| e.1).collect(),
            costs: edges.iter().map(|e| e.2).collect(),
            offsets,
        }
    }

    /// Número de portales (nodos del grafo abstracto).
    #[must_use]
    pub fn portal_count(&self) -> usize {
        self.portals.len()
    }

    /// Número de aristas dirigidas del grafo abstracto.
    #[must_use]
    pub fn abstract_edge_count(&self) -> usize {
        self.targets.len()
    }

    /// Ruta casi óptima por **corredor**: el grafo abstracto decide qué
    /// regiones atravesar y después se ejecuta A* restringido a esas regiones
    /// y a sus vecinas inmediatas. Con [`PortalPolicy::Sparse`] elimina casi
    /// todo el sobrecoste de las entradas escasas manteniendo la búsqueda
    /// acotada a una franja del mapa.
    #[must_use]
    pub fn find_path_corridor(
        &self,
        graph: &ProvinceGraph,
        from: ProvinceId,
        to: ProvinceId,
        heuristic: impl Fn(ProvinceId) -> u64 + Copy,
    ) -> Option<Path> {
        let coarse = self.find_path_with(graph, from, to, heuristic)?;
        let mut corridor = vec![false; graph.region_count()];
        for &p in &coarse.provinces {
            corridor[graph.region_of(p).index()] = true;
            for &q in graph.neighbors(p) {
                corridor[graph.region_of(q).index()] = true;
            }
        }
        let refined = find_path_filtered(graph, from, to, heuristic, |p| {
            corridor[graph.region_of(p).index()]
        });
        // El corredor contiene la ruta gruesa, así que nunca empeora.
        Some(refined.filter(|r| r.cost <= coarse.cost).unwrap_or(coarse))
    }

    /// Ruta óptima de `from` a `to` (sin heurística).
    #[must_use]
    pub fn find_path(
        &self,
        graph: &ProvinceGraph,
        from: ProvinceId,
        to: ProvinceId,
    ) -> Option<Path> {
        self.find_path_with(graph, from, to, |_| 0)
    }

    /// Ruta óptima de `from` a `to` usando una heurística admisible (cota
    /// inferior del coste hasta `to`), p. ej. [`crate::centroid_distance`].
    ///
    /// # Panics
    /// Si `graph` no es el grafo con el que se construyó el buscador.
    #[must_use]
    pub fn find_path_with(
        &self,
        graph: &ProvinceGraph,
        from: ProvinceId,
        to: ProvinceId,
        heuristic: impl Fn(ProvinceId) -> u64,
    ) -> Option<Path> {
        assert_eq!(
            graph.province_count(),
            self.province_count,
            "HPA*: grafo distinto"
        );
        if !graph.contains(from) || !graph.contains(to) {
            return None;
        }
        if from == to {
            return Some(Path {
                provinces: vec![from],
                cost: 0,
            });
        }

        let (rs, rt) = (graph.region_of(from), graph.region_of(to));
        let s = region_dijkstra(graph, &self.local_index, from, None);
        let t = region_dijkstra(graph, &self.local_index, to, None);
        let dist_in = |search: &RegionSearch, p: ProvinceId| {
            search.dist[self.local_index[p.index()] as usize]
        };

        // Nodos abstractos: portales `0..P` y la meta virtual `P`.
        let p_count = self.portals.len();
        let goal = p_count as u32;
        let start = NONE - 1;
        let mut best = vec![u64::MAX; p_count + 1];
        let mut parent = vec![NONE; p_count + 1];
        let mut open = BinaryHeap::new();
        let push = |open: &mut BinaryHeap<_>,
                    best: &mut Vec<u64>,
                    parent: &mut Vec<u32>,
                    node: u32,
                    g: u64,
                    from_node: u32| {
            if g < best[node as usize] {
                best[node as usize] = g;
                parent[node as usize] = from_node;
                let h = if node == goal {
                    0
                } else {
                    heuristic(self.portals[node as usize])
                };
                open.push(Reverse((g + h, g, node)));
            }
        };

        if rs == rt && dist_in(&s, to) != u64::MAX {
            push(
                &mut open,
                &mut best,
                &mut parent,
                goal,
                dist_in(&s, to),
                start,
            );
        }
        for &p in graph.region_members(rs) {
            let i = self.portal_of[p.index()];
            if i != NONE && dist_in(&s, p) != u64::MAX {
                push(&mut open, &mut best, &mut parent, i, dist_in(&s, p), start);
            }
        }

        while let Some(Reverse((_, g, node))) = open.pop() {
            if node == goal {
                break;
            }
            if g > best[node as usize] {
                continue;
            }
            let province = self.portals[node as usize];
            if graph.region_of(province) == rt {
                let dt = dist_in(&t, province);
                if dt != u64::MAX {
                    push(&mut open, &mut best, &mut parent, goal, g + dt, node);
                }
            }
            let (a, b) = (
                self.offsets[node as usize] as usize,
                self.offsets[node as usize + 1] as usize,
            );
            for e in a..b {
                push(
                    &mut open,
                    &mut best,
                    &mut parent,
                    self.targets[e],
                    g + self.costs[e],
                    node,
                );
            }
        }
        let cost = best[goal as usize];
        if cost == u64::MAX {
            return None;
        }

        // Secuencia abstracta: from, portales…, to.
        let mut waypoints = vec![to];
        let mut cursor = parent[goal as usize];
        while cursor != start {
            waypoints.push(self.portals[cursor as usize]);
            cursor = parent[cursor as usize];
        }
        waypoints.push(from);
        waypoints.reverse();
        waypoints.dedup();

        // Refinamiento tramo a tramo.
        let mut provinces = vec![from];
        for w in waypoints.windows(2) {
            let (a, b) = (w[0], w[1]);
            if graph.region_of(a) != graph.region_of(b) {
                provinces.push(b);
            } else {
                let search = region_dijkstra(graph, &self.local_index, a, Some(b));
                let members = graph.region_members(graph.region_of(a));
                let mut segment = Vec::new();
                let mut local = self.local_index[b.index()];
                while members[local as usize] != a {
                    segment.push(members[local as usize]);
                    local = search.parent[local as usize];
                }
                provinces.extend(segment.into_iter().rev());
            }
        }
        debug_assert_eq!(
            provinces
                .windows(2)
                .map(|w| u64::from(graph.edge_cost(w[0], w[1]).unwrap_or(u32::MAX)))
                .sum::<u64>(),
            cost
        );
        Some(Path { provinces, cost })
    }
}

/// Dijkstra limitado a la región de `from`. Si `target` es `Some`, se detiene
/// al extraerlo. Índices locales según `ProvinceGraph::region_members`
/// (ordenados por id, así que el desempate por índice local es determinista).
fn region_dijkstra(
    graph: &ProvinceGraph,
    local_index: &[u32],
    from: ProvinceId,
    target: Option<ProvinceId>,
) -> RegionSearch {
    let region = graph.region_of(from);
    let members = graph.region_members(region);
    let mut dist = vec![u64::MAX; members.len()];
    let mut parent = vec![NONE; members.len()];
    let start = local_index[from.index()];
    dist[start as usize] = 0;
    let mut open = BinaryHeap::new();
    open.push(Reverse((0_u64, start)));
    while let Some(Reverse((d, local))) = open.pop() {
        if d > dist[local as usize] {
            continue;
        }
        let p = members[local as usize];
        if Some(p) == target {
            break;
        }
        for (q, cost) in graph.edges(p) {
            if graph.region_of(q) != region {
                continue;
            }
            let lq = local_index[q.index()];
            let nd = d + u64::from(cost);
            if nd < dist[lq as usize] {
                dist[lq as usize] = nd;
                parent[lq as usize] = local;
                open.push(Reverse((nd, lq)));
            }
        }
    }
    RegionSearch { dist, parent }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generators::{VoronoiParams, grid, hash64, voronoi};
    use crate::{centroid_distance, find_path};

    fn check_against_dijkstra(
        graph: &ProvinceGraph,
        hpa: &HierarchicalPathfinder,
        pairs: impl Iterator<Item = (u32, u32)>,
    ) {
        for (a, b) in pairs {
            let (a, b) = (ProvinceId(a), ProvinceId(b));
            let expected = find_path(graph, a, b);
            let got = hpa.find_path(graph, a, b);
            assert_eq!(
                got.as_ref().map(|p| p.cost),
                expected.as_ref().map(|p| p.cost),
                "{a} → {b}"
            );
            if let Some(path) = got {
                assert_eq!(path.provinces.first(), Some(&a));
                assert_eq!(path.provinces.last(), Some(&b));
                let sum: u64 = path
                    .provinces
                    .windows(2)
                    .map(|w| u64::from(graph.edge_cost(w[0], w[1]).expect("pasos adyacentes")))
                    .sum();
                assert_eq!(sum, path.cost);
            }
        }
    }

    #[test]
    fn matches_dijkstra_on_grid() {
        let g = grid(24, 24, 4);
        let hpa = HierarchicalPathfinder::new(&g);
        let n = g.province_count() as u64;
        check_against_dijkstra(
            &g,
            &hpa,
            (0..200).map(|i| ((hash64(1, i, 0) % n) as u32, (hash64(2, i, 0) % n) as u32)),
        );
    }

    #[test]
    fn matches_dijkstra_on_voronoi_with_heuristic() {
        let params = VoronoiParams {
            width: 512,
            height: 256,
            cell_size: 16,
            region_cells: 4,
            warp: 6,
        };
        let map = voronoi(params, 3).expect("mapa válido");
        let g = &map.topology.graph;
        let hpa = HierarchicalPathfinder::new(g);
        let n = g.province_count() as u64;
        check_against_dijkstra(
            g,
            &hpa,
            (0..300).map(|i| ((hash64(3, i, 0) % n) as u32, (hash64(4, i, 0) % n) as u32)),
        );

        // Con heurística de centroides: mismo coste.
        for i in 0..100 {
            let a = ProvinceId((hash64(5, i, 0) % n) as u32);
            let b = ProvinceId((hash64(6, i, 0) % n) as u32);
            let h = |p| centroid_distance(&map.topology.geometry, p, b);
            assert_eq!(
                hpa.find_path_with(g, a, b, h).map(|p| p.cost),
                find_path(g, a, b).map(|p| p.cost)
            );
        }
    }

    #[test]
    fn is_deterministic_and_handles_trivial_cases() {
        let g = grid(12, 12, 3);
        let a = HierarchicalPathfinder::new(&g);
        assert_eq!(a, HierarchicalPathfinder::new(&g));
        assert_eq!(
            a.find_path(&g, ProvinceId(5), ProvinceId(5))
                .map(|p| p.cost),
            Some(0)
        );
        assert_eq!(a.find_path(&g, ProvinceId(5), ProvinceId(999)), None);
        assert_eq!(
            a.find_path(&g, ProvinceId(0), ProvinceId(143)),
            a.find_path(&g, ProvinceId(0), ProvinceId(143))
        );
        assert!(a.portal_count() < g.province_count());
    }

    #[test]
    fn sparse_paths_are_valid_and_close_to_optimal() {
        let params = VoronoiParams {
            width: 512,
            height: 256,
            cell_size: 16,
            region_cells: 4,
            warp: 6,
        };
        let map = voronoi(params, 9).expect("mapa válido");
        let g = &map.topology.graph;
        let exact = HierarchicalPathfinder::new(g);
        let sparse = HierarchicalPathfinder::with_policy(g, PortalPolicy::Sparse { span: 6 });
        assert!(sparse.portal_count() < exact.portal_count());
        let n = g.province_count() as u64;
        let (mut optimal, mut found, mut corridor) = (0_u64, 0_u64, 0_u64);
        for i in 0..200 {
            let a = ProvinceId((hash64(10, i, 0) % n) as u32);
            let b = ProvinceId((hash64(11, i, 0) % n) as u32);
            let best = find_path(g, a, b).expect("mapa conexo");
            let path = sparse
                .find_path(g, a, b)
                .expect("Sparse encuentra ruta si existe");
            assert!(path.cost >= best.cost);
            assert_eq!(
                (path.provinces[0], *path.provinces.last().expect("no vacía")),
                (a, b)
            );
            for w in path.provinces.windows(2) {
                assert!(g.are_adjacent(w[0], w[1]));
            }
            let refined = sparse.find_path_corridor(g, a, b, |_| 0).expect("ruta");
            assert!(refined.cost >= best.cost && refined.cost <= path.cost);
            optimal += best.cost;
            found += path.cost;
            corridor += refined.cost;
        }
        // Sparse puro: sobrecoste medio acotado; con corredor, casi nulo.
        assert!(found * 100 <= optimal * 120, "Sparse {found} vs {optimal}");
        assert!(
            corridor * 100 <= optimal * 102,
            "corredor {corridor} vs {optimal}"
        );
    }

    #[test]
    fn unreachable_returns_none() {
        // Dos islas: {0,1} y {2,3}, cada una su región.
        let mut b = crate::ProvinceGraphBuilder::new(4);
        b.add_edge(ProvinceId(0), ProvinceId(1), 1)
            .add_edge(ProvinceId(2), ProvinceId(3), 1);
        for i in 0..4 {
            b.set_region(ProvinceId(i), RegionId(i / 2));
        }
        let g = b.build().expect("grafo válido");
        let hpa = HierarchicalPathfinder::new(&g);
        assert_eq!(hpa.find_path(&g, ProvinceId(0), ProvinceId(3)), None);
        assert_eq!(
            hpa.find_path(&g, ProvinceId(0), ProvinceId(1))
                .map(|p| p.cost),
            Some(1)
        );
    }
}
