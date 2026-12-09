use super::{EvaluationContext, EvaluationState};
use crate::{CookContext, CookResult};
use craft_texture::{Image, Kind, Limits};
use materialcraft_core::Value;
use rayon::prelude::*;

fn pixel(value: Value, gray: bool) -> Result<[f32; 4], String> {
    let values = super::value_type::floats(&value)?;

    let color = if gray {
        let intensity = if super::value_type::dimensions(&value) == 4 {
            // RGBA results on a grayscale processor use equal RGB weights
            // Preserve the fused accumulation order at floating-point outputs
            values[2].mul_add(1.0 / 3.0, values[0].mul_add(1.0 / 3.0, values[1] * (1.0 / 3.0)))
        } else {
            values[0]
        };

        [intensity, 0.0, 0.0, 0.0]
    } else {
        match super::value_type::dimensions(&value) {
            1 => [values[0], values[0], values[0], 1.0],
            2 => [values[0], values[1], 0.0, 1.0],
            3 => [values[0], values[1], values[2], 1.0],
            _ => values,
        }
    };
    // Texture storage has a defined NaN bit pattern even when the host operation's payload varies.
    Ok(color.map(|v| if v.is_nan() { f32::from_bits(0x7fff_ffff) } else { v }))
}

// Only these pure instructions can reuse a pixel across a row or column. Calls, random
// streams, sampling, control flow and assignments keep per-pixel execution
fn varying_axes(program: &super::Program) -> [bool; 2] {
    let mut masks = Vec::with_capacity(program.instructions.len());
    for op in &program.instructions {
        let mask = match (op.definition.id, &op.value, op.inputs.as_slice()) {
            (_, _, _) if op.call.is_some() => return [true; 2],
            ("get_float2", Some(Value::Text(name)), []) if name == "$pos" => 3,
            (id, Some(Value::Text(name)), []) if id.starts_with("get_") && !name.starts_with('$') => 0,
            (id, _, []) if id.starts_with("const_") => 0,
            ("swizzle1", Some(Value::Int(axis @ (0 | 1))), [input])
                if program
                    .instructions
                    .get(*input)
                    .is_some_and(|source| source.definition.id == "get_float2" && matches!(&source.value, Some(Value::Text(name)) if name == "$pos")) =>
            {
                1 << axis
            }
            ("add" | "sub" | "mul" | "div" | "mulscalar" | "neg" | "abs" | "min" | "max" | "swizzle1" | "vector2" | "vector3" | "vector4", _, inputs) => {
                inputs.iter().fold(0, |mask, index| mask | masks.get(*index).copied().unwrap_or(3))
            }
            _ => return [true; 2],
        };
        masks.push(mask);
    }
    let mask = masks.get(program.output).copied().unwrap_or(3);
    [mask & 1 != 0, mask & 2 != 0]
}

pub(crate) fn pixel_processor(context: &CookContext) -> CookResult {
    pixel_processor_with_dependencies(context).map(|(image, _)| vec![image])
}

/// Cook the image and report published inputs read by the compiled pixel function.
pub fn pixel_processor_with_dependencies(context: &CookContext) -> Result<(Image, bool), String> {
    let graph = context.function("function").ok_or("missing pixel function")?;
    let gray = !context.b("color_mode");
    let kind = if gray { Kind::Gray } else { Kind::Color };

    let (width, height) = craft_texture::clamp_size(context.w, context.h);
    let frame = EvaluationContext {
        image_formats: context.input_formats,
        scope: super::FunctionScope::PixelProcessor,
        position: [0.0; 2],
        size: [width as f32, height as f32],
        images: context.inputs,
        tile: context.tile,
        variables: context.vars.graph_values(),
    };
    let program = super::compile::compile_program(graph, context.seed, context.vars.literal_inputs(), Some(&frame))?;
    let channels = kind.channels();
    let mut data = vec![0.0; width as usize * height as usize * channels];
    let [varies_x, varies_y] = varying_axes(&program);
    let row_len = width as usize * channels;
    let evaluate_row = |state: &mut EvaluationState, (y, row): (usize, &mut [f32])| -> Result<(), String> {
        let v = (y as f32 + 0.5) / height as f32;
        let evaluate = |x: usize, state: &mut EvaluationState| {
            let evaluation = EvaluationContext { position: [(x as f32 + 0.5) / width as f32, v], ..frame };
            pixel(program.evaluate_pixel(&evaluation, state)?, gray)
        };
        if varies_x {
            for (x, target) in row.chunks_exact_mut(channels).enumerate() {
                target.copy_from_slice(&evaluate(x, state)?[..channels]);
            }
        } else {
            let result = evaluate(0, state)?;
            for target in row.chunks_exact_mut(channels) {
                target.copy_from_slice(&result[..channels]);
            }
        }
        Ok(())
    };
    if varies_y {
        data.par_chunks_mut(row_len).enumerate().try_for_each_init(EvaluationState::default, evaluate_row)?;
    } else {
        let (first, rest) = data.split_at_mut(row_len);
        evaluate_row(&mut EvaluationState::default(), (0, first))?;
        rest.par_chunks_mut(row_len).for_each(|row| row.copy_from_slice(first));
    }
    let image = Image::from_data(width, height, kind, data, &Limits::default()).map_err(|e| e.to_string())?;
    Ok((image, program.reads_graph_parameter(frame.variables)))
}

#[cfg(test)]
#[path = "processor.test.rs"]
mod axis_tests;
