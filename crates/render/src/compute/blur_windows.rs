use super::window_buffer::WindowBuffer;
use materialcraft_nodes::atomic::BlurAxis;
use wgpu::util::DeviceExt;

/// Keep the most recent sampling table for each axis, independent of image content.
#[derive(Default)]
pub(super) struct BlurWindows {
    axes: [Option<WindowBuffer>; 2],
}

impl BlurWindows {
    pub fn get(&mut self, device: &wgpu::Device, axis: BlurAxis, length: u32) -> Option<(wgpu::Buffer, bool)> {
        let slot = &mut self.axes[usize::from(!axis.horizontal)];
        if let Some(saved) = slot
            && saved.length == length
            && saved.reach == axis.reach
            && saved.tile == axis.tile
        {
            return Some((saved.buffer.clone(), false));
        }

        let mut table = vec![0; length as usize + 1];
        for position in 0..length {
            table[position as usize] = table.len() as u32;
            for tap in axis.normalized_taps(length, position) {
                table.extend([tap.level, tap.first, tap.second, tap.fraction.unwrap_or(u32::MAX), tap.weight.to_bits()]);
            }
        }
        table[length as usize] = table.len() as u32;
        let limits = device.limits();
        let bytes = bytemuck::cast_slice(&table);
        if bytes.len() as u64 > limits.max_storage_buffer_binding_size.min(limits.max_buffer_size) {
            return None;
        }
        let buffer =
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("Blur windows"), usage: wgpu::BufferUsages::STORAGE, contents: bytes });
        *slot = Some(WindowBuffer { length, reach: axis.reach, tile: axis.tile, buffer: buffer.clone() });
        Some((buffer, true))
    }
}
