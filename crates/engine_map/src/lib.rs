//! # engine_map
//!
//! Topología del mapa. El grafo de provincias se almacena en formato CSR
//! (*Compressed Sparse Row*): todas las adyacencias viven en un único vector
//! contiguo, lo que hace que recorrer vecinos sea lineal en memoria.
//!
//! La jerarquía de niveles (provincia → región → país → teatro) se representa
//! mediante vectores de pertenencia indexados por id denso. El nivel de país
//! es dinámico (cambia con la simulación) y por tanto vive en `engine_sim`;
//! aquí solo se guarda la topología estática.

pub mod definition;
pub mod generators;
pub mod graph;
pub mod hpa;
pub mod idmap;
pub mod path;

pub use definition::{MAP_DEFINITION, MapDefinition, MapLoadError, MapSource, load_map};
pub use graph::{MapError, ProvinceGraph, ProvinceGraphBuilder};
pub use hpa::{HierarchicalPathfinder, PortalPolicy};
pub use idmap::{IdMap, MapTopology, ProvinceGeometry, build_topology, centroid_distance};
pub use path::{Path, find_path, find_path_filtered, find_path_with};
