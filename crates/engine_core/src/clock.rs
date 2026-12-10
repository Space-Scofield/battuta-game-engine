//! Reloj determinista de la simulación.
//!
//! El tick base equivale a una hora de juego. El calendario es simplificado
//! (meses de 30 días) para que los límites de día/mes/año sean aritmética
//! entera trivial y las actualizaciones escalonadas resulten predecibles.

use core::fmt;

/// Ticks (horas) por día de juego.
pub const TICKS_PER_DAY: u64 = 24;
/// Días por mes en el calendario de simulación.
pub const DAYS_PER_MONTH: u64 = 30;
/// Meses por año.
pub const MONTHS_PER_YEAR: u64 = 12;
/// Ticks por mes (720).
pub const TICKS_PER_MONTH: u64 = TICKS_PER_DAY * DAYS_PER_MONTH;
/// Ticks por año (8640).
pub const TICKS_PER_YEAR: u64 = TICKS_PER_MONTH * MONTHS_PER_YEAR;

/// Reloj global de la simulación.
///
/// Convención: [`SimulationClock::advance`] se llama **al inicio** de cada
/// paso, de modo que los sistemas del paso `n` ven `tick() == n` (empezando en
/// 1). Así el primer límite de día ocurre en el tick 24 y no en el 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "ecs", derive(bevy_ecs::resource::Resource))]
pub struct SimulationClock {
    tick: u64,
    start_year: i32,
}

impl SimulationClock {
    /// Crea un reloj en el tick 0 comenzando en `start_year`.
    #[must_use]
    pub const fn new(start_year: i32) -> Self {
        Self {
            tick: 0,
            start_year,
        }
    }

    /// Tick actual.
    #[must_use]
    pub const fn tick(&self) -> u64 {
        self.tick
    }

    /// Año inicial del calendario.
    #[must_use]
    pub const fn start_year(&self) -> i32 {
        self.start_year
    }

    /// Avanza un tick y devuelve el nuevo valor.
    pub fn advance(&mut self) -> u64 {
        self.tick += 1;
        self.tick
    }

    /// `true` si el tick actual cierra un día (sistemas diarios).
    #[must_use]
    pub const fn is_day_boundary(&self) -> bool {
        self.tick != 0 && self.tick.is_multiple_of(TICKS_PER_DAY)
    }

    /// `true` si el tick actual cierra un mes (sistemas mensuales).
    #[must_use]
    pub const fn is_month_boundary(&self) -> bool {
        self.tick != 0 && self.tick.is_multiple_of(TICKS_PER_MONTH)
    }

    /// `true` si el tick actual cierra un año.
    #[must_use]
    pub const fn is_year_boundary(&self) -> bool {
        self.tick != 0 && self.tick.is_multiple_of(TICKS_PER_YEAR)
    }

    /// Fecha de calendario correspondiente al tick actual.
    #[must_use]
    pub fn date(&self) -> GameDate {
        let t = self.tick;
        let years = t / TICKS_PER_YEAR;
        GameDate {
            year: self
                .start_year
                .saturating_add(i32::try_from(years).unwrap_or(i32::MAX)),
            // Los restos están acotados por las constantes, el cast es seguro.
            month: (t % TICKS_PER_YEAR / TICKS_PER_MONTH) as u8 + 1,
            day: (t % TICKS_PER_MONTH / TICKS_PER_DAY) as u8 + 1,
            hour: (t % TICKS_PER_DAY) as u8,
        }
    }
}

impl Default for SimulationClock {
    fn default() -> Self {
        Self::new(1444)
    }
}

/// Fecha de calendario de juego (mes y día empiezan en 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GameDate {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
}

impl fmt::Display for GameDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:04}-{:02}-{:02} {:02}:00",
            self.year, self.month, self.day, self.hour
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boundaries_follow_staggered_schedule() {
        let mut clock = SimulationClock::new(1444);
        assert!(!clock.is_day_boundary(), "el tick 0 no es límite");
        let mut days = 0;
        let mut months = 0;
        for _ in 0..TICKS_PER_YEAR {
            clock.advance();
            days += u64::from(clock.is_day_boundary());
            months += u64::from(clock.is_month_boundary());
        }
        assert_eq!(days, DAYS_PER_MONTH * MONTHS_PER_YEAR);
        assert_eq!(months, MONTHS_PER_YEAR);
        assert!(clock.is_year_boundary());
    }

    #[test]
    fn date_conversion() {
        let mut clock = SimulationClock::new(1444);
        assert_eq!(clock.date().to_string(), "1444-01-01 00:00");
        for _ in 0..(TICKS_PER_YEAR + TICKS_PER_MONTH + TICKS_PER_DAY + 5) {
            clock.advance();
        }
        assert_eq!(clock.date().to_string(), "1445-02-02 05:00");
    }
}
