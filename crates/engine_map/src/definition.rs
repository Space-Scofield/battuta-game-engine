//! Carga del mapa desde datos (`map/map.ron`) a través del VFS.
//!
//! ```ron
//! // Mapa procedural:
//! (source: Voronoi(width: 2048, height: 1024, cell_size: 32, region_cells: 4, warp: 8))
//! // Mapa dibujado: un color RGB único por provincia (como `provinces.bmp`).
//! (source: Image(provinces: "map/provinces.png", region_size: 128))
//! ```
//!
//! Al pasar por [`VirtualFs`], un mod puede sustituir el mapa completo con su
//! propio `map/map.ron` o solo la imagen.

use std::collections::BTreeMap;

use engine_core::{RegionId, VfsError, VirtualFs};
use serde::Deserialize;
use thiserror::Error;

use crate::generators::{GeneratedMap, VoronoiParams, voronoi};
use crate::graph::MapError;
use crate::idmap::{IdMap, build_topology};

/// Ruta virtual por defecto de la definición del mapa.
pub const MAP_DEFINITION: &str = "map/map.ron";

#[derive(Debug, Error)]
pub enum MapLoadError {
    #[error(transparent)]
    Vfs(#[from] VfsError),
    #[error("{path}: RON inválido: {source}")]
    Ron {
        path: String,
        #[source]
        source: Box<ron::error::SpannedError>,
    },
    #[error("{path}: PNG inválido: {message}")]
    Png { path: String, message: String },
    #[error(transparent)]
    Map(#[from] MapError),
}

/// Contenido de `map/map.ron`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MapDefinition {
    pub source: MapSource,
}

/// De dónde sale la imagen de provincias.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub enum MapSource {
    /// Generación procedural (la semilla la aporta la partida).
    Voronoi {
        width: u32,
        height: u32,
        cell_size: u32,
        region_cells: u32,
        warp: u32,
    },
    /// Imagen RGB con un color por provincia. Las regiones se asignan por
    /// rejilla de `region_size` píxeles según el centroide de cada provincia.
    Image { provinces: String, region_size: u32 },
}

/// Lee `path` del VFS y construye el mapa.
///
/// # Errors
/// Si el archivo no existe o no es válido, o el mapa resultante es inválido.
pub fn load_map(vfs: &VirtualFs, path: &str, seed: u64) -> Result<GeneratedMap, MapLoadError> {
    let text = vfs.read_text(path)?;
    let def: MapDefinition = ron::from_str(&text).map_err(|source| MapLoadError::Ron {
        path: path.to_owned(),
        source: Box::new(source),
    })?;
    match def.source {
        MapSource::Voronoi {
            width,
            height,
            cell_size,
            region_cells,
            warp,
        } => Ok(voronoi(
            VoronoiParams {
                width,
                height,
                cell_size,
                region_cells,
                warp,
            },
            seed,
        )?),
        MapSource::Image {
            provinces,
            region_size,
        } => {
            let bytes = vfs.read_bytes(&provinces)?;
            map_from_png(&bytes, region_size.max(1)).map_err(|e| match e {
                MapLoadError::Png { message, .. } => MapLoadError::Png {
                    path: provinces.clone(),
                    message,
                },
                other => other,
            })
        }
    }
}

