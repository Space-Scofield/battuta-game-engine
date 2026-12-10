//! Búsqueda de rutas determinista sobre el grafo de provincias.
//!
//! A* con heurística pluggable (Dijkstra si es cero). Los empates se rompen
//! por id de provincia, de modo que la ruta devuelta es siempre la misma
//! independientemente de la plataforma. Es la base sobre la que se construirá
//! HPA* (fase 3): el nivel de regiones reutiliza este mismo algoritmo.

use core::cmp::Reverse;
use std::collections::BinaryHeap;

use engine_core::ProvinceId;

use crate::graph::ProvinceGraph;

/// Ruta resultante: secuencia de provincias desde el origen al destino
/// (ambos incluidos) y su coste total.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Path {
    pub provinces: Vec<ProvinceId>,
    pub cost: u64,
}

/// Ruta de menor coste (Dijkstra).
#[must_use]
pub fn find_path(graph: &ProvinceGraph, from: ProvinceId, to: ProvinceId) -> Option<Path> {
    find_path_with(graph, from, to, |_| 0)
}

/// Ruta de menor coste con heurística A*.
///
/// La heurística debe ser admisible (no sobreestimar el coste restante hasta
/// `to`) para garantizar optimalidad. `passable` no se modela aún: llegará con
/// el control de acceso militar.
#[must_use]
pub fn find_path_with(
    graph: &ProvinceGraph,
    from: ProvinceId,
    to: ProvinceId,
    heuristic: impl Fn(ProvinceId) -> u64,
) -> Option<Path> {
    find_path_filtered(graph, from, to, heuristic, |_| true)
}

/// A* que solo atraviesa provincias para las que `allowed` devuelve `true`
/// (además de `from` y `to`). Base del refinado por corredor de HPA* y, en el
/// futuro, del acceso militar.
#[must_use]
pub fn find_path_filtered(
    graph: &ProvinceGraph,
    from: ProvinceId,
    to: ProvinceId,
    heuristic: impl Fn(ProvinceId) -> u64,
    allowed: impl Fn(ProvinceId) -> bool,
) -> Option<Path> {
    if !graph.contains(from) || !graph.contains(to) {
        return None;
    }
    if from == to {
        return Some(Path {
            provinces: vec![from],
            cost: 0,
        });
    }

    const UNVISITED: u32 = u32::MAX;
    let n = graph.province_count();
    let mut best = vec![u64::MAX; n];
    let mut parent = vec![UNVISITED; n];
    // Min-heap ordenado por (f, g, id): totalmente determinista.
    let mut open = BinaryHeap::new();

    best[from.index()] = 0;
    open.push(Reverse((heuristic(from), 0_u64, from)));

    while let Some(Reverse((_, g, current))) = open.pop() {
        if current == to {
            let mut provinces = vec![to];
            let mut cursor = to;
            while cursor != from {
                cursor = ProvinceId(parent[cursor.index()]);
                provinces.push(cursor);
            }
            provinces.reverse();
            return Some(Path { provinces, cost: g });
        }
        if g > best[current.index()] {
            continue; // Entrada obsoleta.
        }
        for (next, cost) in graph.edges(current) {
            if next != to && !allowed(next) {
                continue;
            }
            let candidate = g + u64::from(cost);
            let slot = next.index();
            if candidate < best[slot] {
                best[slot] = candidate;
                parent[slot] = current.0;
                open.push(Reverse((candidate + heuristic(next), candidate, next)));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generators::grid;

    #[test]
    fn trivial_and_invalid_queries() {
        let g = grid(3, 3, 3);
        assert_eq!(
            find_path(&g, ProvinceId(4), ProvinceId(4)).map(|p| p.cost),
            Some(0)
        );
        assert_eq!(find_path(&g, ProvinceId(0), ProvinceId(99)), None);
    }

    #[test]
    fn finds_shortest_path_on_grid() {
        let g = grid(5, 5, 5);
        let path = find_path(&g, ProvinceId(0), ProvinceId(24)).expect("grid conexo");
        assert_eq!(path.cost, 8 * 10);
        assert_eq!(path.provinces.len(), 9);
        for w in path.provinces.windows(2) {
            assert!(g.are_adjacent(w[0], w[1]));
        }
    }

    #[test]
    fn astar_matches_dijkstra_and_is_reproducible() {
        let g = grid(20, 20, 5);
        let w = 20_u64;
        let target = ProvinceId(399);
        let manhattan = |p: ProvinceId| {
            let (x, y) = (u64::from(p.0) % w, u64::from(p.0) / w);
            ((w - 1 - x) + (w - 1 - y)) * 10
        };
        let a = find_path_with(&g, ProvinceId(0), target, manhattan);
        let d = find_path(&g, ProvinceId(0), target);
        assert_eq!(a.as_ref().map(|p| p.cost), d.as_ref().map(|p| p.cost));
        assert_eq!(a, find_path_with(&g, ProvinceId(0), target, manhattan));
    }

    #[test]
    fn disconnected_returns_none() {
        let mut b = crate::ProvinceGraphBuilder::new(2);
        b.set_region(ProvinceId(0), engine_core::RegionId(0));
        b.set_region(ProvinceId(1), engine_core::RegionId(0));
        let g = b.build().expect("grafo válido");
        assert_eq!(find_path(&g, ProvinceId(0), ProvinceId(1)), None);
    }
}
