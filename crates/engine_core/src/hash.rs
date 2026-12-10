//! Hashing estable del estado de la simulación (detección de desync).
//!
//! [`StableHash`] define una codificación explícita, en little-endian y
//! independiente de la plataforma, de cada valor que forma parte del estado.
//! **No** usar `std::hash::Hash` para esto: su salida no está garantizada
//! entre versiones del compilador ni arquitecturas.

use core::fmt;

use crate::math::Fixed;

/// Acumulador de hash del estado (BLAKE3).
#[derive(Debug, Clone, Default)]
pub struct StateHasher(blake3::Hasher);

impl StateHasher {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Añade bytes crudos.
    pub fn write(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    /// Añade una etiqueta de dominio, para que dos secciones distintas del
    /// estado con los mismos bytes no colisionen.
    pub fn domain(&mut self, tag: &str) {
        (tag.len() as u64).stable_hash(self);
        self.write(tag.as_bytes());
    }

    /// Añade cualquier valor [`StableHash`].
    pub fn add<T: StableHash + ?Sized>(&mut self, value: &T) {
        value.stable_hash(self);
    }

    #[must_use]
    pub fn finish(&self) -> StateHash {
        StateHash(*self.0.finalize().as_bytes())
    }
}

/// Resultado de 256 bits del hash de estado.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct StateHash(pub [u8; 32]);

impl fmt::Display for StateHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for b in &self.0 {
            write!(f, "{b:02x}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for StateHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "StateHash({self})")
    }
}

/// Codificación determinista de un valor para el hash de estado.
pub trait StableHash {
    fn stable_hash(&self, h: &mut StateHasher);
}

macro_rules! impl_int {
    ($($t:ty),*) => {$(
        impl StableHash for $t {
            fn stable_hash(&self, h: &mut StateHasher) {
                h.write(&self.to_le_bytes());
            }
        }
    )*};
}
impl_int!(u8, u16, u32, u64, u128, i8, i16, i32, i64, i128);

impl StableHash for bool {
    fn stable_hash(&self, h: &mut StateHasher) {
        u8::from(*self).stable_hash(h);
    }
}

impl StableHash for Fixed {
    fn stable_hash(&self, h: &mut StateHasher) {
        self.to_bits().stable_hash(h);
    }
}

impl<T: StableHash> StableHash for [T] {
    fn stable_hash(&self, h: &mut StateHasher) {
        (self.len() as u64).stable_hash(h);
        for v in self {
            v.stable_hash(h);
        }
    }
}

impl<T: StableHash> StableHash for Vec<T> {
    fn stable_hash(&self, h: &mut StateHasher) {
        self.as_slice().stable_hash(h);
    }
}

impl<T: StableHash> StableHash for Option<T> {
    fn stable_hash(&self, h: &mut StateHasher) {
        match self {
            None => 0_u8.stable_hash(h),
            Some(v) => {
                1_u8.stable_hash(h);
                v.stable_hash(h);
            }
        }
    }
}

impl<A: StableHash, B: StableHash> StableHash for (A, B) {
    fn stable_hash(&self, h: &mut StateHasher) {
        self.0.stable_hash(h);
        self.1.stable_hash(h);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_is_stable_and_order_sensitive() {
        let mut a = StateHasher::new();
        a.add(&1_u32);
        a.add(&2_u32);
        let mut b = StateHasher::new();
        b.add(&2_u32);
        b.add(&1_u32);
        assert_ne!(a.finish(), b.finish());

        let mut c = StateHasher::new();
        c.add([1_u32, 2].as_slice());
        let mut d = StateHasher::new();
        d.add([1_u32, 2].as_slice());
        assert_eq!(c.finish(), d.finish());
    }

    #[test]
    fn domains_separate_sections() {
        let mut a = StateHasher::new();
        a.domain("ab");
        a.domain("c");
        let mut b = StateHasher::new();
        b.domain("a");
        b.domain("bc");
        assert_ne!(a.finish(), b.finish());
    }
}
