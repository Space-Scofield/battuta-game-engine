//! Sistema de archivos virtual con capas de mods (estilo Paradox).
//!
//! Ni el motor ni el juego leen `std::fs` directamente: todo recurso se pide
//! por una **ruta virtual relativa** (`map/map.ron`, `audio/sfx/click.ogg`) y
//! se resuelve contra una pila de capas, de mayor a menor prioridad:
//!
//! 1. **Mods activos**, en orden inverso de activación (el último activado
//!    gana). Un mod sobrescribe cualquier archivo del juego base colocando
//!    otro con la misma ruta relativa, sin tocar los originales.
//! 2. **Base**: un directorio en disco (nativo) o un mapa de archivos
//!    embebidos con `include_bytes!` (WebAssembly, donde no hay disco).
//!
//! Los listados se devuelven **ordenados**: el orden de `read_dir` depende
//! del sistema operativo y cargar datos en distinto orden rompería el
//! determinismo entre clientes.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum VfsError {
    #[error("archivo no encontrado en ninguna capa: {0}")]
    NotFound(String),
    #[error("ruta virtual inválida (debe ser relativa y sin '..'): {0}")]
    InvalidPath(String),
    #[error("error de E/S leyendo {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("{0} no es UTF-8 válido")]
    NotUtf8(String),
    #[error("el mod '{0}' no existe en {1}")]
    UnknownMod(String, String),
}

/// Origen de los archivos de una capa.
#[derive(Debug, Clone)]
enum Source {
    /// Directorio en disco (solo nativo).
    #[cfg(not(target_arch = "wasm32"))]
    Dir(PathBuf),
    /// Archivos embebidos en el binario, por ruta virtual normalizada.
    Embedded(BTreeMap<String, Cow<'static, [u8]>>),
}

/// Una capa del VFS.
#[derive(Debug, Clone)]
pub struct Layer {
    name: String,
    source: Source,
}

impl Layer {
    /// Nombre de la capa (`base`, `mod:<id>`, …).
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    fn read(&self, path: &str) -> Result<Option<Vec<u8>>, VfsError> {
        match &self.source {
            #[cfg(not(target_arch = "wasm32"))]
            Source::Dir(root) => match std::fs::read(root.join(path)) {
                Ok(bytes) => Ok(Some(bytes)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) if e.kind() == std::io::ErrorKind::IsADirectory => Ok(None),
                Err(source) => Err(VfsError::Io {
                    path: path.to_owned(),
                    source,
                }),
            },
            Source::Embedded(files) => Ok(files.get(path).map(|b| b.to_vec())),
        }
    }

    fn contains(&self, path: &str) -> bool {
        match &self.source {
            #[cfg(not(target_arch = "wasm32"))]
            Source::Dir(root) => root.join(path).is_file(),
            Source::Embedded(files) => files.contains_key(path),
        }
    }

    /// Nombres de archivo (no recursivo) dentro de `dir` en esta capa.
    fn list(&self, dir: &str, out: &mut BTreeSet<String>) {
        let prefix = if dir.is_empty() {
            String::new()
        } else {
            format!("{dir}/")
        };
        match &self.source {
            #[cfg(not(target_arch = "wasm32"))]
            Source::Dir(root) => {
                let Ok(entries) = std::fs::read_dir(root.join(dir)) else {
                    return;
                };
                for entry in entries.flatten() {
                    let is_file = entry.file_type().is_ok_and(|t| t.is_file());
                    if let (true, Some(name)) = (is_file, entry.file_name().to_str()) {
                        out.insert(format!("{prefix}{name}"));
                    }
                }
            }
            Source::Embedded(files) => {
                for path in files.keys() {
                    if let Some(rest) = path.strip_prefix(&prefix)
                        && !rest.is_empty()
                        && !rest.contains('/')
                    {
                        out.insert(path.clone());
                    }
                }
            }
        }
    }
}

/// Pila de capas de recursos. `layers[0]` es la de mayor prioridad.
#[derive(Debug, Clone, Default)]
pub struct VirtualFs {
    layers: Vec<Layer>,
}

/// Normaliza una ruta virtual: separadores `/`, sin `.` redundantes. Rechaza
/// rutas absolutas, con unidad (`C:`) o que intenten salir con `..`, para que
/// un mod no pueda leer fuera de su carpeta.
///
/// # Errors
/// [`VfsError::InvalidPath`].
pub fn normalize(path: &str) -> Result<String, VfsError> {
    let invalid = || VfsError::InvalidPath(path.to_owned());
    if path.starts_with('/') || path.starts_with('\\') || path.contains(':') {
        return Err(invalid());
    }
    let mut parts = Vec::new();
    for part in path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => return Err(invalid()),
            p => parts.push(p),
        }
    }
    Ok(parts.join("/"))
}

