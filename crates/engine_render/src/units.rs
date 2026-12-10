//! Marcadores de unidades con *instancing*: un único draw call para todos.

use bytemuck::{Pod, Zeroable};

use crate::camera::Camera2D;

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

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct UnitUniforms {
    center: [f32; 2],
    viewport: [f32; 2],
    zoom: f32,
    _pad: [f32; 3],
}

/// Pipeline y buffer de instancias de los marcadores.
pub struct UnitRenderer {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    uniforms: wgpu::Buffer,
    instances: wgpu::Buffer,
    capacity: usize,
    count: u32,
}

impl UnitRenderer {
    const INITIAL_CAPACITY: usize = 1024;

    #[must_use]
    pub fn new(device: &wgpu::Device, target_format: wgpu::TextureFormat) -> Self {
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("unit uniforms"),
            size: size_of::<UnitUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("unit layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("unit bind group"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniforms.as_entire_binding(),
            }],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("units.wgsl"),
            source: wgpu::ShaderSource::Wgsl(UNITS_SHADER.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("unit pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("unit pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<UnitInstance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![
                        0 => Float32x2,
                        1 => Float32,
                        2 => Uint32,
                        3 => Uint32,
                    ],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let instances = Self::create_instance_buffer(device, Self::INITIAL_CAPACITY);
        Self {
            pipeline,
            bind_group,
            uniforms,
            instances,
            capacity: Self::INITIAL_CAPACITY,
            count: 0,
        }
    }

    fn create_instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("unit instances"),
            size: (capacity * size_of::<UnitInstance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// Sube las instancias del frame (el buffer crece por duplicación).
    pub fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        instances: &[UnitInstance],
    ) {
        if instances.len() > self.capacity {
            self.capacity = instances.len().next_power_of_two();
            self.instances = Self::create_instance_buffer(device, self.capacity);
        }
        queue.write_buffer(&self.instances, 0, bytemuck::cast_slice(instances));
        self.count = u32::try_from(instances.len()).unwrap_or(u32::MAX);
    }

    /// Sube los uniformes de cámara.
    pub fn prepare(&self, queue: &wgpu::Queue, camera: &Camera2D, viewport: [u32; 2]) {
        let u = UnitUniforms {
            center: camera.center,
            viewport: [viewport[0] as f32, viewport[1] as f32],
            zoom: camera.zoom,
            _pad: [0.0; 3],
        };
        queue.write_buffer(&self.uniforms, 0, bytemuck::bytes_of(&u));
    }

    /// Dibuja todas las instancias.
    pub fn render(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.count == 0 {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_vertex_buffer(0, self.instances.slice(..));
        pass.draw(0..6, 0..self.count);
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
        assert_eq!(size_of::<UnitUniforms>(), 32);
    }

    #[test]
    fn shader_is_valid_wgsl() {
        let module = naga::front::wgsl::parse_str(UNITS_SHADER).expect("WGSL parseable");
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::default(),
        )
        .validate(&module)
        .expect("WGSL válido");
    }
}
