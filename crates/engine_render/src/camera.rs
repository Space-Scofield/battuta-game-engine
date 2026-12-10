//! Cámara ortográfica 2D sobre el plano del mapa.
//!
//! Coordenadas de mundo = píxeles de la imagen de ids. `zoom` es el número de
//! píxeles de pantalla que ocupa un píxel de mapa.

/// Cámara 2D con paneo y zoom anclado al cursor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera2D {
    /// Punto del mundo en el centro de la pantalla.
    pub center: [f32; 2],
    /// Píxeles de pantalla por píxel de mapa.
    pub zoom: f32,
    pub min_zoom: f32,
    pub max_zoom: f32,
}

impl Default for Camera2D {
    fn default() -> Self {
        Self {
            center: [0.0, 0.0],
            zoom: 1.0,
            min_zoom: 0.1,
            max_zoom: 32.0,
        }
    }
}

impl Camera2D {
    /// Encuadra un mapa completo en el viewport y fija el zoom mínimo a la
    /// mitad de ese encuadre.
    pub fn fit(&mut self, map_size: [f32; 2], viewport: [f32; 2]) {
        let fit = (viewport[0] / map_size[0]).min(viewport[1] / map_size[1]);
        self.min_zoom = fit * 0.5;
        self.zoom = fit;
        self.center = [map_size[0] * 0.5, map_size[1] * 0.5];
    }

    /// Convierte una posición de pantalla (píxeles físicos) a mundo.
    #[must_use]
    pub fn screen_to_world(&self, screen: [f32; 2], viewport: [f32; 2]) -> [f32; 2] {
        [
            self.center[0] + (screen[0] - viewport[0] * 0.5) / self.zoom,
            self.center[1] + (screen[1] - viewport[1] * 0.5) / self.zoom,
        ]
    }

    /// Convierte una posición de mundo a pantalla.
    #[must_use]
    pub fn world_to_screen(&self, world: [f32; 2], viewport: [f32; 2]) -> [f32; 2] {
        [
            (world[0] - self.center[0]) * self.zoom + viewport[0] * 0.5,
            (world[1] - self.center[1]) * self.zoom + viewport[1] * 0.5,
        ]
    }

    /// Desplaza la cámara siguiendo un arrastre de `delta` píxeles de pantalla.
    pub fn pan_pixels(&mut self, delta: [f32; 2]) {
        self.center[0] -= delta[0] / self.zoom;
        self.center[1] -= delta[1] / self.zoom;
    }

    /// Multiplica el zoom por `factor` manteniendo fijo el punto bajo `cursor`.
    pub fn zoom_at(&mut self, factor: f32, cursor: [f32; 2], viewport: [f32; 2]) {
        let anchor = self.screen_to_world(cursor, viewport);
        self.zoom = (self.zoom * factor).clamp(self.min_zoom, self.max_zoom);
        let after = self.screen_to_world(cursor, viewport);
        self.center[0] += anchor[0] - after[0];
        self.center[1] += anchor[1] - after[1];
    }

    /// Impide que el centro salga de los límites del mapa.
    pub fn clamp_to(&mut self, map_size: [f32; 2]) {
        self.center[0] = self.center[0].clamp(0.0, map_size[0]);
        self.center[1] = self.center[1].clamp(0.0, map_size[1]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f32; 2], b: [f32; 2]) -> bool {
        (a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3
    }

    #[test]
    fn round_trip() {
        let cam = Camera2D {
            center: [100.0, 50.0],
            zoom: 2.5,
            ..Default::default()
        };
        let vp = [800.0, 600.0];
        let w = [123.0, 77.0];
        assert!(close(
            cam.screen_to_world(cam.world_to_screen(w, vp), vp),
            w
        ));
        assert!(close(
            cam.screen_to_world([400.0, 300.0], vp),
            [100.0, 50.0]
        ));
    }

    #[test]
    fn zoom_keeps_cursor_anchor() {
        let mut cam = Camera2D::default();
        let vp = [800.0, 600.0];
        let cursor = [700.0, 100.0];
        let before = cam.screen_to_world(cursor, vp);
        cam.zoom_at(3.0, cursor, vp);
        assert!((cam.zoom - 3.0).abs() < 1e-6);
        assert!(close(cam.screen_to_world(cursor, vp), before));
    }

    #[test]
    fn zoom_is_clamped_and_fit_centers() {
        let mut cam = Camera2D::default();
        cam.fit([2048.0, 1024.0], [1024.0, 768.0]);
        assert!((cam.zoom - 0.5).abs() < 1e-6);
        assert!(close(cam.center, [1024.0, 512.0]));
        cam.zoom_at(0.0001, [0.0, 0.0], [1024.0, 768.0]);
        assert!((cam.zoom - cam.min_zoom).abs() < 1e-6);
    }
}
