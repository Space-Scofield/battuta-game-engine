//! Contexto de dispositivo y superficie de presentación.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum GpuError {
    #[error("no se encontró un adaptador gráfico compatible: {0}")]
    Adapter(#[from] wgpu::RequestAdapterError),
    #[error("no se pudo crear el dispositivo: {0}")]
    Device(#[from] wgpu::RequestDeviceError),
    #[error("la superficie no es compatible con el adaptador")]
    IncompatibleSurface,
}

/// Motivo por el que no se pudo obtener un frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum FrameError {
    /// Saltar este frame (ventana oculta, timeout…).
    #[error("frame omitido")]
    Skip,
    /// La superficie se perdió y hay que recrearla.
    #[error("superficie perdida")]
    Lost,
}

/// Dispositivo, cola y superficie configurada.
pub struct GpuContext {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub surface: wgpu::Surface<'static>,
    pub config: wgpu::SurfaceConfiguration,
}

impl GpuContext {
    /// Inicializa el dispositivo para una superficie ya creada.
    ///
    /// # Errors
    /// Si no hay adaptador o dispositivo compatibles.
    pub async fn new(
        instance: wgpu::Instance,
        surface: wgpu::Surface<'static>,
        size: [u32; 2],
    ) -> Result<Self, GpuError> {
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                force_fallback_adapter: false,
                compatible_surface: Some(&surface),
                apply_limit_buckets: false,
            })
            .await?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("battuta device"),
                required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await?;

        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(wgpu::TextureFormat::is_srgb)
            .or_else(|| caps.formats.first().copied())
            .ok_or(GpuError::IncompatibleSurface)?;
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size[0].max(1),
            height: size[1].max(1),
            present_mode: wgpu::PresentMode::AutoVsync,
            desired_maximum_frame_latency: 2,
            alpha_mode: caps
                .alpha_modes
                .first()
                .copied()
                .unwrap_or(wgpu::CompositeAlphaMode::Auto),
            view_formats: vec![],
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        surface.configure(&device, &config);
        Ok(Self {
            instance,
            adapter,
            device,
            queue,
            surface,
            config,
        })
    }

    /// Reconfigura la superficie tras un cambio de tamaño.
    pub fn resize(&mut self, size: [u32; 2]) {
        if size[0] == 0 || size[1] == 0 {
            return;
        }
        self.config.width = size[0];
        self.config.height = size[1];
        self.surface.configure(&self.device, &self.config);
    }

    /// Tamaño actual de la superficie en píxeles físicos.
    #[must_use]
    pub fn size(&self) -> [u32; 2] {
        [self.config.width, self.config.height]
    }

    /// Obtiene la textura del siguiente frame, reconfigurando si hace falta.
    ///
    /// # Errors
    /// [`FrameError::Skip`] si conviene saltar el frame; [`FrameError::Lost`]
    /// si la superficie debe recrearse.
    pub fn acquire(&mut self) -> Result<wgpu::SurfaceTexture, FrameError> {
        use wgpu::CurrentSurfaceTexture as C;
        match self.surface.get_current_texture() {
            C::Success(t) => Ok(t),
            C::Suboptimal(t) => {
                self.surface.configure(&self.device, &self.config);
                Ok(t)
            }
            C::Outdated => {
                self.surface.configure(&self.device, &self.config);
                Err(FrameError::Skip)
            }
            C::Timeout | C::Occluded | C::Validation => Err(FrameError::Skip),
            C::Lost => Err(FrameError::Lost),
        }
    }
}