impl VirtualFs {
    /// VFS vacío.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Monta un directorio como nueva capa de **máxima** prioridad.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn mount_dir(&mut self, name: impl Into<String>, root: impl Into<PathBuf>) -> &mut Self {
        self.layers.insert(
            0,
            Layer {
                name: name.into(),
                source: Source::Dir(root.into()),
            },
        );
        self
    }

    /// Monta archivos embebidos (`(ruta virtual, bytes)`) como nueva capa de
    /// máxima prioridad. Pensado para WASM con `include_bytes!`.
    ///
    /// # Errors
    /// Si alguna ruta es inválida.
    pub fn mount_embedded(
        &mut self,
        name: impl Into<String>,
        files: &[(&str, &'static [u8])],
    ) -> Result<&mut Self, VfsError> {
        let mut map = BTreeMap::new();
        for (path, bytes) in files {
            map.insert(normalize(path)?, Cow::Borrowed(*bytes));
        }
        self.layers.insert(
            0,
            Layer {
                name: name.into(),
                source: Source::Embedded(map),
            },
        );
        Ok(self)
    }

    /// Configuración nativa habitual: `base_dir` como base y, encima, cada
    /// `mods_dir/<id>` de `active_mods` (el último de la lista gana).
    ///
    /// # Errors
    /// [`VfsError::UnknownMod`] si la carpeta de algún mod no existe.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn with_mods(
        base_dir: impl Into<PathBuf>,
        mods_dir: impl Into<PathBuf>,
        active_mods: &[String],
    ) -> Result<Self, VfsError> {
        let mods_dir = mods_dir.into();
        let mut vfs = Self::new();
        vfs.mount_dir("base", base_dir);
        for id in active_mods {
            let dir = mods_dir.join(normalize(id)?);
            if !dir.is_dir() {
                return Err(VfsError::UnknownMod(
                    id.clone(),
                    mods_dir.display().to_string(),
                ));
            }
            vfs.mount_dir(format!("mod:{id}"), dir);
        }
        Ok(vfs)
    }

    /// Nombres de las capas, de mayor a menor prioridad.
    pub fn layers(&self) -> impl Iterator<Item = &str> {
        self.layers.iter().map(Layer::name)
    }

    /// Lee un archivo de la capa de mayor prioridad que lo contenga.
    ///
    /// # Errors
    /// Ruta inválida, archivo inexistente o error de E/S.
    pub fn read_bytes(&self, path: &str) -> Result<Vec<u8>, VfsError> {
        let path = normalize(path)?;
        for layer in &self.layers {
            if let Some(bytes) = layer.read(&path)? {
                return Ok(bytes);
            }
        }
        Err(VfsError::NotFound(path))
    }

    /// Lee un archivo de texto UTF-8.
    ///
    /// # Errors
    /// Como [`Self::read_bytes`], o [`VfsError::NotUtf8`].
    pub fn read_text(&self, path: &str) -> Result<String, VfsError> {
        let bytes = self.read_bytes(path)?;
        String::from_utf8(bytes).map_err(|_| VfsError::NotUtf8(path.to_owned()))
    }

    /// `true` si alguna capa contiene el archivo.
    #[must_use]
    pub fn exists(&self, path: &str) -> bool {
        normalize(path).is_ok_and(|p| self.layers.iter().any(|l| l.contains(&p)))
    }

    /// Capa que sirve un archivo (útil para depurar conflictos entre mods).
    #[must_use]
    pub fn resolve(&self, path: &str) -> Option<&str> {
        let p = normalize(path).ok()?;
        self.layers.iter().find(|l| l.contains(&p)).map(Layer::name)
    }

    /// Archivos directamente dentro de `dir` (no recursivo), fusionando todas
    /// las capas: los de la base más los que añaden los mods, sin duplicados
    /// y en orden lexicográfico estable.
    #[must_use]
    pub fn list_files_in(&self, dir: &str) -> Vec<String> {
        let Ok(dir) = normalize(dir) else {
            return Vec::new();
        };
        let mut out = BTreeSet::new();
        for layer in &self.layers {
            layer.list(&dir, &mut out);
        }
        out.into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_and_rejects_escapes() {
        assert_eq!(
            normalize("map//./map.ron").ok(),
            Some("map/map.ron".to_owned())
        );
        assert_eq!(
            normalize("audio\\sfx\\a.ogg").ok(),
            Some("audio/sfx/a.ogg".to_owned())
        );
        for bad in [
            "../secret",
            "a/../../b",
            "/etc/passwd",
            "C:/x",
            "\\\\server\\x",
        ] {
            assert!(normalize(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn embedded_layers_override_and_merge() -> Result<(), VfsError> {
        let mut vfs = VirtualFs::new();
        vfs.mount_embedded(
            "base",
            &[("data/a.txt", b"base a"), ("data/b.txt", b"base b")],
        )?;
        vfs.mount_embedded(
            "mod:x",
            &[
                ("data/a.txt", b"mod a"),
                ("data/c.txt", b"mod c"),
                ("data/sub/d.txt", b"d"),
            ],
        )?;
        assert_eq!(vfs.read_text("data/a.txt")?, "mod a");
        assert_eq!(vfs.read_text("data/b.txt")?, "base b");
        assert_eq!(vfs.resolve("data/a.txt"), Some("mod:x"));
        assert_eq!(vfs.resolve("data/b.txt"), Some("base"));
        assert_eq!(
            vfs.list_files_in("data"),
            vec!["data/a.txt", "data/b.txt", "data/c.txt"]
        );
        assert_eq!(vfs.list_files_in("data/sub"), vec!["data/sub/d.txt"]);
        assert!(matches!(
            vfs.read_bytes("data/zzz"),
            Err(VfsError::NotFound(_))
        ));
        assert!(matches!(
            vfs.read_bytes("../data/a.txt"),
            Err(VfsError::InvalidPath(_))
        ));
        assert_eq!(vfs.layers().collect::<Vec<_>>(), vec!["mod:x", "base"]);
        Ok(())
    }
}
