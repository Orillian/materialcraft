use super::*;
use craft_texture::Kind;
use materialcraft_nodes::{CookContext, find, output_precision, resolve_params};
use std::collections::BTreeMap;

#[test]
fn declined_filters_leave_input_storage_unchanged() {
    use craft_texture::{ImageError, Limits};
    use materialcraft_nodes::image_storage::pixel_allocation;

    // Packed-capable craft-texture provides the inherent constructor. The released pin uses the float reference
    trait FloatFixture {
        fn from_unorm8(w: u32, h: u32, kind: Kind, bytes: Vec<u8>, limits: &Limits) -> Result<Image, ImageError>;
    }
    impl FloatFixture for Image {
        fn from_unorm8(w: u32, h: u32, kind: Kind, bytes: Vec<u8>, limits: &Limits) -> Result<Image, ImageError> {
            let values: Vec<_> = bytes.into_iter().map(|v| f32::from(v) / 255.0).collect();
            Ok(Image::from_data(w, h, kind, values, limits)?.with_integer_sampling(true))
        }
    }

    let limits = Limits::default();
    let codes = vec![29; 32 * 16];
    let images: [Image; 3] = std::array::from_fn(|_| Image::from_unorm8(32, 16, Kind::Gray, codes.clone(), &limits).unwrap());
    let expected = <Image as FloatFixture>::from_unorm8(32, 16, Kind::Gray, codes, &limits).unwrap();
    let before = images.each_ref().map(|image| pixel_allocation(image).1);
    let executor = NativeFilters::default();
    let sampling = WarpSampling { step: [0.25, 0.0], tiling: [false, true], destination: OutputFormat::U16 };
    let axis = BlurAxis { reach: 7.25, horizontal: true, tile: true };
    let switch = GrayFilter::Switch { foreground: 0, background: 0, opacity: 0.5, destination: OutputFormat::U16 };

    assert!(executor.execute(&images[0], &[axis], OutputFormat::U16, None).is_none());
    assert!(executor.directional_warp(&images[1], &images[1], sampling, None).is_none());
    assert!(executor.gray_filters(&[&images[2]], &[switch, switch], None).is_none());

    assert_eq!(images.each_ref().map(|image| pixel_allocation(image).1), before);
    assert_eq!(images[0], expected);
}

#[test]
#[cfg_attr(not(feature = "compute-adapter-tests"), ignore = "requires an admitted compute adapter")]
fn resident_switch_preserves_fractional_weights_at_u16_rounding_boundaries() {
    let executor = NativeFilters { force: true, ..Default::default() };
    let plane = |stride: u16| Image::gray(256, 256, |x, y| f32::from(((y * 256 + x) as u16).wrapping_mul(stride)) / 65535.0).with_integer_sampling(true);
    let fg = plane(1571);
    let bg = plane(9041);
    for opacity in [0.1_f32, 0.2713, 0.8] {
        let filters = [
            GrayFilter::Switch { foreground: 0, background: 1, opacity, destination: OutputFormat::U16 },
            GrayFilter::Switch { foreground: 2, background: 2, opacity: 1.0, destination: OutputFormat::U16 },
        ];
        let reference = Image::gray(256, 256, |x, y| {
            let foreground = fg.get_gray(i64::from(x), i64::from(y), false) * opacity;
            bg.get_gray(i64::from(x), i64::from(y), false).mul_add(1.0 - opacity, foreground)
        });
        let expected = output_precision::apply(reference, OutputFormat::U16);
        let (actual, stats) = executor.gray_filters(&[&fg, &bg], &filters, None).unwrap();
        assert_eq!(stats.dispatches, 2);
        let mismatch = actual.data().iter().zip(expected.data()).position(|(a, b)| a.to_bits() != b.to_bits());
        assert_eq!(mismatch, None, "stored Switch with opacity {opacity}");
    }
}

