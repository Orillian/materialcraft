use super::{blur_submission::BlurSubmission, blur_windows::BlurWindows};
use craft_gpu_device::{Opened, Preference, Request};
use craft_texture::Image;
use materialcraft_nodes::atomic::{BlurAxis, BlurExecution};
use materialcraft_nodes::image_storage::{ImageStorage, pixel_allocation};
use std::sync::Weak;
use std::time::Instant;

pub(super) const WORKGROUP_SIDE: u32 = 8;

pub(super) fn filter_instance() -> Option<wgpu::Instance> {
    // An explicit Windows backend selection must reach the cook worker as well as presentation.
    // Keep the suite's ordinary shared instance and adapter ranking for automatic selection.
    #[cfg(windows)]
    if let Some(selected) = wgpu::Backends::from_env() {
        static VULKAN: std::sync::OnceLock<wgpu::Instance> = std::sync::OnceLock::new();
        static DX12: std::sync::OnceLock<wgpu::Instance> = std::sync::OnceLock::new();
        let supported = (wgpu::Backends::VULKAN | wgpu::Backends::DX12) & wgpu::Instance::enabled_backend_features();
        let admitted = selected & supported;
        if admitted.is_empty() {
            return None;
        }
        if admitted == supported {
            return craft_gpu_device::native_instance().ok();
        }
        let instance = if admitted == wgpu::Backends::DX12 { &DX12 } else { &VULKAN };
        return Some(
            instance
                .get_or_init(|| {
                    let mut descriptor = craft_gpu_device::native_descriptor();
                    descriptor.backends = admitted;
                    wgpu::Instance::new(descriptor)
                })
                .clone(),
        );
    }
    craft_gpu_device::native_instance().ok()
}

pub(super) struct BlurDevice {
    pub opened: Opened,
    windows: BlurWindows,
    layout: wgpu::BindGroupLayout,
    name: String,
    pipeline: wgpu::ComputePipeline,
    pub(super) normalized: wgpu::Buffer,
    pub(super) warp_pipeline: Option<wgpu::ComputePipeline>,
    pub(super) switch_pipeline: Option<wgpu::ComputePipeline>,
    last: Option<(Weak<dyn Send + Sync>, wgpu::Buffer)>,
    warp_inputs: Vec<(Weak<dyn Send + Sync>, wgpu::Buffer)>,
}

impl BlurDevice {
    pub fn open(force: bool) -> Result<Self, super::filter_device_state::SetupFailure> {
        use super::filter_device_state::SetupFailure;
        let instance = filter_instance().ok_or(SetupFailure::Unavailable)?;
        let timestamps = std::env::var_os("MATERIALCRAFT_COMPUTE_TIMESTAMPS").is_some_and(|value| value == "1");
        let optional_features = if timestamps { wgpu::Features::TIMESTAMP_QUERY } else { wgpu::Features::empty() };
        let opened =
            craft_gpu_device::open(&instance, None, &Preference::Auto, &Request { label: Some("MaterialCraft blur"), optional_features, ..Default::default() })
                .map_err(|e| if matches!(e, craft_gpu_device::OpenError::NoDevice(_)) { SetupFailure::Retry } else { SetupFailure::Unavailable })?;
        Self::from_opened(opened, force)
    }

