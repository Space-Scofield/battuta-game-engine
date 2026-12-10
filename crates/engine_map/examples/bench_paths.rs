#![allow(clippy::float_arithmetic, reason = "solo informe del benchmark")]

//! Compara Dijkstra, A* y HPA* en un mapa grande.
//!
//! `cargo run -p engine_map --release --example bench_paths`

use std::time::Instant;

use engine_core::ProvinceId;
use engine_map::generators::{VoronoiParams, hash64, voronoi};
use engine_map::{
    HierarchicalPathfinder, PortalPolicy, centroid_distance, find_path, find_path_with,
};

const QUERIES: u64 = 200;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    for region_cells in [4, 8] {
        run(region_cells)?;
    }
    Ok(())
}

fn run(region_cells: u32) -> Result<(), Box<dyn std::error::Error>> {
    let params = VoronoiParams {
        width: 4096,
        height: 3072,
        cell_size: 16,
        region_cells,
        warp: 6,
    };
    let t = Instant::now();
    let map = voronoi(params, 42)?;
    let g = &map.topology.graph;
    let geo = &map.topology.geometry;
    println!("\n== regiones de {region_cells}x{region_cells} celdas ==");
    println!(
        "mapa: {} provincias, {} regiones, {} fronteras ({:?})",
        g.province_count(),
        g.region_count(),
        g.edge_count(),
        t.elapsed()
    );

    let t = Instant::now();
    let hpa = HierarchicalPathfinder::new(g);
    println!(
        "HPA* precálculo: {} portales, {} aristas abstractas ({:?})",
        hpa.portal_count(),
        hpa.abstract_edge_count(),
        t.elapsed()
    );

    let sparse: Vec<(u32, HierarchicalPathfinder)> = [1_u32, 2, 3, 6]
        .into_iter()
        .map(|span| {
            let t = Instant::now();
            let p = HierarchicalPathfinder::with_policy(g, PortalPolicy::Sparse { span });
            println!(
                "HPA* Sparse(span={span}) precálculo: {} portales, {} aristas ({:?})",
                p.portal_count(),
                p.abstract_edge_count(),
                t.elapsed()
            );
            (span, p)
        })
        .collect();

    let n = g.province_count() as u64;
    let pairs: Vec<(ProvinceId, ProvinceId)> = (0..QUERIES)
        .map(|i| {
            (
                ProvinceId((hash64(7, i, 0) % n) as u32),
                ProvinceId((hash64(8, i, 0) % n) as u32),
            )
        })
        .collect();

    let mut reference = Vec::new();
    let mut bench = |name: &str, f: &dyn Fn(ProvinceId, ProvinceId) -> Option<u64>| {
        let t = Instant::now();
        let costs: Vec<_> = pairs.iter().map(|&(a, b)| f(a, b)).collect();
        let per = t.elapsed() / QUERIES as u32;
        if reference.is_empty() {
            reference = costs.clone();
        }
        let total = |v: &[Option<u64>]| v.iter().flatten().sum::<u64>();
        let ratio = total(&costs) as f64 / total(&reference).max(1) as f64;
        println!(
            "{name:<28} {per:>10.2?}/consulta  sobrecoste {:+.2}%",
            (ratio - 1.0) * 100.0
        );
    };
    let h = |b| move |p| centroid_distance(geo, p, b);
    bench("Dijkstra", &|a, b| find_path(g, a, b).map(|p| p.cost));
    bench("A* (centroides)", &|a, b| {
        find_path_with(g, a, b, h(b)).map(|p| p.cost)
    });
    bench("HPA* All", &|a, b| hpa.find_path(g, a, b).map(|p| p.cost));
    bench("HPA* All (centroides)", &|a, b| {
        hpa.find_path_with(g, a, b, h(b)).map(|p| p.cost)
    });
    for (span, p) in &sparse {
        bench(&format!("HPA* Sparse({span}) (centroides)"), &|a, b| {
            p.find_path_with(g, a, b, h(b)).map(|p| p.cost)
        });
        bench(&format!("HPA* Sparse({span}) + corredor"), &|a, b| {
            p.find_path_corridor(g, a, b, h(b)).map(|p| p.cost)
        });
    }
    Ok(())
}
