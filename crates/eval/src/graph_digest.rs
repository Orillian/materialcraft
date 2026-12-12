use materialcraft_core::{Graph, Node};
use std::hash::{Hash, Hasher};

/// Content used by a linked cook. Exhaustive patterns make a new model field a deliberate
/// cache decision. Nested parameter data keeps its own semantics, including gradient positions.
pub(crate) fn hash(graph: &Graph, hasher: &mut impl Hasher) {
    let mut bytes = Vec::new();
    if write_graph_cook_content(graph, &mut bytes).is_err() {
        // Preserve the full model key for a representation we cannot project.
        serde_json::to_string(graph).unwrap_or_default().hash(hasher);
    } else {
        bytes.hash(hasher);
    }
}

/// Write the graph fields used by a cook to a content key, excluding editor layout.
pub fn write_graph_cook_content(graph: &Graph, bytes: &mut impl std::io::Write) -> serde_json::Result<()> {
    let materialcraft_core::GraphData {
        name,
        folder,
        function,
        function_type,
        nodes,
        connections,
        size,
        absolute_output_size,
        relative_output_size,
        output_size_function,
        format,
        seed,
        seed_mode,
        seed_function,
        pixel_ratio,
        pixel_ratio_mode,
        tiling,
        tiling_mode,
        physical_size,
        exposed,
        inputs,
        presets,
        input_images,
        input_images_linear,
        input_images_from_file,
        attributes,
        frames: _,
        comments: _,
        pins: _,
        next_id: _,
    } = &**graph;
    serde_json::to_writer(
        &mut *bytes,
        &(
            (name, folder, function, function_type, connections),
            (size, absolute_output_size, relative_output_size, output_size_function, format),
            (seed, seed_mode, seed_function, pixel_ratio, pixel_ratio_mode, tiling, tiling_mode, physical_size),
            (exposed, inputs, presets, input_images, input_images_linear, input_images_from_file, attributes),
        ),
    )?;
    for node in nodes {
        let Node { id, def, instance, label, pos: _, params, bindings, functions, input_values, base, disabled } = node;
        let defaults = instance.as_ref().map(|instance| &instance.defaults);
        serde_json::to_writer(&mut *bytes, &(id, def, instance, defaults, label, params, bindings, functions, input_values, base, disabled))?;
    }
    Ok(())
}
