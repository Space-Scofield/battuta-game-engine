//! Marcadores de unidades con *instancing*: un único draw call para todos.

use bytemuck::{Pod, Zeroable};

use crate::camera::Camera2D;
use crate::instanced::QuadBatch;

/// Tipo de marcador (debe coincidir con las constantes de `units.wgsl`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum MarkerKind {
    Army = 0,
    ArmySelected = 1,
    PathDot = 2,
    Destination = 3,
}

/// Una instancia: posición en coordenadas de mundo y tamaño en píxeles de
/// pantalla (constante con el zoom).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct UnitInstance {
    pub position: [f32; 2],
    pub size_px: f32,
    /// RGBA8 empaquetado, sRGB.
    pub color: u32,
    pub kind: u32,
    pub _pad: u32,
}

impl UnitInstance {
    #[must_use]
    pub fn new(position: [f32; 2], size_px: f32, rgb: [u8; 3], kind: MarkerKind) -> Self {
        let color =
            u32::from(rgb[0]) | u32::from(rgb[1]) << 8 | u32::from(rgb[2]) << 16 | 0xFF << 24;
        Self {
            position,
            size_px,
            color,
            kind: kind as u32,
            _pad: 0,
        }
    }
}

/// Pipeline y buffer de instancias de los marcadores.
pub struct UnitRenderer {
    batch: QuadBatch,
}

impl UnitRenderer {
    #[must_use]
    pub fn new(device: &wgpu::Device, target_format: wgpu::TextureFormat) -> Self {
        let batch = QuadBatch::new(
            device,
            target_format,
            "units",
            UNITS_SHADER,
            size_of::<UnitInstance>(),
            &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32, 2 => Uint32, 3 => Uint32],
            wgpu::BlendState::ALPHA_BLENDING,
        );
        Self { batch }
    }

    /// Sube las instancias del frame.
    pub fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        instances: &[UnitInstance],
    ) {
        self.batch.update(device, queue, instances);
    }

    /// Sube los uniformes de cámara.
    pub fn prepare(&self, queue: &wgpu::Queue, camera: &Camera2D, viewport: [u32; 2]) {
        self.batch.prepare(queue, camera, viewport);
    }

    /// Dibuja todas las instancias.
    pub fn render(&self, pass: &mut wgpu::RenderPass<'_>) {
        self.batch.render(pass);
    }
}

/// Código WGSL de los marcadores.
pub const UNITS_SHADER: &str = include_str!("../shaders/units.wgsl");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts() {
        assert_eq!(size_of::<UnitInstance>(), 24);
    }

    #[test]
    fn shader_is_valid_wgsl() {
        crate::instanced::validate_wgsl(UNITS_SHADER);
    }
}