#[test]
#[cfg_attr(not(feature = "compute-adapter-tests"), ignore = "requires an admitted compute adapter")]
fn resident_warps_and_switches_match_each_stored_cpu_channel_with_one_readback() {
    use materialcraft_core::Value;
    let executor = NativeFilters { force: true, ..Default::default() };
    let source = Image::gray(64, 32, |x, y| ((x * 1297 + y * 121) % 65536) as f32 / 65535.0).with_integer_sampling(true);
    let map = Image::gray(64, 32, |x, y| ((x ^ y) % 17) as f32 / 16.0).with_integer_sampling(true);
    let mut cpu = vec![source.clone(), map.clone()];
    let mut filters = Vec::new();
    let mut formats = vec![OutputFormat::U16; 2];
    let variables = BTreeMap::from([("$tiling".into(), Value::Int(1))]);
    for (name, a, b, weight, destination) in [
        ("directional_warp", 0, 1, 0.5, OutputFormat::U16),
        ("blend", 2, 0, 0.35, OutputFormat::U8),
        ("directional_warp", 3, 1, 0.875, OutputFormat::U16),
        ("blend", 2, 4, 0.2713, OutputFormat::U16),
    ] {
        let definition = find(name).unwrap();
        let params = if name == "directional_warp" {
            let sampling = WarpSampling::new(64, 32, 13.5, weight, [true, false], destination);
            filters.push(GrayFilter::DirectionalWarp { source: a, map: b, sampling });
            BTreeMap::from([("angle".into(), Value::Float(weight)), ("intensity".into(), Value::Float(13.5))])
        } else {
            filters.push(GrayFilter::Switch { foreground: a, background: b, opacity: weight, destination });
            BTreeMap::from([("mode".into(), Value::Enum(7)), ("opacity".into(), Value::Float(weight))])
        };
        let params = resolve_params(definition, &params);
        let images = [Some(cpu[a].clone()), Some(cpu[b].clone())];
        let context = CookContext {
            w: 64,
            h: 32,
            seed: 0,
            tile: false,
            inputs: &images,
            input_formats: &[formats[a], formats[b]],
            format: destination,
            params: &params,
            vars: &variables,
            resource: &|_| None,
        };
        cpu.push(output_precision::apply((definition.cook)(&context).unwrap().remove(0), destination));
        formats.push(destination);
    }
    let inputs = [&source, &map];
    assert!(executor.gray_filters(&inputs, &filters, Some(&AtomicBool::new(true))).is_none());
    let (image, stats) = executor.gray_filters(&inputs, &filters, None).unwrap();
    assert_eq!(image, *cpu.last().unwrap());
    assert!(image.integer_sampling());
    assert_eq!(stats.dispatches as usize, filters.len());
    assert_eq!(stats.readback_bytes, size_of_val(image.data()) as u64);
}

#[test]
fn an_isolated_warp_stays_on_cpu_and_the_next_demand_finishes_device_selection() {
    let mut state = FilterDeviceState::default();
    assert!(state.acquire(false, true).is_none());
    assert!(matches!(state, FilterDeviceState::WarpSeen));

    assert!(state.acquire_with(false, true, |_| Err(filter_device_state::SetupFailure::Retry)).is_none());
    assert!(matches!(state, FilterDeviceState::Cold));
    assert!(state.acquire_with(false, true, |_| panic!("the first isolated warp stays on CPU")).is_none());
    assert!(matches!(state, FilterDeviceState::WarpSeen));
    let available = state.acquire(false, true).is_some();
    if matches!(state, FilterDeviceState::Cold) {
        assert!(!available);
        assert!(state.acquire_with(false, false, |_| Err(filter_device_state::SetupFailure::Unavailable)).is_none());
        assert!(matches!(state, FilterDeviceState::Unavailable));
    } else {
        assert!(matches!(state, FilterDeviceState::Ready(_) | FilterDeviceState::Unavailable));
    }
    let reused = state.acquire_with(false, false, |_| panic!("a selected device or known absence is reused"));
    assert_eq!(reused.is_some(), available);
    assert!(reused.is_none_or(|(_, ms)| ms == 0.0));
}

