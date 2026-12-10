//! Generación de números aleatorios determinista.
//!
//! En lugar de un único generador mutable compartido (cuyo resultado
//! dependería del orden de ejecución de los sistemas), [`DeterministicRng`]
//! guarda solo la semilla de la partida y **deriva** un `ChaCha8Rng`
//! independiente para cada combinación `(tick, stream, clave)`. Así:
//!
//! - Dos sistemas que corren en paralelo nunca compiten por el mismo estado.
//! - El orden de iteración de una consulta ECS no altera los resultados si se
//!   deriva un generador por entidad con [`DeterministicRng::stream_for`].
//! - Repetir un tick (replays, resincronización) produce los mismos números.
//!
//! Las funciones de muestreo ([`range_u64`], [`unit_fixed`], [`chance`]) se
//! implementan aquí en vez de usar `rand::distr` para que su algoritmo no
//! cambie con actualizaciones de dependencias.

use rand_chacha::ChaCha8Rng;
use rand_core::{Rng, SeedableRng};

use crate::hash::{StableHash, StateHasher};
use crate::math::Fixed;

/// Contexto de derivación de BLAKE3 (no cambiar: altera todas las partidas).
const DERIVE_CONTEXT: &str = "battuta-engine 2026-12 deterministic rng v1";

/// Identificador de un flujo de números aleatorios. Cada sistema que consuma
/// aleatoriedad debe usar su propia constante.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RngStream(pub u64);

/// Fuente de aleatoriedad de la partida. Se guarda como recurso del ECS.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "ecs", derive(bevy_ecs::resource::Resource))]
pub struct DeterministicRng {
    seed: [u8; 32],
}

impl DeterministicRng {
    /// Crea la fuente a partir de una semilla de 256 bits.
    #[must_use]
    pub const fn from_seed(seed: [u8; 32]) -> Self {
        Self { seed }
    }

    /// Crea la fuente a partir de una semilla corta (p. ej. introducida por el
    /// jugador), expandida con BLAKE3.
    #[must_use]
    pub fn from_u64(seed: u64) -> Self {
        Self::from_seed(blake3::derive_key(DERIVE_CONTEXT, &seed.to_le_bytes()))
    }

    /// Semilla de la partida.
    #[must_use]
    pub const fn seed(&self) -> &[u8; 32] {
        &self.seed
    }

    /// Generador para un sistema en un tick concreto.
    #[must_use]
    pub fn stream(&self, tick: u64, stream: RngStream) -> ChaCha8Rng {
        self.stream_for(tick, stream, 0)
    }

    /// Generador para una entidad concreta (`key`, normalmente su id estable)
    /// dentro de un sistema y tick. Independiente del orden de iteración.
    #[must_use]
    pub fn stream_for(&self, tick: u64, stream: RngStream, key: u64) -> ChaCha8Rng {
        let mut input = [0_u8; 24];
        input[..8].copy_from_slice(&tick.to_le_bytes());
        input[8..16].copy_from_slice(&stream.0.to_le_bytes());
        input[16..].copy_from_slice(&key.to_le_bytes());
        let derived = blake3::keyed_hash(&self.seed, &input);
        ChaCha8Rng::from_seed(*derived.as_bytes())
    }
}

impl StableHash for DeterministicRng {
    fn stable_hash(&self, h: &mut StateHasher) {
        h.write(&self.seed);
    }
}

/// Entero uniforme en `0..bound` sin sesgo (método de Lemire).
///
/// # Panics
/// Si `bound == 0`.
pub fn range_u64<R: Rng + ?Sized>(rng: &mut R, bound: u64) -> u64 {
    assert!(bound != 0, "range_u64: rango vacío");
    let threshold = bound.wrapping_neg() % bound;
    loop {
        let m = u128::from(rng.next_u64()) * u128::from(bound);
        // Truncamiento intencionado a la parte baja de 64 bits.
        if (m as u64) >= threshold {
            return (m >> 64) as u64;
        }
    }
}

/// Valor de punto fijo uniforme en `[0, 1)`.
pub fn unit_fixed<R: Rng + ?Sized>(rng: &mut R) -> Fixed {
    let frac_mask = (1_u32 << Fixed::FRAC_NBITS) - 1;
    Fixed::from_bits(i64::from(rng.next_u32() & frac_mask))
}

/// Valor de punto fijo uniforme en `[-amplitude, amplitude)`.
pub fn symmetric_fixed<R: Rng + ?Sized>(rng: &mut R, amplitude: Fixed) -> Fixed {
    (unit_fixed(rng) * 2 - Fixed::ONE) * amplitude
}

/// `true` con probabilidad `p` (se satura en `[0, 1]`).
pub fn chance<R: Rng + ?Sized>(rng: &mut R, p: Fixed) -> bool {
    unit_fixed(rng) < p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_inputs_same_numbers() {
        let a = DeterministicRng::from_u64(42);
        let b = DeterministicRng::from_u64(42);
        let mut ra = a.stream_for(10, RngStream(1), 7);
        let mut rb = b.stream_for(10, RngStream(1), 7);
        for _ in 0..64 {
            assert_eq!(ra.next_u64(), rb.next_u64());
        }
    }

    #[test]
    fn different_coordinates_diverge() {
        let rng = DeterministicRng::from_u64(42);
        let base = rng.stream_for(10, RngStream(1), 7).next_u64();
        assert_ne!(base, rng.stream_for(11, RngStream(1), 7).next_u64());
        assert_ne!(base, rng.stream_for(10, RngStream(2), 7).next_u64());
        assert_ne!(base, rng.stream_for(10, RngStream(1), 8).next_u64());
        assert_ne!(
            base,
            DeterministicRng::from_u64(43)
                .stream_for(10, RngStream(1), 7)
                .next_u64()
        );
    }

    /// Valor de referencia: si cambia, todas las partidas guardadas y replays
    /// dejan de ser reproducibles. Solo actualizar de forma consciente.
    #[test]
    fn golden_value() {
        let mut r = DeterministicRng::from_u64(0).stream(0, RngStream(0));
        assert_eq!(r.next_u64(), 0x1c63_3a7d_dfd7_1869);
    }

    #[test]
    fn sampling_stays_in_range() {
        let mut r = DeterministicRng::from_u64(1).stream(0, RngStream(0));
        let mut hits = [0_u32; 6];
        for _ in 0..6_000 {
            let v = range_u64(&mut r, 6);
            hits[v as usize] += 1;
        }
        assert!(hits.iter().all(|&h| (800..1200).contains(&h)), "{hits:?}");

        for _ in 0..1_000 {
            let u = unit_fixed(&mut r);
            assert!(u >= Fixed::ZERO && u < Fixed::ONE);
            let s = symmetric_fixed(&mut r, Fixed::from_num(3));
            assert!(s >= Fixed::from_num(-3) && s < Fixed::from_num(3));
        }
        assert!(!chance(&mut r, Fixed::ZERO));
        assert!(chance(&mut r, Fixed::ONE));
    }
}
