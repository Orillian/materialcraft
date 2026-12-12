use craft_gpu_device::Opened;
use craft_texture::{Image, Kind, Limits};
use std::{sync::mpsc, time::Duration};

const READBACK_TIMEOUT: Duration = Duration::from_secs(10);

pub(super) struct BlurSubmission {
    pub plane_bytes: u64,
    pub submitted: std::time::Instant,
    pub dispatches: u32,
    pub input_upload_bytes: u64,
    pub reused_input_bytes: u64,
    pub window_uploads: u32,
    pub index: wgpu::SubmissionIndex,
    pub readback: wgpu::Buffer,
    pub output: wgpu::Buffer,
}

impl BlurSubmission {
    pub fn finish(self, device: &Opened, width: u32, height: u32, kind: Kind, cancelled: impl Fn() -> bool) -> Option<(Image, wgpu::Buffer, Option<f64>)> {
        if device.health.fault().is_some() {
            return None;
        }

        let (tx, rx) = mpsc::channel();
        let slice = self.readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });

        // Drain submitted work before releasing scratch, even when an edit cancels publication
        if !device.health.wait_timeout(&device.device, self.index, READBACK_TIMEOUT) || cancelled() || device.health.fault().is_some() {
            return None;
        }

        rx.try_recv().ok()?.ok()?;
        let mapped = slice.get_mapped_range().ok()?;
        let (plane, timestamps) = mapped.split_at(usize::try_from(self.plane_bytes).ok()?);
        let data = bytemuck::try_cast_slice::<_, f32>(plane).ok()?.to_vec();
        let device_ms = match bytemuck::try_cast_slice::<_, u64>(timestamps).ok()? {
            &[begin, end] => end.checked_sub(begin).map(|ticks| ticks as f64 * f64::from(device.queue.get_timestamp_period()) / 1_000_000.0),
            _ => None,
        };
        drop(mapped);
        self.readback.unmap();

        let image = Image::from_data(width, height, kind, data, &Limits::default()).ok()?.with_integer_sampling(true);
        Some((image, self.output, device_ms))
    }
}