#[test]
#[cfg_attr(not(feature = "compute-adapter-tests"), ignore = "requires an admitted compute adapter")]
fn directional_warp_matches_the_cpu_at_texel_ties_and_across_tiled_edges() {
    use materialcraft_core::Value;
    use materialcraft_nodes::atomic::directional_warp_with;

    let executor = NativeFilters { force: true, ..Default::default() };
    let def = find("directional_warp").unwrap();
    let source = Image::gray(128, 64, |x, y| ((x + 353 * y).wrapping_mul(2654435761) >> 16) as f32 / 65535.0).with_integer_sampling(true);
    for (width, height) in [(64, 32), (128, 64)] {
        let map = Image::gray(width, height, |x, y| match (x + y) % 4 {
            0 => 0.0,
            1 => 1.0,
            2 => 0.5,
            _ => ((41 * x + 179 * y).wrapping_mul(2654435761) >> 16) as f32 / 65535.0,
        })
        .with_integer_sampling(true);
        let images = [Some(source.clone()), Some(map)];
        for format in [OutputFormat::U8, OutputFormat::U16] {
            for (angle, strength, tiling) in [(0.0, 1.0 / 64.0, 0), (0.25, 32.0, 1), (0.03125, -23.75, 2), (0.7125, 375.25, 3), (0.5, 1.0 / 32.0, 3)] {
                let vars = BTreeMap::from([("$tiling".into(), Value::Int(tiling))]);
                let params = resolve_params(def, &BTreeMap::from([("intensity".into(), Value::Float(strength)), ("angle".into(), Value::Float(angle))]));
                let ctx = CookContext {
                    w: width,
                    h: height,
                    seed: 0,
                    tile: false,
                    inputs: &images,
                    input_formats: &[OutputFormat::U16; 2],
                    params: &params,
                    vars: &vars,
                    resource: &|_| None,
                    format,
                };
                let expected = output_precision::apply((def.cook)(&ctx).unwrap().remove(0), format);
                let actual = directional_warp_with(&ctx, &mut |image, amount, sampling| {
                    let (output, stats) = executor.directional_warp(image, amount, sampling, None).expect("device warp required");
                    assert_eq!(stats.dispatches, 1);
                    Ok(Some(output))
                })
                .unwrap()
                .remove(0);
                assert!(actual.integer_sampling());
                let difference = actual.data().iter().zip(expected.data()).enumerate().find(|(_, (a, b))| a.to_bits() != b.to_bits());
                assert!(difference.is_none(), "{width}x{height} {angle} {strength} {tiling} {format:?}: {difference:?}");
            }
        }
    }
    let sampling = WarpSampling { step: [0.1, -0.2], tiling: [false, true], destination: OutputFormat::U16 };
    let large_source = Image::gray(4096, 4096, |_, _| 0.5).with_integer_sampling(true);
    let small_map = Image::gray(8, 8, |_, _| 0.0).with_integer_sampling(true);
    let (first, _) = executor.directional_warp(&large_source, &small_map, sampling, None).unwrap();
    let (again, repeated) = executor.directional_warp(&large_source, &small_map, sampling, None).unwrap();
    assert_eq!(first.data(), again.data());
    assert_eq!(repeated.input_upload_bytes, 0, "the next warp can reuse the same 4K input pair");
    assert_eq!(repeated.reused_input_bytes, (size_of_val(large_source.data()) + size_of_val(small_map.data())) as u64);
    let source = Image::gray(32, 32, |x, y| ((x + 13 * y) % 67) as f32 / 67.0).with_integer_sampling(true);
    let (output, uploaded) = executor.directional_warp(&source, &source, sampling, None).unwrap();
    assert_eq!(uploaded.input_upload_bytes, size_of_val(source.data()) as u64, "one shared input uploads once");
    let (_, reused) = executor.directional_warp(&output, &output, sampling, None).unwrap();
    assert_eq!(reused.input_upload_bytes, 0);
    let (_, fanout) = executor.directional_warp(&source, &output, WarpSampling { step: [-0.3, 0.7], ..sampling }, None).unwrap();
    assert_eq!(fanout.input_upload_bytes, size_of_val(source.data()) as u64);
    assert_eq!(fanout.reused_input_bytes, size_of_val(output.data()) as u64);
    let (_, sibling) = executor.directional_warp(&source, &output, sampling, None).unwrap();
    assert_eq!(sibling.input_upload_bytes, 0);
    assert_eq!(sibling.reused_input_bytes, fanout.input_upload_bytes + fanout.reused_input_bytes);
    assert!(executor.directional_warp(&source, &source, WarpSampling { destination: OutputFormat::F16, ..sampling }, None).is_none());
    let hdr = Image::gray(32, 32, |_, _| 1.25);
    assert!(executor.directional_warp(&source, &hdr, sampling, None).is_none());
    let tiny = Image::gray(32, 32, |_, _| f32::from_bits(1));
    assert!(executor.directional_warp(&source, &tiny, sampling, None).is_none());
    assert!(executor.directional_warp(&source, &source, sampling, Some(&AtomicBool::new(true))).is_none());
}

