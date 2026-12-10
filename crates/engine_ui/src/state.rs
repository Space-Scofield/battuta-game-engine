//! Estado de la interfaz y acciones que produce.

use engine_core::{ArmyId, CountryId, ProvinceId, StateHash, TICKS_PER_DAY};

use crate::map_modes::MapMode;

/// Velocidad de la simulación.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimSpeed {
    Paused,
    /// Niveles 1..=5.
    Level(u8),
}

impl SimSpeed {
    pub const MAX_LEVEL: u8 = 5;

    /// Ticks de simulación por segundo de tiempo real.
    #[must_use]
    pub const fn ticks_per_second(self) -> u64 {
        match self {
            Self::Paused => 0,
            Self::Level(1) => TICKS_PER_DAY,       // 1 día/s
            Self::Level(2) => TICKS_PER_DAY * 3,   // 3 días/s
            Self::Level(3) => TICKS_PER_DAY * 10,  // 10 días/s
            Self::Level(4) => TICKS_PER_DAY * 30,  // 1 mes/s
            Self::Level(_) => TICKS_PER_DAY * 120, // 4 meses/s
        }
    }
}

/// Herramienta activa al hacer clic en el mapa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    /// Seleccionar provincias.
    Select,
    /// Transferir la provincia clicada al país indicado (`None` = liberar).
    Paint(Option<CountryId>),
}

/// Peticiones de la UI a la aplicación.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiAction {
    /// Calcular el hash del estado (detección de desync).
    ComputeHash,
    /// Programar un cambio de dueño para el próximo tick.
    Transfer {
        province: ProvinceId,
        to: Option<CountryId>,
    },
    /// Crear un ejército en una provincia.
    SpawnArmy {
        owner: CountryId,
        province: ProvinceId,
    },
    /// Ordenar a un ejército marchar (destino = ubicación actual: detenerse).
    MoveArmy { army: ArmyId, to: ProvinceId },
    /// Saltar a la siguiente pista de música.
    SkipTrack,
}

/// Ajustes de audio y efectos visuales que controla el jugador. La UI solo
/// los edita; la aplicación los sincroniza con el motor de audio y la capa
/// de partículas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AvSettings {
    /// Volúmenes lineales en `[0, 1]`.
    pub master: f32,
    pub music: f32,
    pub sfx: f32,
    pub muted: bool,
    /// Fuerza la música de guerra (depuración: aún no hay guerras).
    pub war_mood: bool,
    /// Partículas del mapa (combate, humo, estelas).
    pub vfx: bool,
}

impl Default for AvSettings {
    fn default() -> Self {
        Self {
            master: 0.8,
            music: 0.6,
            sfx: 0.8,
            muted: false,
            war_mood: false,
            vfx: true,
        }
    }
}

/// Estado persistente de la interfaz.
#[derive(Debug, Clone)]
pub struct UiState {
    pub speed: SimSpeed,
    /// Última velocidad no pausada (para alternar con espacio).
    pub resume_speed: SimSpeed,
    pub map_mode: MapMode,
    pub tool: Tool,
    pub hovered: Option<ProvinceId>,
    pub selected: Option<ProvinceId>,
    pub selected_army: Option<ArmyId>,
    pub av: AvSettings,
    /// País elegido en el inspector como destino de transferencias.
    pub transfer_target: Option<CountryId>,
    pub last_hash: Option<(u64, StateHash)>,
    pub actions: Vec<UiAction>,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            speed: SimSpeed::Paused,
            resume_speed: SimSpeed::Level(2),
            map_mode: MapMode::Political,
            tool: Tool::Select,
            hovered: None,
            selected: None,
            selected_army: None,
            av: AvSettings::default(),
            transfer_target: Some(CountryId(0)),
            last_hash: None,
            actions: Vec::new(),
        }
    }
}

impl UiState {
    /// Alterna pausa / última velocidad.
    pub fn toggle_pause(&mut self) {
        self.speed = match self.speed {
            SimSpeed::Paused => self.resume_speed,
            s => {
                self.resume_speed = s;
                SimSpeed::Paused
            }
        };
    }

    /// Fija una velocidad concreta.
    pub fn set_speed(&mut self, speed: SimSpeed) {
        if speed != SimSpeed::Paused {
            self.resume_speed = speed;
        }
        self.speed = speed;
    }
}

/// Métricas del frame que muestra el panel de debug.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FrameStats {
    pub fps: f32,
    pub frame_ms: f32,
    pub sim_ms: f32,
    pub ticks_this_frame: u32,
    pub changed_provinces: usize,
    pub zoom: f32,
    /// Frames que no se pudieron presentar (ventana oculta, timeout…).
    pub skipped_frames: u64,
    pub particles: usize,
    pub particle_cap: usize,
    /// Pista que suena (texto para la UI).
    pub now_playing: String,
    /// Motivo del modo silencioso, si no hay salida de audio.
    pub audio_note: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pause_toggle_remembers_speed() {
        let mut s = UiState::default();
        s.set_speed(SimSpeed::Level(4));
        s.toggle_pause();
        assert_eq!(s.speed, SimSpeed::Paused);
        s.toggle_pause();
        assert_eq!(s.speed, SimSpeed::Level(4));
    }

    #[test]
    fn speeds_increase() {
        let tps: Vec<_> = (1..=SimSpeed::MAX_LEVEL)
            .map(|l| SimSpeed::Level(l).ticks_per_second())
            .collect();
        assert!(tps.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(SimSpeed::Paused.ticks_per_second(), 0);
    }
}
