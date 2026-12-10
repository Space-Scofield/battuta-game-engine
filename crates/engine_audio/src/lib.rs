//! # engine_audio
//!
//! Audio dinámico sobre [`kira`]:
//! - **Música contextual** ([`MusicDirector`]): listas `Peace` y `War` con
//!   *crossfade* al cambiar de contexto, saltar pista o terminar una pista.
//! - **Efectos** ([`Sfx`]): reproducción instantánea con cooldown por efecto
//!   y tope por frame ([`SfxLimiter`]).
//! - **Volúmenes** independientes (maestro, música, efectos) y silencio.
//!
//! Los recursos se cargan a través del [`VirtualFs`] (`audio/music/<mood>/`,
//! `audio/sfx/<nombre>.ogg|wav`), así que los mods pueden sustituirlos. Lo que
//! no exista se **sintetiza** en memoria ([`synth`]): el sistema funciona y es
//! verificable sin un solo asset.
//!
//! Sin dispositivo de sonido (o compilado sin la feature `device`) el motor
//! entra en **modo silencioso**: toda la lógica sigue funcionando y nada
//! falla. El audio es pura presentación: nada de aquí toca la simulación.

#![allow(clippy::float_arithmetic, reason = "audio: capa de presentación")]

pub mod music;
pub mod sfx;
pub mod synth;

use std::io::Cursor;
use std::sync::Arc;
use std::time::Duration;

use engine_core::VirtualFs;
#[cfg(not(target_arch = "wasm32"))]
use kira::sound::FromFileError;
use kira::sound::PlaybackState;
use kira::sound::static_sound::{StaticSoundData, StaticSoundHandle, StaticSoundSettings};
#[cfg(not(target_arch = "wasm32"))]
use kira::sound::streaming::{StreamingSoundData, StreamingSoundHandle};
use kira::track::{TrackBuilder, TrackHandle};
use kira::{AudioManager, AudioManagerSettings, Decibels, DefaultBackend, Tween};

pub use music::{Cue, Mood, MusicDirector};
pub use sfx::{Sfx, SfxLimiter};

/// Duración del crossfade entre pistas.
pub const CROSSFADE: Duration = Duration::from_millis(2500);
/// Máximo de efectos nuevos por frame.
pub const MAX_SFX_PER_FRAME: u32 = 4;

/// Volúmenes lineales en `[0, 1]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AudioSettings {
    pub master: f32,
    pub music: f32,
    pub sfx: f32,
    pub muted: bool,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            master: 0.8,
            music: 0.6,
            sfx: 0.8,
            muted: false,
        }
    }
}

/// Convierte un volumen lineal a decibelios (kira trabaja en dB).
#[must_use]
pub fn linear_to_db(v: f32) -> Decibels {
    if v <= 0.001 {
        Decibels::SILENCE
    } else {
        Decibels((20.0 * v.log10()).max(Decibels::SILENCE.0))
    }
}

/// Resumen de lo que se cargó, para la UI y los logs.
#[derive(Debug, Clone, Default)]
pub struct AudioStatus {
    /// `None` si hay salida real; si no, el motivo del modo silencioso.
    pub silent_reason: Option<String>,
    /// Efectos leídos de archivo (el resto, sintetizados).
    pub sfx_from_files: usize,
    /// Pistas por contexto (`[paz, guerra]`) y si son de reserva sintetizadas.
    pub music_tracks: [usize; 2],
    pub synthesized_music: [bool; 2],
    /// Archivos que no se pudieron decodificar.
    pub warnings: Vec<String>,
}

enum MusicSource {
    /// Archivo comprimido en memoria; se decodifica en streaming al sonar.
    Encoded(Arc<[u8]>),
    /// Bucle sintetizado.
    Synth(Box<StaticSoundData>),
}

enum MusicHandle {
    Static(StaticSoundHandle),
    #[cfg(not(target_arch = "wasm32"))]
    Streaming(StreamingSoundHandle<FromFileError>),
}

impl MusicHandle {
    fn stopped(&self) -> bool {
        let state = match self {
            Self::Static(h) => h.state(),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Streaming(h) => h.state(),
        };
        state == PlaybackState::Stopped
    }