// Generated channel patterns are original to this test. The ignored replay requires a
// real GPU compute submission and fails on a missing adapter
#[test]
#[cfg_attr(not(feature = "compute-adapter-tests"), ignore = "requires compute dispatch on a physical or software adapter")]
fn normalized_filters_match_every_stored_channel_and_recover_after_device_loss() {
    let executor = NativeFilters { force: true, ..Default::default() };
    let mut input = Image::generate(64, 32, Kind::Color, |x, y| {
        std::array::from_fn(|c| (((x * 131 + y * 719 + (c as u32 * 37)).wrapping_mul(2_654_435_761)) >> 16) as f32 / 65535.0)
    })
    .with_integer_sampling(true);
    let vars = BTreeMap::from([("$tiling".into(), materialcraft_core::Value::Int(1))]);
    let cancel = AtomicBool::new(false);

    for (name, format, intensity, angle) in
        [("blur", OutputFormat::U16, 31.75, 0.0), ("directional_blur", OutputFormat::U8, 24.25, 0.25), ("blur", OutputFormat::U8, 27.25, 0.0)]
    {
        let def = find(name).unwrap();
        let params = resolve_params(
            def,
            &BTreeMap::from([("intensity".into(), materialcraft_core::Value::Float(intensity)), ("angle".into(), materialcraft_core::Value::Float(angle))]),
        );
        let images = [Some(input.clone())];
        let ctx = CookContext {
            w: input.width(),
            h: input.height(),
            seed: 72,
            tile: true,
            inputs: &images,
            input_formats: &[OutputFormat::U16],
            params: &params,
            vars: &vars,
            resource: &|_| None,
            format,
        };
        let expected = output_precision::apply((def.cook)(&ctx).unwrap().remove(0), format);
        let mut dispatches = 0;
        let mut dispatch = |image: &Image, axes: &[BlurAxis], format| {
            let (result, adapter) = executor.execute(image, axes, format, Some(&cancel)).expect("GPU dispatch and readback required");
            println!("{name} {format:?} on {}", adapter.adapter);
            dispatches += 1;
            Ok(Some(result))
        };
        let result = if name == "blur" {
            materialcraft_nodes::atomic::blur_with(&ctx, &mut dispatch)
        } else {
            materialcraft_nodes::atomic::directional_blur_with(&ctx, &mut dispatch)
        }
        .unwrap()
        .remove(0);

        assert_eq!(dispatches, 1);
        assert!(result.integer_sampling());
        assert_eq!(result.data(), expected.data());
        input = if format == OutputFormat::U8 { result.to_gray().with_integer_sampling(true) } else { result };
    }

    let passes = [BlurAxis { reach: 7.75, horizontal: true, tile: true }];
    assert!(executor.execute(&input, &passes, OutputFormat::F16, None).is_none());
    let (resident, _) = executor.execute(&input, &passes, OutputFormat::U16, None).unwrap();
    let hdr = Image::filled(input.width(), input.height(), input.kind(), [2.0; 4]).with_integer_sampling(true);
    assert!(executor.execute(&hdr, &passes, OutputFormat::U16, None).is_none());
    let (_, reused) = executor.execute(&resident, &passes, OutputFormat::U16, None).unwrap();
    assert_eq!(reused.input_upload_bytes, 0, "a declined job must leave the previous device output available");
    cancel.store(true, Ordering::Relaxed);
    assert!(executor.execute(&input, &passes, OutputFormat::U16, Some(&cancel)).is_none());

    {
        let mut slot = executor.device.lock().unwrap();
        let (device, _) = slot.acquire(true, false).unwrap();
        let cancelled_job = device.submit(&input, &passes, 65535, || false).unwrap();
        assert!(cancelled_job.finish(&device.opened, input.width(), input.height(), input.kind(), || true).is_none());

        let submission = device.submit(&input, &passes, 65535, || false).unwrap();
        device.opened.device.destroy();
        device.opened.health.probe(&device.opened.device);
        assert!(submission.finish(&device.opened, input.width(), input.height(), input.kind(), || false).is_none());
    }

    // The first cook observing loss declines, and the next opens a fresh device
    assert!(executor.execute(&input, &passes, OutputFormat::U16, None).is_none());
    let (recovered, _) = executor.execute(&input, &passes, OutputFormat::U16, None).unwrap();
    assert_eq!(recovered.data(), resident.data());

    {
        let mut slot = executor.device.lock().unwrap();
        let (device, _) = slot.acquire(true, false).unwrap();
        device.opened.health.mark(craft_gpu_device::Fault::Error(craft_gpu_device::OUT_OF_MEMORY.into()));
    }
    assert!(executor.execute(&input, &passes, OutputFormat::U16, None).is_none());
    let (retried, _) = executor.execute(&input, &passes, OutputFormat::U16, None).unwrap();
    assert_eq!(retried.data(), resident.data());
}

