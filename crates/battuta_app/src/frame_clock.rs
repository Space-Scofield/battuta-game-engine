//! Acumulador de tiempo real → ticks de simulación.
//!
//! Es el único punto donde el tiempo de pared influye en la simulación, y
//! solo decide **cuántos** ticks se ejecutan, nunca qué ocurre en ellos.

use std::time::{Duration, Instant};

/// Límite de ticks por frame para evitar la espiral de la muerte cuando la
/// simulación no da abasto: el tiempo sobrante se descarta.
pub const MAX_TICKS_PER_FRAME: u64 = 400;

#[derive(Debug)]
pub struct FrameClock {
    last: Instant,
    accumulator: f64,
    fps: f32,
}

impl FrameClock {
    pub fn new() -> Self {
        Self {
            last: Instant::now(),
            accumulator: 0.0,
            fps: 0.0,
        }
    }

    /// Cierra el frame: devuelve el delta (acotado) y los ticks a ejecutar.
    pub fn tick(&mut self, ticks_per_second: u64) -> (Duration, u64) {
        let now = Instant::now();
        let dt = (now - self.last).min(Duration::from_millis(250));
        self.last = now;
        let secs = dt.as_secs_f32();
        if secs > 0.0 {
            let instant_fps = 1.0 / secs;
            self.fps = if self.fps == 0.0 {
                instant_fps
            } else {
                self.fps * 0.95 + instant_fps * 0.05
            };
        }
        (dt, self.ticks_for(dt, ticks_per_second))
    }

    fn ticks_for(&mut self, dt: Duration, ticks_per_second: u64) -> u64 {
        if ticks_per_second == 0 {
            self.accumulator = 0.0;
            return 0;
        }
        self.accumulator += dt.as_secs_f64() * ticks_per_second as f64;
        let whole = self.accumulator.floor();
        self.accumulator -= whole;
        let ticks = whole as u64;
        if ticks > MAX_TICKS_PER_FRAME {
            self.accumulator = 0.0;
            MAX_TICKS_PER_FRAME
        } else {
            ticks
        }
    }

    pub fn fps(&self) -> f32 {
        self.fps
    }

    /// Fracción `[0, 1)` del siguiente tick ya transcurrida: se usa para
    /// interpolar visualmente entre el estado actual y el siguiente.
    pub fn alpha(&self) -> f32 {
        self.accumulator as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accumulates_fractional_ticks() {
        let mut c = FrameClock::new();
        let frame = Duration::from_millis(16);
        let total: u64 = (0..1000).map(|_| c.ticks_for(frame, 24)).sum();
        // 16 s a 24 ticks/s = 384 ticks, sin pérdidas por redondeo.
        assert!((383..=384).contains(&total), "{total}");
    }

    #[test]
    fn pause_and_cap() {
        let mut c = FrameClock::new();
        assert_eq!(c.ticks_for(Duration::from_secs(1), 0), 0);
        assert_eq!(
            c.ticks_for(Duration::from_secs(1), 1_000_000),
            MAX_TICKS_PER_FRAME
        );
        assert_eq!(
            c.ticks_for(Duration::from_millis(1), 24),
            0,
            "el exceso se descartó"
        );
    }
}