    fn stop(&mut self, tween: Tween) {
        match self {
            Self::Static(h) => h.stop(tween),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Streaming(h) => h.stop(tween),
        }
    }
}

struct Output {
    manager: AudioManager<DefaultBackend>,
    music: TrackHandle,
    sfx: TrackHandle,
}

impl Output {
    fn open() -> Result<Self, String> {
        if !cfg!(feature = "device") {
            return Err("compilado sin la feature 'device'".into());
        }
        let mut manager = AudioManager::<DefaultBackend>::new(AudioManagerSettings::default())
            .map_err(|e| format!("sin dispositivo de audio: {e:?}"))?;
        let music = manager
            .add_sub_track(TrackBuilder::new())
            .map_err(|e| e.to_string())?;
        let sfx = manager
            .add_sub_track(TrackBuilder::new())
            .map_err(|e| e.to_string())?;
        Ok(Self {
            manager,
            music,
            sfx,
        })
    }
}

/// Motor de audio: música dinámica + efectos.
pub struct AudioEngine {
    output: Option<Output>,
    director: MusicDirector,
    limiter: SfxLimiter,
    sfx: Vec<StaticSoundData>,
    music: [Vec<MusicSource>; 2],
    playing: Option<(Cue, Option<MusicHandle>)>,
    settings: AudioSettings,
    applied: Option<AudioSettings>,
    clock: f64,
    status: AudioStatus,
}

fn synth_data(frames: Vec<kira::Frame>, looping: bool) -> StaticSoundData {
    let settings = if looping {
        StaticSoundSettings::new().loop_region(..)
    } else {
        StaticSoundSettings::new()
    };
    StaticSoundData {
        sample_rate: synth::SAMPLE_RATE,
        frames: Arc::from(frames),
        settings,
        slice: None,
    }
}

/// Comprueba que un archivo de música se puede decodificar.
fn probe_music(bytes: &Arc<[u8]>) -> Result<(), String> {
    #[cfg(not(target_arch = "wasm32"))]
    let probe = StreamingSoundData::from_cursor(Cursor::new(Arc::clone(bytes))).map(|_| ());
    #[cfg(target_arch = "wasm32")]
    let probe = StaticSoundData::from_cursor(Cursor::new(Arc::clone(bytes))).map(|_| ());
    probe.map_err(|e| e.to_string())
}

/// Nativo: streaming (no se decodifica la pista entera en memoria). WASM no
/// tiene streaming en kira: se decodifica completa al empezar a sonar.
fn play_encoded(track: &mut TrackHandle, bytes: &Arc<[u8]>, fade: Tween) -> Option<MusicHandle> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let data = StreamingSoundData::from_cursor(Cursor::new(Arc::clone(bytes))).ok()?;
        track
            .play(data.fade_in_tween(fade))
            .ok()
            .map(MusicHandle::Streaming)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let data = StaticSoundData::from_cursor(Cursor::new(Arc::clone(bytes))).ok()?;
        track
            .play(data.fade_in_tween(fade))
            .ok()
            .map(MusicHandle::Static)
    }
}

fn tween(duration: Duration) -> Tween {
    Tween {
        duration,
        ..Tween::default()
    }
}

fn is_audio_file(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".ogg") || lower.ends_with(".wav")
}

