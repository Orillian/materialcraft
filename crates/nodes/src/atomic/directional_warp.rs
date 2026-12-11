use super::ATOMIC;
use super::input_resize::sampled_input;
use crate::{CookContext, CookResult, NodeDefinition, node};
use craft_texture::Image;
use materialcraft_core::OutputFormat;

/// The destination grid is the size of the intensity map. The source can have a larger grid.
#[derive(Clone, Copy)]
pub struct WarpSampling {
    pub step: [f32; 2],
    pub tiling: [bool; 2],
    pub destination: OutputFormat,
}

impl WarpSampling {
    pub fn new(width: u32, height: u32, intensity: f32, angle: f32, tiling: [bool; 2], destination: OutputFormat) -> Self {
        let radians = angle * std::f32::consts::TAU;
        // The quarter turn rounds in radians before evaluating the sine
        let component = |phase: f32| crate::function::truncate_float(f64::from(phase).sin());
        let direction = if radians == 0.0 { [1.0, 0.0] } else { [component(radians + std::f32::consts::FRAC_PI_2), component(radians)] };
        const BASE_RESOLUTION: f32 = 256.0;
        let strength = intensity / BASE_RESOLUTION;
        let (width, height) = (width as f32, height as f32);
        let shorter = width.min(height);
        let step = [direction[0] * strength * (shorter / width), direction[1] * strength * (shorter / height)];
        Self { step, tiling, destination }
    }
}

pub type WarpDispatch<'a> = dyn FnMut(&Image, &Image, WarpSampling) -> Result<Option<Image>, String> + 'a;

pub(super) fn definition() -> NodeDefinition {
    node("directional_warp", "Directional warp", ATOMIC)
        .desc("Offsets the input along a direction, by an intensity map.")
        .atomic()
        .any_in("input", "Input")
        .gray_in("intensity_input", "Intensity input")
        .float("intensity", "Intensity", 10.0, 0.0, 64.0)
        .angle("angle", "Warp angle", 0.0)
        .any_out()
        .cook(directional_warp)
}

fn directional_warp(context: &CookContext) -> CookResult {
    directional_warp_with(context, &mut |_, _, _| Ok(None))
}

pub fn directional_warp_with(context: &CookContext, dispatch: &mut WarpDispatch<'_>) -> CookResult {
    let target = [context.w, context.h].map(|side| side.clamp(1, craft_texture::MAX_SIDE));
    let tiling = context.tiling_axes();
    let (image, format) = sampled_input(context, 0);
    let (map, map_format) = sampled_input(context, 1);
    let map = map.to_gray();
    let same_size = [map.width(), map.height()] == target;
    let [width, height] = target.map(|side| side as f32);
    let sampling = WarpSampling::new(target[0], target[1], context.f("intensity"), context.f("angle"), tiling, context.format);
    let step = sampling.step;
    if same_size && let Some(output) = dispatch(&image, &map, sampling)? {
        return Ok(vec![output]);
    }
    let source_uv = |x, y| {
        let (u, v) = ((x as f32 + 0.5) / width, (y as f32 + 0.5) / height);
        let amount =
            if same_size { map.get_gray(i64::from(x), i64::from(y), false) } else { crate::texture_sampler::sample(&map, [u, v], tiling, map_format, None)[0] };
        [step[0].mul_add(amount, u), step[1].mul_add(amount, v)]
    };
    if let Some(source) = crate::texture_sampler::NormalizedGray::new(&image, [context.w, context.h]) {
        return Ok(vec![Image::gray(context.w, context.h, |x, y| source.sample(source_uv(x, y), tiling))]);
    }
    Ok(vec![Image::generate(context.w, context.h, image.kind(), |x, y| crate::texture_sampler::sample(&image, source_uv(x, y), tiling, format, None))])
}
