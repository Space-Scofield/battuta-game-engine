//! Síntesis procedural mínima: efectos y fondos musicales generados en
//! memoria para que el audio funcione sin ningún asset en disco.

use std::f32::consts::TAU;

use kira::Frame;

use crate::sfx::Sfx;

/// Frecuencia de muestreo de todo lo sintetizado.
pub const SAMPLE_RATE: u32 = 44_100;

/// Ruido blanco determinista (xorshift), en `[-1, 1]`.
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

fn frames(seconds: f32, mut sample: impl FnMut(f32) -> f32) -> Vec<Frame> {
    let n = (seconds * SAMPLE_RATE as f32) as usize;
    (0..n)
        .map(|i| {
            let v = sample(i as f32 / SAMPLE_RATE as f32).clamp(-1.0, 1.0);
            Frame { left: v, right: v }
        })
        .collect()
}

fn sine(freq: f32, t: f32) -> f32 {
    (TAU * freq * t).sin()
}

/// Envolvente ataque lineal + caída exponencial.
fn env(t: f32, attack: f32, decay: f32) -> f32 {
    if t < attack {
        t / attack
    } else {
        (-(t - attack) / decay).exp()
    }
}

/// Muestras de un efecto de sonido.
#[must_use]
pub fn sfx(kind: Sfx) -> Vec<Frame> {
    match kind {
        // Clic seco y agudo.
        Sfx::UiClick => frames(0.05, |t| 0.5 * sine(1800.0, t) * env(t, 0.001, 0.008)),
        // Dos pulsos ascendentes de "orden recibida".
        Sfx::OrderMove => frames(0.22, |t| {
            let (f, t0) = if t < 0.09 {
                (660.0, t)
            } else {
                (990.0, t - 0.1)
            };
            if t0 < 0.0 {
                0.0
            } else {
                0.35 * sine(f, t0) * env(t0, 0.004, 0.04)
            }
        }),
        // Golpe de timbal grave + acorde menor de metales.
        Sfx::WarDeclared => {
            let mut noise = Noise(0x9E37_79B9);
            frames(1.8, move |t| {
                let drum = (sine(55.0 * (1.0 + 2.0 * (-t * 12.0).exp()), t) + 0.4 * noise.next())
                    * env(t, 0.002, 0.25);
                let horn: f32 = [110.0, 130.81, 164.81]
                    .iter()
                    .map(|&f| {
                        let s = sine(f, t);
                        s.signum() * s.abs().powf(0.6) // armónicos tipo metal
                    })
                    .sum::<f32>()
                    / 3.0
                    * env(t, 0.12, 0.9);
                0.55 * drum + 0.3 * horn
            })
        }
        // Arpegio mayor ascendente.
        Sfx::FocusCompleted => frames(0.7, |t| {
            let notes = [523.25, 659.25, 783.99, 1046.5];
            let i = ((t / 0.1) as usize).min(notes.len() - 1);
            let t0 = t - i as f32 * 0.1;
            0.3 * sine(notes[i], t0) * env(t0, 0.005, 0.18)
        }),
        // Cañonazo: ruido filtrado con cola larga.
        Sfx::NavalBattle => {
            let mut noise = Noise(0x1234_5678);
            let mut lp = 0.0_f32;
            frames(1.0, move |t| {
                lp += 0.08 * (noise.next() - lp);
                (2.5 * lp + 0.4 * sine(48.0, t)) * env(t, 0.003, 0.3)
            })
        }
        // Acorde mayor suave.
        Sfx::PeaceTreaty => frames(1.6, |t| {
            [261.63, 329.63, 392.0, 523.25]
                .iter()
                .map(|&f| sine(f, t))
                .sum::<f32>()
                * 0.09
                * env(t, 0.25, 0.7)
        }),
    }
}

/// Fondo musical de reserva (bucle de 16 s) para un estado de ánimo.
#[must_use]
pub fn ambient(war: bool) -> Vec<Frame> {
    const LEN: f32 = 16.0;
    if war {
        // Pedal menor grave con pulso de tambor a 96 ppm.
        let mut noise = Noise(0xDEAD_BEEF);
        frames(LEN, move |t| {
            let pad = [73.42, 87.31, 110.0]
                .iter()
                .map(|&f| sine(f, t))
                .sum::<f32>()
                / 3.0;
            let beat = t % (60.0 / 96.0);
            let drum = (sine(60.0, beat) + 0.3 * noise.next()) * (-beat * 18.0).exp();
            let swell = 0.6 + 0.4 * sine(1.0 / LEN, t).abs();
            0.18 * pad * swell + 0.3 * drum
        })
    } else {
        // Acordes mayores lentos alternando I – IV cada 4 s.
        frames(LEN, |t| {
            let chord: &[f32] = if ((t / 4.0) as u32).is_multiple_of(2) {
                &[261.63, 329.63, 392.0, 493.88]
            } else {
                &[349.23, 440.0, 523.25, 659.25]
            };
            let local = t % 4.0;
            let fade = (local / 0.8).min(1.0) * ((4.0 - local) / 0.8).min(1.0);
            let shimmer = 1.0 + 0.003 * sine(0.3, t);
            chord.iter().map(|&f| sine(f * shimmer, t)).sum::<f32>() * 0.05 * fade
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_sfx_are_short_audible_and_in_range() {
        for kind in Sfx::ALL {
            let f = sfx(kind);
            assert!(
                !f.is_empty() && f.len() < 2 * SAMPLE_RATE as usize,
                "{kind:?}"
            );
            let peak = f.iter().map(|x| x.left.abs()).fold(0.0, f32::max);
            assert!(peak > 0.05 && peak <= 1.0, "{kind:?}: pico {peak}");
        }
    }

    #[test]
    fn ambient_loops_are_distinct() {
        let (p, w) = (ambient(false), ambient(true));
        assert_eq!(p.len(), w.len());
        assert_ne!(p[SAMPLE_RATE as usize].left, w[SAMPLE_RATE as usize].left);
    }
}