impl AudioEngine {
    /// Carga los recursos del VFS (sintetizando lo que falte) y, si
    /// `with_output`, abre el dispositivo de audio. Nunca falla: ante
    /// cualquier problema queda en modo silencioso y lo anota en
    /// [`Self::status`]. Hace E/S: llamar en la inicialización, no por frame.
    #[must_use]
    pub fn new(vfs: &VirtualFs, with_output: bool) -> Self {
        let mut status = AudioStatus::default();

        let sfx = Sfx::ALL
            .iter()
            .map(|&kind| {
                for ext in ["ogg", "wav"] {
                    let path = format!("audio/sfx/{}.{ext}", kind.file_stem());
                    let Ok(bytes) = vfs.read_bytes(&path) else {
                        continue;
                    };
                    match StaticSoundData::from_cursor(Cursor::new(bytes)) {
                        Ok(data) => {
                            status.sfx_from_files += 1;
                            return data;
                        }
                        Err(e) => status.warnings.push(format!("{path}: {e}")),
                    }
                }
                synth_data(synth::sfx(kind), false)
            })
            .collect();

        let music = [Mood::Peace, Mood::War].map(|mood| {
            let mut tracks = Vec::new();
            for path in vfs
                .list_files_in(mood.dir())
                .into_iter()
                .filter(|p| is_audio_file(p))
            {
                match vfs.read_bytes(&path) {
                    // Comprobamos que se puede decodificar antes de aceptarla.
                    Ok(bytes) => {
                        let bytes: Arc<[u8]> = Arc::from(bytes);
                        match probe_music(&bytes) {
                            Ok(_) => tracks.push(MusicSource::Encoded(bytes)),
                            Err(e) => status.warnings.push(format!("{path}: {e}")),
                        }
                    }
                    Err(e) => status.warnings.push(e.to_string()),
                }
            }
            let i = mood as usize;
            if tracks.is_empty() {
                tracks.push(MusicSource::Synth(Box::new(synth_data(
                    synth::ambient(mood == Mood::War),
                    true,
                ))));
                status.synthesized_music[i] = true;
            }
            status.music_tracks[i] = tracks.len();
            tracks
        });

        let output = if with_output {
            match Output::open() {
                Ok(o) => Some(o),
                Err(reason) => {
                    status.silent_reason = Some(reason);
                    None
                }
            }
        } else {
            status.silent_reason = Some("desactivado".into());
            None
        };

        Self {
            output,
            director: MusicDirector::new(music[0].len(), music[1].len()),
            limiter: SfxLimiter::new(MAX_SFX_PER_FRAME),
            sfx,
            music,
            playing: None,
            settings: AudioSettings::default(),
            applied: None,
            clock: 0.0,
            status,
        }
    }

    #[must_use]
    pub fn status(&self) -> &AudioStatus {
        &self.status
    }

    /// `true` si hay salida real de sonido.
    #[must_use]
    pub fn has_output(&self) -> bool {
        self.output.is_some()
    }

    #[must_use]
    pub fn settings(&self) -> AudioSettings {
        self.settings
    }

    /// Nuevos volúmenes; se aplican (con una rampa corta) en el próximo
    /// [`Self::update`].
    pub fn set_settings(&mut self, settings: AudioSettings) {
        self.settings = settings;
    }

    #[must_use]
    pub fn mood(&self) -> Mood {
        self.director.mood()
    }

    /// Cambia el contexto musical (crossfade en el próximo `update`).
    pub fn set_mood(&mut self, mood: Mood) -> bool {
        self.director.set_mood(mood)
    }

    /// Salta a la siguiente pista del contexto actual.
    pub fn skip_track(&mut self) {
        self.director.advance();
    }

    /// Pista que está sonando: `(contexto, índice)`.
    #[must_use]
    pub fn now_playing(&self) -> Option<(Mood, usize)> {
        self.playing.as_ref().map(|(c, _)| (c.mood, c.track))
    }

    /// Pide un efecto. Devuelve `true` si pasó el limitador (y suena, si
    /// hay salida).
    pub fn play(&mut self, sfx: Sfx) -> bool {
        if !self.limiter.allow(sfx, self.clock) {
            return false;
        }
        if let Some(out) = &mut self.output
            && let Some(data) = self.sfx.get(sfx as usize)
            // Un error aquí (p. ej. demasiados sonidos simultáneos) solo
            // significa que este efecto no suena.
            && out.sfx.play(data.clone()).is_err()
        {
            return false;
        }
        true
    }

    /// Avanza el reloj de audio `dt` segundos (tiempo real del frame, no de
    /// simulación), aplica volúmenes y gestiona el crossfade de música.
    pub fn update(&mut self, dt: f64) {
        self.clock += dt.max(0.0);
        self.limiter.begin_frame();
        self.apply_settings();

        // Fin natural de la pista actual → siguiente de la lista.
        if let Some((cue, Some(handle))) = &self.playing
            && handle.stopped()
            && self.director.cue() == Some(*cue)
        {
            self.director.advance();
        }

        let wanted = self.director.cue();
        if wanted == self.playing.as_ref().map(|(c, _)| *c) {
            return;
        }
        if let Some((_, Some(mut old))) = self.playing.take() {
            old.stop(tween(CROSSFADE));
        }
        self.playing = wanted.map(|cue| (cue, self.start(cue)));
    }

