//! Paletas de color deterministas para países y regiones.

use engine_map::generators::hash64;

/// Convierte HSL (h en grados, s y l en 0..1) a RGB8.
#[must_use]
pub fn hsl_to_rgb(h: f32, s: f32, l: f32) -> [u8; 3] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = (h.rem_euclid(360.0)) / 60.0;
    let x = c * (1.0 - (hp.rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let to8 = |v: f32| ((v + m).clamp(0.0, 1.0) * 255.0).round() as u8;
    [to8(r), to8(g), to8(b)]
}

/// Color estable de un país: tono por proporción áurea para maximizar
/// contraste entre ids consecutivos, con algo de variación por hash.
#[must_use]
pub fn country_color(id: u32) -> [u8; 3] {
    let h = hash64(0xC010, u64::from(id), 0);
    let hue = (id as f32 * 137.507_77) % 360.0;
    let sat = 0.45 + (h % 25) as f32 / 100.0;
    let light = 0.45 + ((h >> 8) % 15) as f32 / 100.0;
    hsl_to_rgb(hue, sat, light)
}

/// Color de territorio sin dueño.
pub const UNOWNED: [u8; 3] = [182, 172, 150];

/// Color pseudoaleatorio de una región.
#[must_use]
pub fn region_color(id: u32) -> [u8; 3] {
    let h = hash64(0x4E6, u64::from(id), 0);
    hsl_to_rgb(
        (h % 360) as f32,
        0.35,
        0.55 + ((h >> 16) % 15) as f32 / 100.0,
    )
}

/// Rampa de calor 0..1 (verde oscuro → amarillo → blanco cálido).
#[must_use]
pub fn heat(t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    hsl_to_rgb(120.0 - 75.0 * t, 0.55, 0.18 + 0.55 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsl_primaries() {
        assert_eq!(hsl_to_rgb(0.0, 1.0, 0.5), [255, 0, 0]);
        assert_eq!(hsl_to_rgb(120.0, 1.0, 0.5), [0, 255, 0]);
        assert_eq!(hsl_to_rgb(240.0, 1.0, 0.5), [0, 0, 255]);
        assert_eq!(hsl_to_rgb(0.0, 0.0, 1.0), [255, 255, 255]);
    }

    #[test]
    fn neighbouring_countries_differ() {
        assert_ne!(country_color(0), country_color(1));
    }
}
