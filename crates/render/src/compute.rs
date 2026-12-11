//! Normalized image filters. One session owns its pipelines and most recent host/device result.
mod blur_device;
mod blur_submission;
mod blur_windows;
mod filter_device_state;
mod warp_device;
mod window_buffer;

use blur_device::BlurDevice;
use craft_texture::Image;
use filter_device_state::FilterDeviceState;
use materialcraft_core::OutputFormat;
use materialcraft_nodes::atomic::{BlurAxis, BlurExecution, BlurExecutor, GrayFilter, WarpSampling};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

// Cap the base plane separately from device binding limits. A job also owns a mip chain,
// its output and a readback; an adjacent filter may have one previous output on device
const MAX_PLANE_BYTES: usize = 64 << 20;
// The cold crossover includes opening a compute device. A one-axis job amortizes that cost later
const COLD_PIXEL_PASSES: u64 = 2 * 2048 * 2048;
const WARM_PIXELS: u64 = 512 * 512;

pub(super) fn executor() -> Option<Arc<dyn BlurExecutor>> {
    let preference = std::env::var("MATERIALCRAFT_COMPUTE").unwrap_or_default();
    (preference != "cpu").then(|| Arc::new(NativeFilters { force: preference == "gpu", device: Mutex::default() }) as _)
}

struct NativeFilters {
    force: bool,
    device: Mutex<FilterDeviceState>,
}

impl BlurExecutor for NativeFilters {
    fn execute(&self, image: &Image, passes: &[BlurAxis], format: OutputFormat, cancel: Option<&AtomicBool>) -> Option<(Image, BlurExecution)> {
        let maximum = maximum_level(format)?;
        let (w, h) = (image.width(), image.height());
        if !image.integer_sampling()
            || !w.is_power_of_two()
            || !h.is_power_of_two()
            || w.max(h) > craft_texture::MAX_SIDE
            || size_of_val(image.data()) > MAX_PLANE_BYTES
            || passes.is_empty()
            || !passes.iter().all(|axis| axis.supports_normalized_window(if axis.horizontal { w } else { h }))
        {
            return None;
        }

        let pixels = u64::from(w) * u64::from(h);
        self.run(pixels, pixels * passes.len() as u64, false, cancel, |device, cancelled| device.filter(image, passes, maximum, cancelled))
    }

    fn directional_warp(&self, source: &Image, map: &Image, sampling: WarpSampling, cancel: Option<&AtomicBool>) -> Option<(Image, BlurExecution)> {
        maximum_level(sampling.destination)?;
        if !source.integer_sampling()
            || ![source, map].iter().all(|image| {
                image.is_gray()
                    && image.width().is_power_of_two()
                    && image.height().is_power_of_two()
                    && image.width().max(image.height()) <= craft_texture::MAX_SIDE
                    && size_of_val(image.data()) <= MAX_PLANE_BYTES
            })
            || !sampling.step.iter().all(|v| v.is_finite())
        {
            return None;
        }
        let pixels = u64::from(map.width()) * u64::from(map.height());
        // Four texture taps and a second input. Include both transfers when choosing the cold crossover.
        self.run(pixels, pixels * 2, true, cancel, |device, cancelled| {
            device.filters(&[source, map], &[GrayFilter::DirectionalWarp { source: 0, map: 1, sampling }], map, cancelled)
        })
    }

    fn gray_filters(&self, inputs: &[&Image], filters: &[GrayFilter], cancel: Option<&AtomicBool>) -> Option<(Image, BlurExecution)> {
        let grid = *inputs.first()?;
        if filters.len() < 2
            || !grid.width().is_power_of_two()
            || !grid.height().is_power_of_two()
            || grid.width().max(grid.height()) > craft_texture::MAX_SIDE
            || size_of_val(grid.data()) > MAX_PLANE_BYTES
            || !inputs.iter().all(|image| image.is_gray() && image.integer_sampling() && (image.width(), image.height()) == (grid.width(), grid.height()))
        {
            return None;
        }
        let pixels = u64::from(grid.width()) * u64::from(grid.height());
        self.run(pixels, pixels.saturating_mul(filters.len() as u64), true, cancel, |device, cancelled| device.filters(inputs, filters, grid, cancelled))
    }
}

// All filter tables, image samples and uniforms are whole 32-bit words
fn initialized_buffer(device: &wgpu::Device, label: &str, usage: wgpu::BufferUsages, bytes: &[u8]) -> Option<wgpu::Buffer> {
    let buffer = device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: bytes.len() as u64, usage, mapped_at_creation: true });
    buffer.slice(..).get_mapped_range_mut().ok()?.copy_from_slice(bytes);
    buffer.unmap();
    Some(buffer)
}

fn maximum_level(format: OutputFormat) -> Option<u32> {
    match format {
        OutputFormat::U8 => Some(255),
        OutputFormat::Inherit | OutputFormat::U16 => Some(65535),
        _ => None,
    }
}

impl NativeFilters {
    fn run(
        &self,
        pixels: u64,
        cold_work: u64,
        warp: bool,
        cancel: Option<&AtomicBool>,
        submit: impl FnOnce(&mut BlurDevice, &dyn Fn() -> bool) -> Option<(Image, BlurExecution)>,
    ) -> Option<(Image, BlurExecution)> {
        let cancelled = || cancel.is_some_and(|flag| flag.load(Ordering::Relaxed));
        let mut slot = loop {
            if cancelled() {
                return None;
            }

            match self.device.try_lock() {
                Ok(slot) => break slot,
                Err(std::sync::TryLockError::WouldBlock) if pixels >= WARM_PIXELS => {
                    if cancel.is_none() {
                        break self.device.lock().ok()?;
                    }

                    // Let a superseded branch leave while another submission waits on the GPU
                    const CANCEL_CHECK_INTERVAL: std::time::Duration = std::time::Duration::from_millis(2);
                    std::thread::sleep(CANCEL_CHECK_INTERVAL);
                }
                Err(_) => return None,
            }
        };
        let too_small = if slot.cold() { cold_work < COLD_PIXEL_PASSES } else { pixels < WARM_PIXELS };
        if cancelled() || (!self.force && too_small) {
            return None;
        }
        let (device, setup_ms) = slot.acquire(self.force, warp)?;
        let mut result = submit(device, &cancelled);
        if let Some(fault) = device.opened.health.fault() {
            log::warn!("Material filter compute failed: {fault}");
            // A new device gets fresh pipelines and no images from the lost device
            *slot = if fault.is_lost() || fault.is_out_of_memory() { FilterDeviceState::Cold } else { FilterDeviceState::Unavailable };
            return None;
        }
        if let Some((_, stats)) = &mut result {
            stats.setup_ms = setup_ms;
        }
        result
    }
}

#[cfg(test)]
mod tests;