    fn start(&mut self, cue: Cue) -> Option<MusicHandle> {
        let out = self.output.as_mut()?;
        let source = self.music[cue.mood as usize].get(cue.track)?;
        // La primera pista entra con un fundido corto; el resto, crossfade.
        let fade = tween(if cue.serial == 0 {
            Duration::from_millis(800)
        } else {
            CROSSFADE
        });
        match source {
            MusicSource::Synth(data) => out
                .music
                .play(data.fade_in_tween(fade))
                .ok()
                .map(MusicHandle::Static),
            MusicSource::Encoded(bytes) => play_encoded(&mut out.music, bytes, fade),
        }
    }

    fn apply_settings(&mut self) {
        if self.applied == Some(self.settings) {
            return;
        }
        if let Some(out) = &mut self.output {
            let s = self.settings;
            let ramp = tween(Duration::from_millis(60));
            let master = if s.muted { 0.0 } else { s.master };
            out.manager
                .main_track()
                .set_volume(linear_to_db(master), ramp);
            out.music.set_volume(linear_to_db(s.music), ramp);
            out.sfx.set_volume(linear_to_db(s.sfx), ramp);
        }
        self.applied = Some(self.settings);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav_bytes(samples: &[i16], rate: u32) -> Vec<u8> {
        let data_len = (samples.len() * 2) as u32;
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data_len).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16_u32.to_le_bytes());
        out.extend_from_slice(&1_u16.to_le_bytes()); // PCM
        out.extend_from_slice(&1_u16.to_le_bytes()); // mono
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&(rate * 2).to_le_bytes());
        out.extend_from_slice(&2_u16.to_le_bytes());
        out.extend_from_slice(&16_u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        for s in samples {
            out.extend_from_slice(&s.to_le_bytes());
        }
        out
    }

    #[test]
    fn volume_curve() {
        assert_eq!(linear_to_db(0.0), Decibels::SILENCE);
        assert!(linear_to_db(1.0).0.abs() < 1e-6);
        assert!((linear_to_db(0.5).0 + 6.02).abs() < 0.01);
    }

    #[test]
    fn falls_back_to_synth_and_runs_silently() {
        let mut audio = AudioEngine::new(&VirtualFs::new(), false);
        let st = audio.status();
        assert_eq!(st.sfx_from_files, 0);
        assert_eq!(st.music_tracks, [1, 1]);
        assert_eq!(st.synthesized_music, [true, true]);
        assert!(st.silent_reason.is_some());

        audio.update(0.016);
        assert_eq!(audio.now_playing(), Some((Mood::Peace, 0)));
        assert!(audio.set_mood(Mood::War));
        audio.update(0.016);
        assert_eq!(audio.now_playing(), Some((Mood::War, 0)));
        assert!(audio.play(Sfx::WarDeclared));
        assert!(!audio.play(Sfx::WarDeclared), "cooldown");
    }

    #[test]
    fn loads_files_from_the_vfs() {
        let tone: Vec<i16> = (0..4410).map(|i| ((i % 50) as i16 - 25) * 400).collect();
        let wav: &'static [u8] = Box::leak(wav_bytes(&tone, 44_100).into_boxed_slice());
        let mut vfs = VirtualFs::new();
        vfs.mount_embedded(
            "base",
            &[
                ("audio/sfx/ui_click.wav", wav),
                ("audio/sfx/order_move.ogg", b"esto no es un ogg"),
                ("audio/music/war/01.wav", wav),
                ("audio/music/war/02.wav", wav),
                ("audio/music/war/notas.txt", b"ignorado"),
            ],
        )
        .expect("rutas válidas");
        let audio = AudioEngine::new(&vfs, false);
        let st = audio.status();
        assert_eq!(st.sfx_from_files, 1);
        assert_eq!(st.music_tracks, [1, 2]);
        assert_eq!(st.synthesized_music, [true, false]);
        assert_eq!(st.warnings.len(), 1, "{:?}", st.warnings);
    }
}
