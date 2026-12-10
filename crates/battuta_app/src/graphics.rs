//! Recursos gráficos ligados a la ventana: wgpu, mapa y egui.

use std::sync::Arc;

use anyhow::Context as _;
use engine_map::IdMap;
use engine_render::{GpuContext, MapRenderer, OffscreenTarget, UnitRenderer, VfxRenderer, wgpu};
use winit::event_loop::ActiveEventLoop;
use winit::window::Window;

/// Resultado de intentar dibujar un frame.
pub enum FrameOutcome {
    /// Presentado; incluye la captura RGBA8 si se pidió.
    Presented(Option<anyhow::Result<Vec<u8>>>),
    /// No se pudo obtener la textura de la superficie.
    Skipped,
}

pub struct Graphics {
    pub window: Arc<Window>,
    pub gpu: GpuContext,
    pub map: MapRenderer,
    pub vfx: VfxRenderer,
    pub units: UnitRenderer,
    pub egui_ctx: egui::Context,
    pub egui_state: egui_winit::State,
    pub egui_renderer: egui_wgpu::Renderer,
}

impl Graphics {
    pub fn new(
        event_loop: &ActiveEventLoop,
        id_map: &IdMap,
        province_count: usize,
    ) -> anyhow::Result<Self> {
        let attributes = Window::default_attributes()
            .with_title("Battuta Engine")
            .with_inner_size(winit::dpi::LogicalSize::new(1600.0, 900.0));
        let window = Arc::new(
            event_loop
                .create_window(attributes)
                .context("creando la ventana")?,
        );

        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_with_display_handle_from_env(
                Box::new(event_loop.owned_display_handle()),
            ));
        let surface = instance
            .create_surface(Arc::clone(&window))
            .context("creando la superficie")?;
        let size = window.inner_size();
        let gpu = pollster::block_on(GpuContext::new(
            instance,
            surface,
            [size.width, size.height],
        ))?;
        let info = gpu.adapter.get_info();
        println!("GPU: {} ({:?})", info.name, info.backend);

        let map = MapRenderer::new(
            &gpu.device,
            &gpu.queue,
            gpu.config.format,
            id_map.as_raw(),
            [id_map.width(), id_map.height()],
            province_count,
        );

        let vfx = VfxRenderer::new(&gpu.device, gpu.config.format);
        let units = UnitRenderer::new(&gpu.device, gpu.config.format);

        let egui_ctx = egui::Context::default();
        let egui_state = egui_winit::State::new(
            egui_ctx.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            window.theme(),
            Some(gpu.device.limits().max_texture_dimension_2d as usize),
        );
        let egui_renderer = egui_wgpu::Renderer::new(
            &gpu.device,
            gpu.config.format,
            egui_wgpu::RendererOptions::default(),
        );

        Ok(Self {
            window,
            gpu,
            map,
            vfx,
            units,
            egui_ctx,
            egui_state,
            egui_renderer,
        })
    }

    /// Tamaño del viewport en píxeles físicos, como floats.
    pub fn viewport(&self) -> [f32; 2] {
        let [w, h] = self.gpu.size();
        [w as f32, h as f32]
    }

    /// Dibuja el mapa y la UI ya tessellada.
    ///
    /// - `present`: dibujar en la ventana (si la superficie da un frame).
    /// - `capture`: dibujar también en una textura offscreen y devolverla en
    ///   RGBA8. Funciona aunque la ventana no esté visible.
    pub fn render(
        &mut self,
        full_output: egui::FullOutput,
        present: bool,
        capture: bool,
    ) -> FrameOutcome {
        let egui::FullOutput {
            platform_output,
            textures_delta,
            shapes,
            pixels_per_point,
            ..
        } = full_output;
        self.egui_state
            .handle_platform_output(&self.window, platform_output);

        // Los deltas de textura (atlas de fuentes…) se aplican siempre, incluso
        // si después no se puede dibujar: egui no los vuelve a enviar.
        let device = &self.gpu.device;
        let queue = &self.gpu.queue;
        for (id, deltas) in &textures_delta.set {
            for delta in deltas {
                self.egui_renderer.update_texture(device, queue, *id, delta);
            }
        }

        let surface_frame = if present {
            self.acquire_surface_frame()
        } else {
            None
        };
        let outcome = if surface_frame.is_none() && !capture {
            FrameOutcome::Skipped
        } else {
            let device = &self.gpu.device;
            let queue = &self.gpu.queue;
            let primitives = self.egui_ctx.tessellate(shapes, pixels_per_point);
            let screen = egui_wgpu::ScreenDescriptor {
                size_in_pixels: self.gpu.size(),
                pixels_per_point,
            };
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame"),
            });
            let egui_cmds = self.egui_renderer.update_buffers(
                device,
                queue,
                &mut encoder,
                &primitives,
                &screen,
            );

            let surface_view = surface_frame.as_ref().map(|f| {
                f.texture
                    .create_view(&wgpu::TextureViewDescriptor::default())
            });
            let offscreen = capture
                .then(|| OffscreenTarget::new(device, self.gpu.size(), self.gpu.config.format));
            for target in surface_view
                .iter()
                .chain(offscreen.as_ref().map(|o| &o.view))
            {
                let mut pass = encoder
                    .begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("main pass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: target,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        ..Default::default()
                    })
                    .forget_lifetime();
                self.map.render(&mut pass);
                self.units.render(&mut pass);
                // Encima de las unidades: las chispas no deben quedar tapadas.
                self.vfx.render(&mut pass);
                self.egui_renderer.render(&mut pass, &primitives, &screen);
            }
            queue.submit(egui_cmds.into_iter().chain([encoder.finish()]));
            if let Some(frame) = surface_frame {
                self.window.pre_present_notify();
                queue.present(frame);
            }
            FrameOutcome::Presented(
                offscreen.map(|o| o.read_rgba8(device, queue).map_err(anyhow::Error::from)),
            )
        };

        for id in &textures_delta.free {
            self.egui_renderer.free_texture(id);
        }
        outcome
    }

    fn acquire_surface_frame(&mut self) -> Option<wgpu::SurfaceTexture> {
        match self.gpu.acquire() {
            Ok(f) => Some(f),
            Err(engine_render::FrameError::Skip) => None,
            Err(engine_render::FrameError::Lost) => {
                match self.gpu.instance.create_surface(Arc::clone(&self.window)) {
                    Ok(surface) => {
                        self.gpu.surface = surface;
                        let size = self.gpu.size();
                        self.gpu.resize(size);
                    }
                    Err(e) => eprintln!("no se pudo recrear la superficie: {e}"),
                }
                None
            }
        }
    }
}
