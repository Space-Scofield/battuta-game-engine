//! Efectos de sonido instantáneos y su limitador anti-saturación.

/// Efectos disponibles. Cada uno se busca en el VFS como
/// `audio/sfx/<nombre>.ogg` o `.wav`; si no existe se sintetiza.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Sfx {
    UiClick,
    OrderMove,
    WarDeclared,
    FocusCompleted,
    NavalBattle,
    PeaceTreaty,
}

impl Sfx {
    pub const ALL: [Sfx; 6] = [
        Sfx::UiClick,
        Sfx::OrderMove,
        Sfx::WarDeclared,
        Sfx::FocusCompleted,
        Sfx::NavalBattle,
        Sfx::PeaceTreaty,
    ];

    /// Nombre de archivo (sin extensión).
    #[must_use]
    pub fn file_stem(self) -> &'static str {
        match self {
            Sfx::UiClick => "ui_click",
            Sfx::OrderMove => "order_move",
            Sfx::WarDeclared => "war_declared",
            Sfx::FocusCompleted => "focus_completed",
            Sfx::NavalBattle => "naval_battle",
            Sfx::PeaceTreaty => "peace_treaty",
        }
    }

    /// Tiempo mínimo entre dos reproducciones del mismo efecto (segundos).
    #[must_use]
    pub fn cooldown(self) -> f64 {
        match self {
            Sfx::UiClick => 0.04,
            Sfx::OrderMove => 0.12,
            Sfx::NavalBattle => 0.3,
            Sfx::FocusCompleted => 0.5,
            Sfx::PeaceTreaty | Sfx::WarDeclared => 1.5,
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

/// Decide qué peticiones de efectos suenan realmente: respeta el cooldown de
/// cada efecto y un máximo de sonidos nuevos por frame, de modo que 20
/// combates en el mismo tick producen un único cañonazo, no veinte.
#[derive(Debug, Clone)]
pub struct SfxLimiter {
    last_played: [f64; Sfx::ALL.len()],
    max_per_frame: u32,
    played_this_frame: u32,
}

impl SfxLimiter {
    #[must_use]
    pub fn new(max_per_frame: u32) -> Self {
        Self {
            last_played: [f64::NEG_INFINITY; Sfx::ALL.len()],
            max_per_frame,
            played_this_frame: 0,
        }
    }

    /// Debe llamarse una vez al comienzo de cada frame.
    pub fn begin_frame(&mut self) {
        self.played_this_frame = 0;
    }

    /// `true` si el efecto puede sonar en el instante `now` (segundos de
    /// reloj de render); en ese caso queda registrado.
    pub fn allow(&mut self, sfx: Sfx, now: f64) -> bool {
        let last = &mut self.last_played[sfx.index()];
        if self.played_this_frame >= self.max_per_frame || now - *last < sfx.cooldown() {
            return false;
        }
        *last = now;
        self.played_this_frame += 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cooldown_collapses_bursts() {
        let mut lim = SfxLimiter::new(8);
        lim.begin_frame();
        let played = (0..20)
            .filter(|_| lim.allow(Sfx::NavalBattle, 10.0))
            .count();
        assert_eq!(played, 1, "20 batallas en el mismo tick → un solo sonido");
        lim.begin_frame();
        assert!(!lim.allow(Sfx::NavalBattle, 10.1));
        assert!(lim.allow(Sfx::NavalBattle, 10.0 + Sfx::NavalBattle.cooldown()));
        assert!(
            lim.allow(Sfx::UiClick, 10.1),
            "cada efecto tiene su propio cooldown"
        );
    }

    #[test]
    fn per_frame_cap() {
        let mut lim = SfxLimiter::new(2);
        lim.begin_frame();
        let n = Sfx::ALL.iter().filter(|&&s| lim.allow(s, 0.0)).count();
        assert_eq!(n, 2);
        lim.begin_frame();
        assert!(lim.allow(Sfx::PeaceTreaty, 0.0));
    }
}
