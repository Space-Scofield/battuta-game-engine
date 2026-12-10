//! Lote de quads instanciados con uniformes de cámara: la base común de los
//! marcadores de unidades y de las partículas (un draw call por lote).

use bytemuck::{Pod, Zeroable};

use crate::camera::Camera2D;

/// Uniformes de cámara compartidos por los shaders instanciados.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub(crate) struct CameraUniforms {
    center: [f32; 2],
    viewport: [f32; 2],
    zoom: f32,
    _pad: [f32; 3],
}

pub(crate) struct QuadBatch {
    label: &'static str,
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    uniforms: wgpu::Buffer,
    instances: wgpu::Buffer,
    stride: usize,
    capacity: usize,
    count: u32,
}

impl QuadBatch {
    const INITIAL_CAPACITY: usize = 1024;

    pub(crate) fn new(
        device: &wgpu::Device,
        target_format: wgpu::TextureFormat,
        label: &'static str,
        shader_source: &str,
        stride: usize,
        attributes: &[wgpu::VertexAttribute],
        blend: wgpu::BlendState,
    ) -> Self {
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: size_of::<CameraUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(label),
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
            label: Some(label),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniforms.as_entire_binding(),
            }],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(label),
            source: wgpu::ShaderSource::Wgsl(shader_source.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(label),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: stride as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes,
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let instances = Self::create_instance_buffer(device, label, stride, Self::INITIAL_CAPACITY);
        Self {
            label,
            pipeline,
            bind_group,
            uniforms,
            instances,
            stride,
            capacity: Self::INITIAL_CAPACITY,
            count: 0,
        }
    }

    fn create_instance_buffer(
        device: &wgpu::Device,
        label: &str,
        stride: usize,
        capacity: usize,
    ) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: (capacity * stride) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// Sube las instancias del frame (el buffer crece por duplicación).
    pub(crate) fn update<T: Pod>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        instances: &[T],
    ) {
        debug_assert_eq!(size_of::<T>(), self.stride);
        if instances.len() > self.capacity {
            self.capacity = instances.len().next_power_of_two();
            self.instances =
                Self::create_instance_buffer(device, self.label, self.stride, self.capacity);
        }
        if !instances.is_empty() {
            queue.write_buffer(&self.instances, 0, bytemuck::cast_slice(instances));
        }
        self.count = u32::try_from(instances.len()).unwrap_or(u32::MAX);
    }

    /// Sube los uniformes de cámara.
    pub(crate) fn prepare(&self, queue: &wgpu::Queue, camera: &Camera2D, viewport: [u32; 2]) {
        let u = CameraUniforms {
            center: camera.center,
            viewport: [viewport[0] as f32, viewport[1] as f32],
            zoom: camera.zoom,
            _pad: [0.0; 3],
        };
        queue.write_buffer(&self.uniforms, 0, bytemuck::bytes_of(&u));
    }

    /// Dibuja todas las instancias (6 vértices por quad).
    pub(crate) fn render(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.count == 0 {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_vertex_buffer(0, self.instances.slice(..));
        pass.draw(0..6, 0..self.count);
    }
}

#[cfg(test)]
pub(crate) fn validate_wgsl(source: &str) {
    let module = naga::front::wgsl::parse_str(source).expect("WGSL parseable");
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::default(),
    )
    .validate(&module)
    .expect("WGSL válido");
}

#[cfg(test)]
mod tests {
    #[test]
    fn uniforms_layout() {
        assert_eq!(size_of::<super::CameraUniforms>(), 32);
    }
}
