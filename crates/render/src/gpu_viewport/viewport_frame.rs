use std::sync::Arc;

use super::map_texture::extent;

/// The color image the desktop shows. Read back only on an explicit export request.
#[derive(Clone)]
pub struct ViewportFrame {
    device: wgpu::Device,
    queue: wgpu::Queue,
    health: crate::DeviceHealth,
    texture: Arc<wgpu::Texture>,
    pub view: wgpu::TextureView,
    pub size: [u32; 2],
}

impl ViewportFrame {
    pub(super) fn new(device: &wgpu::Device, queue: &wgpu::Queue, health: &crate::DeviceHealth, size: [u32; 2]) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("3D viewport frame"),
            size: extent(size),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        Self { device: device.clone(), queue: queue.clone(), health: health.clone(), texture: Arc::new(texture), view, size }
    }

    pub(super) fn reusable(&self) -> bool {
        Arc::strong_count(&self.texture) == 1
    }

    pub(super) fn lease(&self) -> std::sync::Weak<wgpu::Texture> {
        Arc::downgrade(&self.texture)
    }

    pub fn read_rgba8(&self) -> Option<Vec<u8>> {
        if !self.health.is_ok() {
            return None;
        }

        let row = self.size[0] * 4;
        let alignment = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let stride = row.div_ceil(alignment) * alignment;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Viewport export readback"),
            size: u64::from(stride) * u64::from(self.size[1]),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            self.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride), rows_per_image: None } },
            extent(self.size),
        );
        let submission = self.queue.submit([encoder.finish()]);
        crate::gpu_wait::map_read(&self.health, &self.device, submission, &buffer, super::FRAME_WAIT, || false)?;
        let mapped = buffer.slice(..).get_mapped_range().ok()?;
        Some(mapped.chunks_exact(stride as usize).flat_map(|bytes| bytes[..row as usize].iter().copied()).collect())
    }
}

#[test]
fn a_shrunk_viewport_releases_the_old_texture_once_exports_finish() {
    use super::{CHANNELS, GpuViewport, RenderError, tests::compute_device};
    use crate::{Lighting, Scene, Settings};

    let _adapter_test = crate::NATIVE_ADAPTER_TEST.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(device) = compute_device() else { return };
    let mut gpu = GpuViewport::new(&device.device, &device.queue, device.health.clone());
    let scene = Arc::new(Scene::builtin("sphere"));
    let light = Arc::new(Lighting::new("studio"));
    let settings = Settings::default();
    let render = |gpu: &mut GpuViewport, size| gpu.render(&scene, [None; CHANNELS], &light, &settings, size);
    let export = render(&mut gpu, [128, 96]).unwrap();
    let pixels = export.read_rgba8().unwrap();
    let old_texture = Arc::downgrade(&export.texture);

    let shown = render(&mut gpu, [64, 48]).unwrap();
    gpu.release_oversized_frames(shown.size);
    assert!(matches!(render(&mut gpu, shown.size), Err(RenderError::Timeout)), "an export lost its reserved slot");
    assert_eq!(export.read_rgba8().unwrap(), pixels);

    drop(export);
    assert!(old_texture.upgrade().is_none(), "the spare still owns the larger texture");
    let next = render(&mut gpu, shown.size).unwrap();
    assert_eq!(shown.read_rgba8().unwrap(), next.read_rgba8().unwrap());
}
