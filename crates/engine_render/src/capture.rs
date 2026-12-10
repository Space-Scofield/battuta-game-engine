//! Lectura de frames renderizados a CPU (capturas de pantalla, tests visuales).

use thiserror::Error;

#[derive(Debug, Error)]
pub enum CaptureError {
    #[error("formato de captura no soportado: {0:?}")]
    UnsupportedFormat(wgpu::TextureFormat),
    #[error("fallo al mapear el buffer de lectura: {0}")]
    Map(#[from] wgpu::BufferAsyncError),
    #[error("fallo esperando a la GPU: {0}")]
    Poll(#[from] wgpu::PollError),
    #[error("el mapeo del buffer no terminó")]
    NotMapped,
}

/// Textura offscreen del mismo formato que la superficie, copiable a CPU.
pub struct OffscreenTarget {
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub size: [u32; 2],
}

impl OffscreenTarget {
    #[must_use]
    pub fn new(device: &wgpu::Device, size: [u32; 2], format: wgpu::TextureFormat) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("offscreen capture"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            texture,
            view,
            size,
        }
    }

    /// Copia la textura a CPU como RGBA8 (bloqueante; solo para herramientas).
    ///
    /// # Errors
    /// Si el formato no es RGBA8/BGRA8 o falla el mapeo.
    pub fn read_rgba8(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<Vec<u8>, CaptureError> {
        use wgpu::TextureFormat as F;
        let format = self.texture.format();
        let swap_rb = match format {
            F::Rgba8Unorm | F::Rgba8UnormSrgb => false,
            F::Bgra8Unorm | F::Bgra8UnormSrgb => true,
            other => return Err(CaptureError::UnsupportedFormat(other)),
        };
        let [w, h] = self.size;
        let unpadded = w * 4;
        let padded = unpadded.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("capture readback"),
            size: u64::from(padded) * u64::from(h),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("capture"),
        });
        encoder.copy_texture_to_buffer(
            self.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        queue.submit([encoder.finish()]);

        let (tx, rx) = std::sync::mpsc::channel();
        buffer.map_async(wgpu::MapMode::Read, .., move |r| {
            // El receptor solo desaparece si ya abandonamos la espera.
            let _ = tx.send(r);
        });
        device.poll(wgpu::PollType::wait_indefinitely())?;
        rx.recv().map_err(|_| CaptureError::NotMapped)??;

        let data = buffer
            .get_mapped_range(..)
            .map_err(|_| CaptureError::NotMapped)?;
        let mut out = Vec::with_capacity((unpadded * h) as usize);
        for row in data.chunks(padded as usize) {
            for px in row[..unpadded as usize].as_chunks::<4>().0 {
                if swap_rb {
                    out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
                } else {
                    out.extend_from_slice(px.as_slice());
                }
            }
        }
        drop(data);
        buffer.unmap();
        Ok(out)
    }
}