/// Pause at each ownership boundary when an external WDDM recorder is attached.
#[test]
#[ignore = "physical compute cancellation and memory replay"]
fn repeated_post_submission_cancellation_recovers_the_same_pixels() {
    use std::io::{self, Write};
    use std::time::Instant;
    let recording = std::env::var_os("MC_FILTER_MEMORY_CHECKPOINTS").is_some();
    let checkpoint = |stage: &str| {
        if recording {
            println!("gpu-checkpoint {stage}");
            io::stdout().flush().unwrap();
            assert!(io::stdin().read_line(&mut String::new()).unwrap() > 0, "memory recorder disconnected at {stage}");
        }
    };
    let executor = NativeFilters { force: true, ..Default::default() };
    let input = Image::gray(1024, 1024, |x, y| f32::from(((x * 73) ^ (y * 251)) as u16) / 65535.0).with_integer_sampling(true);
    let passes = [BlurAxis { reach: 7.75, horizontal: true, tile: true }];
    checkpoint("before-open");
    let (reference, initial) = executor.execute(&input, &passes, OutputFormat::U16, None).expect("GPU completion required");
    println!("gpu-cancel-adapter {}", initial.adapter);
    checkpoint("warm");
    {
        let mut slot = executor.device.lock().unwrap();
        let (device, _) = slot.acquire(true, false).unwrap();
        for attempt in 1..=8 {
            let start = Instant::now();
            let job = device.submit(&input, &passes, 65535, || false).unwrap();
            assert!(job.dispatches > 0);
            if attempt == 1 {
                checkpoint("submitted");
            }
            assert!(device.finish(job, start, &input, || true).is_none());
            if attempt == 1 {
                checkpoint("drained-one");
            }
        }
    }
    checkpoint("drained-eight");
    let (retry, completed) = executor.execute(&input, &passes, OutputFormat::U16, None).unwrap();
    assert_eq!(completed.adapter, initial.adapter);
    assert!(completed.dispatches > 0 && retry.data() == reference.data());
    checkpoint("recovered");
    drop(executor);
    checkpoint("closed");
}

#[test]
#[ignore = "requires a compute adapter for a resource-limited device"]
fn oversized_dispatch_declines_before_allocation_and_the_device_accepts_the_next_job() {
    use craft_gpu_device::{Preference, Request, open};

    let limits = wgpu::Limits { max_storage_buffer_binding_size: 1 << 18, ..Default::default() };
    let request = Request { limits: Some(limits), ..Default::default() };
    let opened = open(&super::blur_device::filter_instance().unwrap(), None, &Preference::Auto, &request).unwrap();
    let mut device = BlurDevice::from_opened(opened, true).unwrap();
    let axis = [BlurAxis { reach: 7.25, horizontal: false, tile: false }];
    let image = |side| Image::gray(side, side, |x, y| (x ^ y) as f32 / side as f32).with_integer_sampling(true);
    assert!(device.filter(&image(256), &axis, 65535, || false).is_none());
    assert!(device.filter(&image(32), &axis, 65535, || false).is_some());
    let sampling = WarpSampling { step: [-0.7, 0.3], tiling: [true, false], destination: OutputFormat::U16 };
    let map = image(32);
    let warp = [GrayFilter::DirectionalWarp { source: 0, map: 1, sampling }];
    assert!(device.filters(&[&image(512), &map], &warp, &map, &|| false).is_none());
    assert!(device.filters(&[&map, &map], &warp, &map, &|| false).is_some());
}

#[test]
#[ignore = "requires an admitted compute adapter"]
fn eligible_sibling_blurs_both_use_the_warm_device() {
    let (tx, busy) = std::sync::mpsc::channel();
    let executor = NativeFilters { force: true, contention: Some(tx), ..Default::default() };
    let side = WARM_PIXELS.isqrt() as u32;
    let input = Image::gray(side, side, |x, y| ((x ^ y) % 256) as f32 / 255.0).with_integer_sampling(true);
    let token = AtomicBool::new(false);
    let filter = |reach| executor.execute(&input, &[BlurAxis { reach, horizontal: true, tile: true }], OutputFormat::U16, Some(&token)).unwrap();
    let expected = [filter(7.5).0, filter(12.5).0];
    let (first, second) = std::thread::scope(|scope| {
        let (entered, locked) = std::sync::mpsc::channel();
        let executor = &executor;
        let token = &token;
        let input = &input;
        let first = scope.spawn(move || {
            executor
                .run(WARM_PIXELS, WARM_PIXELS, false, Some(token), |device, cancelled| {
                    entered.send(()).unwrap();
                    busy.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
                    device.filter(input, &[BlurAxis { reach: 7.5, horizontal: true, tile: true }], 65535, cancelled)
                })
                .unwrap()
        });
        locked.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        let second = scope.spawn(|| filter(12.5));
        (first.join().unwrap(), second.join().unwrap())
    });
    assert!(first.1.dispatches > 0 && second.1.dispatches > 0);
    assert_eq!([first.0.data(), second.0.data()], [expected[0].data(), expected[1].data()]);
}
