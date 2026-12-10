//! Dirección musical: listas por contexto (paz/guerra) y qué pista debe
//! sonar. Lógica pura, sin dependencia del dispositivo de audio.

/// Contexto musical.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum Mood {
    #[default]
    Peace,
    War,
}

impl Mood {
    fn index(self) -> usize {
        self as usize
    }

    /// Carpeta del VFS con las pistas de este contexto.
    #[must_use]
    pub fn dir(self) -> &'static str {
        match self {
            Mood::Peace => "audio/music/peace",
            Mood::War => "audio/music/war",
        }
    }
}

/// Pista que debe sonar. `serial` cambia cada vez que se pide empezar una
/// pista nueva (aunque sea la misma repetida), lo que dispara el crossfade.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cue {
    pub mood: Mood,
    pub track: usize,
    pub serial: u64,
}

/// Estado de las listas de reproducción.
#[derive(Debug, Clone)]
pub struct MusicDirector {
    lengths: [usize; 2],
    position: [usize; 2],
    mood: Mood,
    serial: u64,
}

impl MusicDirector {
    /// `peace` y `war` son el número de pistas de cada lista.
    #[must_use]
    pub fn new(peace: usize, war: usize) -> Self {
        Self {
            lengths: [peace, war],
            position: [0, 0],
            mood: Mood::Peace,
            serial: 0,
        }
    }

    #[must_use]
    pub fn mood(&self) -> Mood {
        self.mood
    }

    /// Cambia de contexto. Cada lista recuerda por dónde iba, así que al
    /// volver a la paz no se repite siempre la primera pista.
    pub fn set_mood(&mut self, mood: Mood) -> bool {
        if mood == self.mood {
            return false;
        }
        self.mood = mood;
        self.serial += 1;
        true
    }

    /// Avanza a la siguiente pista de la lista actual (fin de pista o
    /// "saltar").
    pub fn advance(&mut self) {
        let i = self.mood.index();
        if self.lengths[i] > 0 {
            self.position[i] = (self.position[i] + 1) % self.lengths[i];
        }
        self.serial += 1;
    }

    /// Pista deseada; `None` si la lista del contexto actual está vacía.
    #[must_use]
    pub fn cue(&self) -> Option<Cue> {
        let i = self.mood.index();
        (self.lengths[i] > 0).then_some(Cue {
            mood: self.mood,
            track: self.position[i],
            serial: self.serial,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playlists_rotate_and_remember_position() {
        let mut d = MusicDirector::new(3, 2);
        assert_eq!(d.cue().map(|c| (c.mood, c.track)), Some((Mood::Peace, 0)));
        d.advance();
        d.advance();
        assert_eq!(d.cue().map(|c| c.track), Some(2));
        assert!(d.set_mood(Mood::War));
        assert!(!d.set_mood(Mood::War), "mismo contexto: sin crossfade");
        assert_eq!(d.cue().map(|c| (c.mood, c.track)), Some((Mood::War, 0)));
        d.advance();
        d.advance();
        assert_eq!(d.cue().map(|c| c.track), Some(0), "rota");
        d.set_mood(Mood::Peace);
        assert_eq!(d.cue().map(|c| c.track), Some(2), "recuerda la posición");
    }

    #[test]
    fn every_change_produces_a_new_cue() {
        let mut d = MusicDirector::new(1, 0);
        let a = d.cue();
        d.advance(); // única pista: se repite, pero es un cue nuevo
        assert_ne!(a, d.cue());
        assert_eq!(a.map(|c| c.track), d.cue().map(|c| c.track));
        d.set_mood(Mood::War);
        assert_eq!(d.cue(), None, "lista de guerra vacía: silencio");
    }
}
