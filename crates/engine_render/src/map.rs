//! Renderizado del mapa político/temático.

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

use crate::camera::Camera2D;

/// Datos visuales de una provincia, tal como los lee el shader (8 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Pod, Zeroable)]
pub struct ProvinceVisual {
    /// Color RGBA8 empaquetado (`r | g << 8 | b << 16 | a << 24`), sRGB.
    pub color: u32,
    /// Grupo para fronteras gruesas (p. ej. país). Provincias vecinas con
    /// distinto grupo dibujan frontera de país. [`ProvinceVisual::NO_GROUP`]
    /// = sin grupo.
    pub group: u32,
}

impl ProvinceVisual {
    pub const NO_GROUP: u32 = u32::MAX;

    #[must_use]
    pub const fn new(rgb: [u8; 3], group: u32) -> Self {
        Self {
            color: rgb[0] as u32 | (rgb[1] as u32) << 8 | (rgb[2] as u32) << 16 | 0xFF << 24,
            group,
        }
    }
}

/// Parámetros estéticos del mapa.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MapStyle {
    /// Color fuera del mapa (sRGB lineal 0..1).
    pub background: [f32; 3],
    /// Grosor en píxeles de pantalla de las fronteras de provincia.
    pub province_border_px: f32,
    /// Grosor en píxeles de pantalla de las fronteras de grupo (país).
    pub group_border_px: f32,
    /// Zoom a partir del cual se ven las fronteras de provincia.
    pub province_border_min_zoom: f32,
}

impl Default for MapStyle {
    fn default() -> Self {
        Self {
            background: [0.06, 0.08, 0.12],
            province_border_px: 1.0,
            group_border_px: 2.0,
            province_border_min_zoom: 0.6,
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct Uniforms {
    center: [f32; 2],
    viewport: [f32; 2],
    background: [f32; 3],
    zoom: f32,
    map_size: [u32; 2],
    hover: u32,
    selected: u32,
    province_border_px: f32,
    group_border_px: f32,
    province_border_min_zoom: f32,
    _pad: f32,
}

/// Sin provincia resaltada.
pub const NONE: u32 = u32::MAX;

/// Pipeline y recursos GPU del mapa.
pub struct MapRenderer {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    uniforms: wgpu::Buffer,
    provinces: wgpu::Buffer,
    cpu_provinces: Vec<ProvinceVisual>,
    map_size: [u32; 2],
    hover: u32,
    selected: u32,
    pub style: MapStyle,
}

impl MapRenderer {
    /// Sube la imagen de ids (`width × height`, fila a fila) y crea el
    /// pipeline para `target_format`.
    ///
    /// # Panics
    /// Si `ids.len() != width * height`.
    #[must_use]
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target_format: wgpu::TextureFormat,
        ids: &[u32],
        map_size: [u32; 2],
        province_count: usize,
    ) -> Self {
        assert_eq!(
            ids.len(),
            map_size[0] as usize * map_size[1] as usize,
            "tamaño del mapa de ids"
        );

        let id_texture = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("province id map"),
                size: wgpu::Extent3d {
                    width: map_size[0],
                    height: map_size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R32Uint,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            bytemuck::cast_slice(ids),
        );
        let id_view = id_texture.create_view(&wgpu::TextureViewDescriptor::default());

        let cpu_provinces = vec![
            ProvinceVisual::new([128, 128, 128], ProvinceVisual::NO_GROUP);
            province_count.max(1)
        ];
        let provinces = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("province visuals"),
            contents: bytemuck::cast_slice(&cpu_provinces),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("map uniforms"),
            size: size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("map layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Uint,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("map bind group"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&id_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: provinces.as_entire_binding(),
                },
            ],
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("map.wgsl"),
            source: wgpu::ShaderSource::Wgsl(MAP_SHADER.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("map pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("map pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        Self {
            pipeline,
            bind_group,
            uniforms,
            provinces,
            cpu_provinces,
            map_size,
            hover: NONE,
            selected: NONE,
            style: MapStyle::default(),
        }
    }

    /// Tamaño del mapa en píxeles.
    #[must_use]
    pub const fn map_size(&self) -> [u32; 2] {
        self.map_size
    }

    /// Actualiza los datos visuales de las provincias. Solo se suben a GPU los
    /// tramos contiguos que han cambiado. Devuelve cuántas provincias cambiaron.
    pub fn update_provinces(&mut self, queue: &wgpu::Queue, visuals: &[ProvinceVisual]) -> usize {
        let n = visuals.len().min(self.cpu_provinces.len());
        let stride = size_of::<ProvinceVisual>() as u64;
        let mut changed = 0;
        let mut i = 0;
        while i < n {
            if visuals[i] == self.cpu_provinces[i] {
                i += 1;
                continue;
            }
            let start = i;
            while i < n && visuals[i] != self.cpu_provinces[i] {
                i += 1;
            }
            self.cpu_provinces[start..i].copy_from_slice(&visuals[start..i]);
            queue.write_buffer(
                &self.provinces,
                start as u64 * stride,
                bytemuck::cast_slice(&visuals[start..i]),
            );
            changed += i - start;
        }
        changed
    }

    /// Provincia bajo el cursor y provincia seleccionada (`None` = ninguna).
    pub fn set_highlight(&mut self, hover: Option<u32>, selected: Option<u32>) {
        self.hover = hover.unwrap_or(NONE);
        self.selected = selected.unwrap_or(NONE);
    }

    /// Sube los uniformes del frame.
    pub fn prepare(&self, queue: &wgpu::Queue, camera: &Camera2D, viewport: [u32; 2]) {
        let u = Uniforms {
            center: camera.center,
            viewport: [viewport[0] as f32, viewport[1] as f32],
            background: self.style.background,
            zoom: camera.zoom,
            map_size: self.map_size,
            hover: self.hover,
            selected: self.selected,
            province_border_px: self.style.province_border_px,
            group_border_px: self.style.group_border_px,
            province_border_min_zoom: self.style.province_border_min_zoom,
            _pad: 0.0,
        };
        queue.write_buffer(&self.uniforms, 0, bytemuck::bytes_of(&u));
    }

    /// Dibuja el mapa (un único triángulo a pantalla completa).
    pub fn render(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// Código WGSL del mapa.
pub const MAP_SHADER: &str = include_str!("../shaders/map.wgsl");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uniforms_match_wgsl_layout() {
        // Debe coincidir con `struct Uniforms` en map.wgsl (múltiplo de 16).
        assert_eq!(size_of::<Uniforms>(), 64);
        assert_eq!(size_of::<ProvinceVisual>(), 8);
    }

    #[test]
    fn packs_rgba() {
        assert_eq!(ProvinceVisual::new([1, 2, 3], 0).color, 0xFF03_0201);
    }

    #[test]
    fn shader_is_valid_wgsl() {
        let module = naga::front::wgsl::parse_str(MAP_SHADER).expect("WGSL parseable");
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::default(),
        )
        .validate(&module)
        .expect("WGSL válido");
    }
}
