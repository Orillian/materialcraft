use super::{
    blur_device::{BlurDevice, WORKGROUP_SIDE},
    blur_submission::BlurSubmission,
};
use craft_texture::Image;
use materialcraft_nodes::atomic::{BlurExecution, GrayFilter};
use std::{collections::HashMap, sync::Arc, time::Instant};
use wgpu::{BufferUsages as Usage, util::DeviceExt};

impl BlurDevice {
    pub(super) fn filters(&mut self, inputs: &[&Image], filters: &[GrayFilter], grid: &Image, cancelled: &dyn Fn() -> bool) -> Option<(Image, BlurExecution)> {
        let start = Instant::now();
        self.release_expired_inputs();
        let device = &self.opened.device;
        let limits = device.limits();
        let plane_bytes = size_of_val(grid.data()) as u64;
        let largest = inputs.iter().fold(plane_bytes, |largest, image| largest.max(size_of_val(image.data()) as u64));
        if filters.is_empty()
            || largest > limits.max_buffer_size.min(limits.max_storage_buffer_binding_size)
            || grid.width().max(grid.height()).div_ceil(WORKGROUP_SIDE) > limits.max_compute_workgroups_per_dimension
            || self.opened.health.fault().is_some()
        {
            return None;
        }

        let mut uses = vec![0usize; inputs.len().checked_add(filters.len())?];
        for (index, filter) in filters.iter().enumerate() {
            super::maximum_level(filter.destination())?;
            match filter {
                GrayFilter::DirectionalWarp { sampling, .. } if !sampling.step.iter().all(|v| v.is_finite()) => return None,
                GrayFilter::Switch { opacity, .. } if !(0.0..=1.0).contains(opacity) => return None,
                _ => {}
            }
            for slot in filter.inputs() {
                if slot >= inputs.len() + index {
                    return None;
                }
                uses[slot] += 1;
            }
        }

        let mut input_upload_bytes = 0;
        let mut reused_input_bytes = 0;
        let mut buffers: Vec<Option<wgpu::Buffer>> = Vec::with_capacity(uses.len());
        let mut distinct = HashMap::new();
        for (index, image) in inputs.iter().enumerate() {
            let backing = Arc::as_ptr(image.shared_data());
            if let Some(&prior) = distinct.get(&backing) {
                let alias: &Option<wgpu::Buffer> = buffers.get(prior)?;
                buffers.push(alias.clone());
                continue;
            }
            // Admit as much distinct source storage as the two largest supported warp planes
            if input_upload_bytes + reused_input_bytes + size_of_val(image.data()) as u64 > 2 * super::MAX_PLANE_BYTES as u64 {
                return None;
            }
            distinct.insert(backing, index);
            let input = if let Some(existing) = self.resident(image) {
                reused_input_bytes += existing.size();
                existing.clone()
            } else {
                // Some adapters flush subnormal samples before applying displacement or opacity
                if !image.data().iter().all(|v| v.to_bits() <= 1.0_f32.to_bits() && !v.is_subnormal()) || cancelled() {
                    return None;
                }
                input_upload_bytes += size_of_val(image.data()) as u64;
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("Grayscale filter input"),
                    usage: Usage::STORAGE | Usage::COPY_SRC,
                    contents: bytemuck::cast_slice(image.data()),
                })
            };
            buffers.push(Some(input));
        }

        let buffer = |label, size, usage| device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false });
        let timestamps_fit = plane_bytes + 2 * wgpu::QUERY_SIZE as u64 <= limits.max_buffer_size;
        let queries = (timestamps_fit && device.features().contains(wgpu::Features::TIMESTAMP_QUERY))
            .then(|| device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("Filter timestamps"), ty: wgpu::QueryType::Timestamp, count: 2 }));
        let mut encoder = device.create_command_encoder(&Default::default());
        let mut free = Vec::new();
        let mut scratch_bytes = 0;
        // A wide group can fall back to ordinary evaluation when its live planes exceed the working budget
        const SCRATCH_BYTES: u64 = 4 * super::MAX_PLANE_BYTES as u64;
        for (index, filter) in filters.iter().copied().enumerate() {
            if cancelled() {
                return None;
            }
            let [a, b] = filter.inputs();
            let source = inputs.get(a).copied().unwrap_or(grid);
            let (entry, pipeline, step, tile) = match filter {
                GrayFilter::DirectionalWarp { sampling, .. } => ("warp", &mut self.warp_pipeline, sampling.step, sampling.tiling),
                GrayFilter::Switch { opacity, .. } => ("blend_switch", &mut self.switch_pipeline, [opacity, 0.0], [false; 2]),
            };
            let pipeline = pipeline.get_or_insert_with(|| {
                let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("Grayscale filters"),
                    source: wgpu::ShaderSource::Wgsl(concat!(include_str!("warp.wgsl"), include_str!("normalized.wgsl")).into()),
                });
                device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(entry),
                    layout: None,
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    cache: None,
                })
            });
            let output = if let Some(available) = free.pop() {
                available
            } else {
                scratch_bytes += plane_bytes;
                if scratch_bytes > SCRATCH_BYTES {
                    return None;
                }
                buffer("Grayscale filter plane", plane_bytes, Usage::STORAGE | Usage::COPY_SRC)
            };
            let settings = [
                source.width(),
                source.height(),
                grid.width(),
                grid.height(),
                step[0].to_bits(),
                step[1].to_bits(),
                u32::from(tile[0]) | (u32::from(tile[1]) << 1),
                super::maximum_level(filter.destination())?,
            ];
            let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Grayscale filter settings"),
                usage: Usage::UNIFORM,
                contents: bytemuck::cast_slice(&settings),
            });
            let bound = [&uniform, buffers[a].as_ref()?, buffers[b].as_ref()?, &output, &self.normalized];
            let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(entry),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &std::array::from_fn::<_, 5, _>(|slot| wgpu::BindGroupEntry { binding: slot as u32, resource: bound[slot].as_entire_binding() }),
            });
            let first = (index == 0).then_some(0);
            let last = (index + 1 == filters.len()).then_some(1);
            let timestamp_writes = queries.as_ref().filter(|_| first.is_some() || last.is_some()).map(|query_set| wgpu::ComputePassTimestampWrites {
                query_set,
                beginning_of_pass_write_index: first,
                end_of_pass_write_index: last,
            });
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some(entry), timestamp_writes });
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &bindings, &[]);
                pass.dispatch_workgroups(grid.width().div_ceil(WORKGROUP_SIDE), grid.height().div_ceil(WORKGROUP_SIDE), 1);
            }

            buffers.push(Some(output));
            for slot in [a, b] {
                uses[slot] -= 1;
                if slot >= inputs.len() && uses[slot] == 0 {
                    free.push(buffers[slot].take()?);
                }
            }
        }
        let output = buffers.pop()??;
        let timestamp_bytes = if queries.is_some() { 2 * wgpu::QUERY_SIZE as u64 } else { 0 };
        let readback = buffer("Grayscale filter readback", plane_bytes + timestamp_bytes, Usage::MAP_READ | Usage::COPY_DST);
        encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, plane_bytes);
        if let Some(queries) = queries {
            let resolved = buffer("Filter query resolve", timestamp_bytes, Usage::QUERY_RESOLVE | Usage::COPY_SRC);
            encoder.resolve_query_set(&queries, 0..2, &resolved, 0);
            encoder.copy_buffer_to_buffer(&resolved, 0, &readback, plane_bytes, timestamp_bytes);
        }
        if cancelled() || self.opened.health.fault().is_some() {
            return None;
        }
        let dispatches = u32::try_from(filters.len()).ok()?;
        let submitted = Instant::now();
        let index = self.opened.queue.submit([encoder.finish()]);
        let job = BlurSubmission { plane_bytes, submitted, dispatches, input_upload_bytes, reused_input_bytes, window_uploads: 0, index, readback, output };
        let result = self.finish(job, start, grid, cancelled)?;
        if let [first, second] = inputs {
            self.remember_warp_inputs((first, buffers[0].take()?), (second, buffers[1].take()?));
        }
        Some(result)
    }
}
