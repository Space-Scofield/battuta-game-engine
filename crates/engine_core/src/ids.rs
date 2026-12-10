//! Identificadores ligeros y estables de las entidades del mapa.
//!
//! Son índices densos (`u32`) pensados para indexar vectores en lugar de
//! tablas hash, y para viajar por la red en comandos lockstep.

use crate::hash::{StableHash, StateHasher};

macro_rules! dense_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub u32);

        impl $name {
            /// Índice denso para indexar vectores.
            #[must_use]
            pub const fn index(self) -> usize {
                self.0 as usize
            }
        }

        impl From<u32> for $name {
            fn from(v: u32) -> Self {
                Self(v)
            }
        }

        impl StableHash for $name {
            fn stable_hash(&self, h: &mut StateHasher) {
                self.0.stable_hash(h);
            }
        }

        impl core::fmt::Display for $name {
            fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                write!(f, "{}#{}", stringify!($name), self.0)
            }
        }
    };
}

dense_id!(
    /// Provincia (nivel 0 del mapa jerárquico).
    ProvinceId
);
dense_id!(
    /// Estado / región (nivel 1): agrupación administrativa de provincias.
    RegionId
);
dense_id!(
    /// País (nivel 2): entidad diplomática y fiscal.
    CountryId
);
dense_id!(
    /// Ejército. Los ids se asignan en orden creciente y no se reutilizan.
    ArmyId
);
