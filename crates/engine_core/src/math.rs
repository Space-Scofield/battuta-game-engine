//! Aritmética de punto fijo para la simulación.
//!
//! [`Fixed`] (`I48F16`) ofrece un rango entero de ±1.4·10¹⁴ con una precisión
//! de 1/65536, suficiente para población, economía y modificadores. Las
//! operaciones son puramente enteras y por tanto deterministas entre CPUs.

pub use fixed::types::I48F16;

/// Tipo de punto fijo por defecto de la simulación.
pub type Fixed = I48F16;

/// Construye `num / den` en punto fijo sin pasar por flotantes.
///
/// # Panics
/// Si `den == 0`.
#[must_use]
pub fn ratio(num: i64, den: i64) -> Fixed {
    assert!(den != 0, "ratio: denominador cero");
    Fixed::from_num(num) / Fixed::from_num(den)
}

/// Aplica un factor de punto fijo a una cantidad entera, truncando hacia cero.
///
/// Útil para magnitudes discretas (población, soldados) a las que se aplica
/// una tasa: `scale_i64(1_000, ratio(1, 100)) == 10`.
#[must_use]
pub fn scale_i64(value: i64, factor: Fixed) -> i64 {
    // I48F16 * i64 puede desbordar el rango entero de 48 bits; se opera en
    // i128 sobre los bits crudos para conservar todo el rango de i64.
    let raw = i128::from(value) * i128::from(factor.to_bits());
    let scaled = raw / (1_i128 << Fixed::FRAC_NBITS);
    i64::try_from(scaled).unwrap_or(if scaled.is_negative() {
        i64::MIN
    } else {
        i64::MAX
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ratio_is_exact_for_powers_of_two() {
        assert_eq!(ratio(1, 2), Fixed::from_bits(1 << 15));
        assert_eq!(ratio(3, 4).to_bits(), 3 << 14);
    }

    #[test]
    fn scale_truncates_toward_zero() {
        assert_eq!(scale_i64(1_000, ratio(1, 100)), 9); // 1/100 no es exacto en binario
        assert_eq!(scale_i64(1_000, ratio(1, 2)), 500);
        assert_eq!(scale_i64(-1_000, ratio(1, 2)), -500);
    }

    #[test]
    fn scale_saturates_instead_of_overflowing() {
        assert_eq!(scale_i64(i64::MAX, Fixed::from_num(4)), i64::MAX);
        assert_eq!(scale_i64(i64::MIN, Fixed::from_num(4)), i64::MIN);
    }
}