    pub(super) fn from_opened(opened: Opened, force: bool) -> Result<Self, super::filter_device_state::SetupFailure> {
        use super::filter_device_state::SetupFailure;
        let backend = opened.candidate.backend;
        if !(backend == wgpu::Backend::Vulkan || cfg!(windows) && backend == wgpu::Backend::Dx12)
            || (!force && opened.candidate.device_type == wgpu::DeviceType::Cpu)
        {
            return Err(SetupFailure::Unavailable);
        }

        let device = &opened.device;
        let limits = device.limits();
        if limits.max_storage_buffers_per_shader_stage < 4
            || limits.max_compute_invocations_per_workgroup < WORKGROUP_SIDE.pow(2)
            || limits.max_compute_workgroup_size_x.min(limits.max_compute_workgroup_size_y) < WORKGROUP_SIDE
            || limits.max_storage_buffer_binding_size < (1 << 16) * size_of::<f32>() as u64
        {
            return Err(SetupFailure::Unavailable);
        }

        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("MaterialCraft blur"),
            source: wgpu::ShaderSource::Wgsl(concat!(include_str!("blur.wgsl"), include_str!("normalized.wgsl")).into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Blur passes"),
            entries: &std::array::from_fn::<_, 5, _>(|i| wgpu::BindGroupLayoutEntry {
                binding: i as u32,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: if i == 0 { wgpu::BufferBindingType::Uniform } else { wgpu::BufferBindingType::Storage { read_only: i >= 3 } },
                    has_dynamic_offset: i == 0,
                    min_binding_size: None,
                },
                count: None,
            }),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Blur passes"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("MaterialCraft blur"),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("blur"),
            compilation_options: Default::default(),
            cache: None,
        });
        if let Some(fault) = opened.health.fault() {
            return Err(if fault.is_lost() || fault.is_out_of_memory() { SetupFailure::Retry } else { SetupFailure::Unavailable });
        }

        // The float returned by division on the CPU is part of the stored-channel contract
        let levels: Vec<f32> = (0..=u16::MAX).map(|level| f32::from(level) / f32::from(u16::MAX)).collect();
        let normalized = super::initialized_buffer(device, "Normalized channel values", wgpu::BufferUsages::STORAGE, bytemuck::cast_slice(&levels))
            .ok_or(SetupFailure::Retry)?;
        let name = format!("{:?} / {}", opened.candidate.backend, opened.candidate.name);
        Ok(Self {
            opened,
            name,
            pipeline,
            layout,
            windows: BlurWindows::default(),
            normalized,
            warp_pipeline: None,
            switch_pipeline: None,
            last: None,
            warp_inputs: Vec::new(),
        })
    }

    pub fn filter(&mut self, image: &Image, passes: &[BlurAxis], maximum: u32, cancelled: impl Fn() -> bool) -> Option<(Image, BlurExecution)> {
        let start = Instant::now();
        let job = self.submit(image, passes, maximum, &cancelled)?;
        self.finish(job, start, image, cancelled)
    }

    pub(super) fn resident(&self, image: &Image) -> Option<&wgpu::Buffer> {
        let backing = pixel_allocation(image).0;
        self.last.iter().chain(&self.warp_inputs).find(|(owner, _)| owner.ptr_eq(&backing)).map(|(_, buffer)| buffer)
    }

    pub(super) fn remember_warp_inputs(&mut self, source: (&Image, wgpu::Buffer), map: (&Image, wgpu::Buffer)) {
        // The executor already bounds each input plane. Keep the last distinct pair for the next warp at any eligible size
        self.warp_inputs.clear();
        for (image, buffer) in [source, map] {
            let backing = pixel_allocation(image).0;
            if self.warp_inputs.iter().all(|(owner, _)| !owner.ptr_eq(&backing)) {
                self.warp_inputs.push((backing, buffer));
            }
        }
    }

    pub(super) fn release_expired_inputs(&mut self) {
        self.warp_inputs.retain(|(owner, _)| owner.strong_count() > 0);
        if self.last.as_ref().is_some_and(|(owner, _)| owner.strong_count() == 0) {
            self.last = None;
        }
    }

    pub(super) fn finish(&mut self, job: BlurSubmission, start: Instant, grid: &Image, cancelled: impl Fn() -> bool) -> Option<(Image, BlurExecution)> {
        let mut stats = BlurExecution {
            adapter: self.name.clone(),
            dispatches: job.dispatches,
            input_upload_bytes: job.input_upload_bytes,
            reused_input_bytes: job.reused_input_bytes,
            readback_bytes: job.plane_bytes,
            window_uploads: job.window_uploads,
            setup_ms: 0.0,
            encode_ms: (job.submitted - start).as_secs_f64() * 1000.0,
            submit_to_host_ms: 0.0,
            device_pass_ms: None,
        };
        let submitted = job.submitted;
        let (stored, buffer, device_pass_ms) = job.finish(&self.opened, grid.width(), grid.height(), grid.kind(), cancelled)?;
        self.last = Some((pixel_allocation(&stored).0, buffer));
        stats.device_pass_ms = device_pass_ms;
        stats.submit_to_host_ms = submitted.elapsed().as_secs_f64() * 1000.0;
        Some((stored, stats))
    }

    pub(super) fn submit(&mut self, image: &Image, passes: &[BlurAxis], maximum: u32, cancelled: impl Fn() -> bool) -> Option<BlurSubmission> {
        if self.opened.health.fault().is_some() {
            return None;
        }

        let (width, height) = (image.width(), image.height());
        let bytes = image.float_plane_bytes() as u64;
        let limits = self.opened.device.limits();
        let max_level = |axis: &BlurAxis| {
            let length = if axis.horizontal { width } else { height };
            (((axis.reach + 0.5) * 2.0).ceil() as u32).min(length).ilog2()
        };
        let deepest = passes.iter().map(max_level).max()?;
        let pyramid_bytes = bytes * 2 - (bytes >> deepest);
        if pyramid_bytes > limits.max_storage_buffer_binding_size
            || pyramid_bytes > limits.max_buffer_size
            || width.max(height).div_ceil(WORKGROUP_SIDE) > limits.max_compute_workgroups_per_dimension
        {
            return None;
        }

        self.release_expired_inputs();
        let resident = self.resident(image);
        // Caller-supplied float planes can carry the integer sampler flag with non-normalized data
        if cancelled() || (resident.is_none() && !pixel_allocation(image).2 && !image.data().iter().all(|value| (0.0..=1.0).contains(value))) {
            return None;
        }

        let device = &self.opened.device;
        let buffer = |label, size, usage| device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false });
        use wgpu::BufferUsages as Usage;
        let pyramid = buffer("Blur pyramid", pyramid_bytes, Usage::STORAGE | Usage::COPY_DST);
        let output = buffer("Blur output", bytes, Usage::STORAGE | Usage::COPY_SRC);
        let timestamps_fit = bytes + 2 * wgpu::QUERY_SIZE as u64 <= limits.max_buffer_size;
        let queries = (timestamps_fit && device.features().contains(wgpu::Features::TIMESTAMP_QUERY))
            .then(|| device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("Blur pass timestamps"), ty: wgpu::QueryType::Timestamp, count: 2 }));
        let timestamp_bytes = if queries.is_some() { 2 * wgpu::QUERY_SIZE as u64 } else { 0 };
        let readback = buffer("Blur readback", bytes + timestamp_bytes, Usage::COPY_DST | Usage::MAP_READ);
        let mut encoder = device.create_command_encoder(&Default::default());
        let mut input_upload_bytes = 0;
        let mut window_uploads = 0;
        let mut dispatches = 0;
        if let Some(previous) = resident {
            encoder.copy_buffer_to_buffer(previous, 0, &pyramid, 0, bytes);
        } else {
            input_upload_bytes = bytes;
            let upload = super::initialized_buffer(device, "Blur input upload", Usage::COPY_SRC, bytemuck::cast_slice(image.data()))?;
            encoder.copy_buffer_to_buffer(&upload, 0, &pyramid, 0, bytes);
        }

        let stride = (limits.min_uniform_buffer_offset_alignment as usize).max(32);
        let count: usize = passes.iter().map(|axis| max_level(axis) as usize + 1).sum();
        let size = stride.checked_mul(count)?;
        if size as u64 > limits.max_buffer_size.min(u64::from(u32::MAX)) {
            return None;
        }
        let mut settings = vec![0u8; size];
        let levels = |axis: &BlurAxis| (1..=max_level(axis)).chain(std::iter::once(0));
        for (slot, (axis, level)) in settings.chunks_exact_mut(stride).zip(passes.iter().flat_map(|axis| levels(axis).map(move |level| (axis, level)))) {
            let words = [
                width,
                height,
                image.channels() as u32,
                u32::from(axis.horizontal),
                level,
                u32::from(level != 0),
                maximum,
                (0.5 / (0.5 + axis.reach)).to_bits(),
            ];
            slot[..32].copy_from_slice(bytemuck::cast_slice(&words));
        }
        let uniform = super::initialized_buffer(device, "Blur settings", Usage::UNIFORM, &settings)?;
        for (index, axis) in passes.iter().enumerate() {
            if cancelled() {
                return None;
            }
            if index != 0 {
                encoder.copy_buffer_to_buffer(&output, 0, &pyramid, 0, bytes);
            }
            let length = if axis.horizontal { width } else { height };
            let (windows, uploaded) = self.windows.get(device, *axis, length)?;
            window_uploads += u32::from(uploaded);

            let data = [&pyramid, &output, &windows, &self.normalized];
            let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Blur axis"),
                layout: &self.layout,
                entries: &std::array::from_fn::<_, 5, _>(|i| wgpu::BindGroupEntry {
                    binding: i as u32,
                    resource: if i == 0 {
                        wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &uniform, offset: 0, size: wgpu::BufferSize::new(32) })
                    } else {
                        data[i - 1].as_entire_binding()
                    },
                }),
            });

            // Separate dispatches publish each mip before the next reads it
            for level in levels(axis) {
                let beginning = (index == 0 && level == 1).then_some(0);
                let end = (index + 1 == passes.len() && level == 0).then_some(1);
                let timestamp_writes = queries.as_ref().filter(|_| beginning.is_some() || end.is_some()).map(|query_set| wgpu::ComputePassTimestampWrites {
                    query_set,
                    beginning_of_pass_write_index: beginning,
                    end_of_pass_write_index: end,
                });
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("Blur"), timestamp_writes });
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &bindings, &[dispatches * stride as u32]);
                let (w, h) = if axis.horizontal { (width >> level, height) } else { (width, height >> level) };
                dispatches += 1;
                pass.dispatch_workgroups(w.div_ceil(WORKGROUP_SIDE), h.div_ceil(WORKGROUP_SIDE), 1);
            }
        }

        encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, bytes);
        if let Some(queries) = &queries {
            let resolved = buffer("Blur query resolve", timestamp_bytes, Usage::QUERY_RESOLVE | Usage::COPY_SRC);
            encoder.resolve_query_set(queries, 0..2, &resolved, 0);
            encoder.copy_buffer_to_buffer(&resolved, 0, &readback, bytes, timestamp_bytes);
        }
        let submitted = Instant::now();
        let index = self.opened.queue.submit([encoder.finish()]);
        Some(BlurSubmission {
            index,
            readback,
            output,
            plane_bytes: bytes,
            submitted,
            dispatches,
            input_upload_bytes,
            reused_input_bytes: bytes - input_upload_bytes,
            window_uploads,
        })
    }
}