/// Decodifica una imagen de provincias PNG (RGB/RGBA de 8 bits).
///
/// Los ids se asignan por **orden de primera aparición** recorriendo la
/// imagen fila a fila: determinista para una misma imagen.
///
/// # Errors
/// Si el PNG no se puede decodificar o tiene un formato no soportado.
pub fn map_from_png(bytes: &[u8], region_size: u32) -> Result<GeneratedMap, MapLoadError> {
    let png_err = |message: String| MapLoadError::Png {
        path: String::new(),
        message,
    };
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|e| png_err(e.to_string()))?;
    let mut buf = vec![
        0;
        reader
            .output_buffer_size()
            .ok_or_else(|| png_err("imagen demasiado grande".into()))?
    ];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| png_err(e.to_string()))?;
    let channels = match info.color_type {
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        other => return Err(png_err(format!("se esperaba RGB/RGBA, no {other:?}"))),
    };
    let (w, h) = (info.width, info.height);

    let mut colors: BTreeMap<[u8; 3], u32> = BTreeMap::new();
    let mut next = 0_u32;
    let mut ids = Vec::with_capacity(w as usize * h as usize);
    for y in 0..h as usize {
        let row = &buf[y * info.line_size..y * info.line_size + w as usize * channels];
        for px in row.chunks(channels) {
            let id = *colors.entry([px[0], px[1], px[2]]).or_insert_with(|| {
                next += 1;
                next - 1
            });
            ids.push(id);
        }
    }
    let id_map = IdMap::new(w, h, ids)?;

    // Primero sin regiones para obtener los centroides; luego por rejilla.
    let provisional = build_topology(&id_map, &vec![RegionId(0); next as usize])?;
    let regions_x = w.div_ceil(region_size);
    let regions: Vec<RegionId> = provisional
        .geometry
        .iter()
        .map(|g| RegionId((g.centroid.1 / region_size) * regions_x + g.centroid.0 / region_size))
        .collect();
    // Compacta los ids de región para que no haya regiones vacías.
    let mut remap: BTreeMap<RegionId, u32> = BTreeMap::new();
    for r in &regions {
        let n = remap.len() as u32;
        remap.entry(*r).or_insert(n);
    }
    let regions: Vec<RegionId> = regions.iter().map(|r| RegionId(remap[r])).collect();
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
    use engine_core::ProvinceId;

    fn encode_png(w: u32, h: u32, rgb: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, w, h);
            enc.set_color(png::ColorType::Rgb);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().expect("cabecera");
            writer.write_image_data(rgb).expect("datos");
        }
        out
    }

    #[test]
    fn loads_voronoi_definition() -> Result<(), MapLoadError> {
        let mut vfs = VirtualFs::new();
        vfs.mount_embedded(
            "base",
            &[("map/map.ron", b"(source: Voronoi(width: 128, height: 64, cell_size: 16, region_cells: 2, warp: 2))")],
        )?;
        let map = load_map(&vfs, MAP_DEFINITION, 1)?;
        assert_eq!(map.topology.graph.province_count(), 8 * 4);
        Ok(())
    }

    #[test]
    fn loads_png_through_a_mod_override() -> Result<(), MapLoadError> {
        // 4x2 píxeles: rojo | verde | verde | azul / rojo | rojo | azul | azul
        let (r, g, b) = ([255, 0, 0], [0, 255, 0], [0, 0, 255]);
        let pixels: Vec<u8> = [r, g, g, b, r, r, b, b].concat();
        let png: &'static [u8] = Box::leak(encode_png(4, 2, &pixels).into_boxed_slice());

        let mut vfs = VirtualFs::new();
        vfs.mount_embedded(
            "base",
            &[("map/map.ron", b"(source: Voronoi(width: 64, height: 64, cell_size: 16, region_cells: 2, warp: 0))")],
        )?;
        vfs.mount_embedded(
            "mod:hand_drawn",
            &[
                (
                    "map/map.ron",
                    b"(source: Image(provinces: \"map/provinces.png\", region_size: 2))",
                ),
                ("map/provinces.png", png),
            ],
        )?;
        let map = load_map(&vfs, MAP_DEFINITION, 1)?;
        let g = &map.topology.graph;
        assert_eq!(g.province_count(), 3);
        // Ids por primera aparición: rojo 0, verde 1, azul 2.
        assert_eq!(map.id_map.get(3, 0), Some(ProvinceId(2)));
        assert!(g.are_adjacent(ProvinceId(0), ProvinceId(1)));
        assert!(g.are_adjacent(ProvinceId(1), ProvinceId(2)));
        assert!(g.are_adjacent(ProvinceId(0), ProvinceId(2)));
        assert_eq!(map.topology.geometry[0].area, 3);
        Ok(())
    }

    #[test]
    fn reports_bad_ron() {
        let mut vfs = VirtualFs::new();
        vfs.mount_embedded("base", &[("map/map.ron", b"(source: Nope)")])
            .expect("ruta válida");
        assert!(matches!(
            load_map(&vfs, MAP_DEFINITION, 0),
            Err(MapLoadError::Ron { .. })
        ));
    }
}
