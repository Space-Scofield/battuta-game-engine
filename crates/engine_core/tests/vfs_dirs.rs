//! VFS sobre directorios reales: base + mods con sobrescritura y fusión.

use std::fs;
use std::path::{Path, PathBuf};

use engine_core::{VfsError, VirtualFs};

fn write(root: &Path, rel: &str, content: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().expect("con padre")).expect("crear carpeta");
    fs::write(path, content).expect("escribir archivo");
}

fn fixture(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&root);
    write(&root, "game_data/data/events/001_base.ron", "base 1");
    write(&root, "game_data/data/events/002_base.ron", "base 2");
    write(&root, "game_data/map/map.ron", "mapa base");
    write(&root, "mods/realism/data/events/002_base.ron", "realism 2");
    write(
        &root,
        "mods/realism/data/events/900_realism.ron",
        "realism nuevo",
    );
    write(&root, "mods/colors/map/map.ron", "mapa colors");
    write(&root, "mods/colors/data/events/002_base.ron", "colors 2");
    root
}

#[test]
fn mods_override_base_and_later_mods_win() -> Result<(), VfsError> {
    let root = fixture("vfs_override");
    let mods = ["realism".to_owned(), "colors".to_owned()];
    let vfs = VirtualFs::with_mods(root.join("game_data"), root.join("mods"), &mods)?;

    assert_eq!(
        vfs.layers().collect::<Vec<_>>(),
        vec!["mod:colors", "mod:realism", "base"]
    );
    assert_eq!(vfs.read_text("data/events/001_base.ron")?, "base 1");
    assert_eq!(
        vfs.read_text("data/events/002_base.ron")?,
        "colors 2",
        "el último mod gana"
    );
    assert_eq!(
        vfs.read_text("data/events/900_realism.ron")?,
        "realism nuevo"
    );
    assert_eq!(vfs.read_text("map/map.ron")?, "mapa colors");
    assert_eq!(
        vfs.list_files_in("data/events"),
        vec![
            "data/events/001_base.ron",
            "data/events/002_base.ron",
            "data/events/900_realism.ron"
        ]
    );
    assert!(vfs.list_files_in("no/existe").is_empty());
    // El original en disco no se toca.
    assert_eq!(
        fs::read_to_string(root.join("game_data/map/map.ron"))
            .ok()
            .as_deref(),
        Some("mapa base")
    );
    Ok(())
}

#[test]
fn unknown_mod_is_an_error() {
    let root = fixture("vfs_unknown");
    let err = VirtualFs::with_mods(
        root.join("game_data"),
        root.join("mods"),
        &["nope".to_owned()],
    );
    assert!(matches!(err, Err(VfsError::UnknownMod(..))));
}
