//! Vuelca un mapa Voronoi generado como imagen PPM coloreada por provincia.
//!
//! `cargo run -p engine_map --release --example dump_map -- <salida.ppm> [seed]`

use std::io::Write;
use std::time::Instant;

use engine_map::generators::{VoronoiParams, hash64, voronoi};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let out = args.next().ok_or("uso: dump_map <salida.ppm> [seed]")?;
    let seed = args.next().map(|s| s.parse()).transpose()?.unwrap_or(1);

    let start = Instant::now();
    let map = voronoi(VoronoiParams::default(), seed)?;
    let elapsed = start.elapsed();
    let g = &map.topology.graph;
    println!(
        "{}x{} px, {} provincias, {} regiones, {} fronteras en {elapsed:?}",
        map.id_map.width(),
        map.id_map.height(),
        g.province_count(),
        g.region_count(),
        g.edge_count()
    );

    let mut file = std::io::BufWriter::new(std::fs::File::create(out)?);
    writeln!(
        file,
        "P6 {} {} 255",
        map.id_map.width(),
        map.id_map.height()
    )?;
    for &id in map.id_map.as_raw() {
        let h = hash64(0, u64::from(id), 0);
        file.write_all(&[
            (h >> 8) as u8 | 0x40,
            (h >> 16) as u8 | 0x40,
            (h >> 24) as u8 | 0x40,
        ])?;
    }
    Ok(())
}
