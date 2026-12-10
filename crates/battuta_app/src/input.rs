//! Estado de entrada de ratón y teclado relevante para la cámara.

use winit::keyboard::KeyCode;

/// Distancia (px) por debajo de la cual un arrastre cuenta como clic.
pub const CLICK_SLOP: f32 = 4.0;

#[derive(Debug, Default)]
pub struct InputState {
    pub cursor: Option<[f32; 2]>,
    /// Posición donde empezó el arrastre y si ya superó el umbral de clic.
    pub drag: Option<Drag>,
    pub pan_left: bool,
    pub pan_right: bool,
    pub pan_up: bool,
    pub pan_down: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct Drag {
    pub start: [f32; 2],
    pub last: [f32; 2],
    pub moved: bool,
    /// Solo el botón izquierdo puede producir un clic al soltar.
    pub can_click: bool,
}

impl InputState {
    /// Actualiza las teclas de paneo; devuelve `true` si la tecla era de paneo.
    pub fn set_pan_key(&mut self, key: KeyCode, pressed: bool) -> bool {
        let slot = match key {
            KeyCode::KeyA | KeyCode::ArrowLeft => &mut self.pan_left,
            KeyCode::KeyD | KeyCode::ArrowRight => &mut self.pan_right,
            KeyCode::KeyW | KeyCode::ArrowUp => &mut self.pan_up,
            KeyCode::KeyS | KeyCode::ArrowDown => &mut self.pan_down,
            _ => return false,
        };
        *slot = pressed;
        true
    }

    /// Dirección de paneo por teclado (-1..1 en cada eje).
    pub fn pan_direction(&self) -> [f32; 2] {
        let axis = |neg: bool, pos: bool| f32::from(u8::from(pos)) - f32::from(u8::from(neg));
        [
            axis(self.pan_left, self.pan_right),
            axis(self.pan_up, self.pan_down),
        ]
    }
}
