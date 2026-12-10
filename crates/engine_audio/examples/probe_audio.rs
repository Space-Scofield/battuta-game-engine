//! Comprueba si hay salida de audio y qué recursos se cargarían, sin
//! reproducir nada: `cargo run -p engine_audio --features device --example probe_audio [DIR_DATOS]`.

use engine_audio::AudioEngine;
use engine_core::VirtualFs;

fn main() {
    let mut vfs = VirtualFs::new();
    if let Some(dir) = std::env::args().nth(1) {
        vfs.mount_dir("base", dir);
    }
    let audio = AudioEngine::new(&vfs, true);
    println!("salida de audio: {}", audio.has_output());
    println!("{:#?}", audio.status());
}
