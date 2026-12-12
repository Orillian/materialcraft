use crate::{Cache, identifier};
use craft_texture::Image;
#[cfg(test)]
use materialcraft_core::Package;
use materialcraft_core::{Node, Value};
use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Mutex;

const MAX_INPUT_FINGERPRINTS: usize = 128;

pub(crate) fn image_key(image: &Image, cache: &Mutex<Cache>) -> u64 {
    let (buffer, _, can_expand) = crate::expandable_plane::allocation(image);
    let buffer_id = buffer.as_ptr().cast::<()>() as usize;
    let shape = (image.width(), image.height(), image.channels());
    let history = cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let generation = history.generation;
    if let Some(key) = history.input_hashes.get(&buffer_id).and_then(|saved| (saved.shape == shape && saved.buffer.ptr_eq(&buffer)).then_some(saved.key)) {
        return key ^ hash_of(&image.integer_sampling());
    }

    drop(history);
    let mut hasher = DefaultHasher::new();
    let channels = image.channels();
    let samples = image.width() as usize * image.height() as usize * channels;
    (shape, samples).hash(&mut hasher);
    if can_expand {
        for y in 0..image.height() {
            for x in 0..image.width() {
                for value in &image.get(i64::from(x), i64::from(y), false)[..channels] {
                    value.to_bits().hash(&mut hasher);
                }
            }
        }
    } else {
        for value in image.data() {
            value.to_bits().hash(&mut hasher);
        }
    }

    let key = hasher.finish();
    let mut cache = cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if cache.generation != generation || !cache.enabled() {
        return key ^ hash_of(&image.integer_sampling());
    }
    if cache.input_hashes.len() >= MAX_INPUT_FINGERPRINTS {
        cache.input_hashes.retain(|_, saved| saved.buffer.strong_count() > 0);
        if cache.input_hashes.len() >= MAX_INPUT_FINGERPRINTS {
            cache.input_hashes.clear();
        }
    }

    cache.input_hashes.insert(buffer_id, crate::input_fingerprint::InputFingerprint { buffer, shape, key });
    key ^ hash_of(&image.integer_sampling())
}

pub(crate) fn hash_of(value: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
pub(crate) fn graph_tree_hash(package: &Package, graph_index: usize) -> u64 {
    crate::graph_digests::GraphDigests::default().get(package, package, graph_index)
}

pub(crate) fn resource_parameter(node: &Node) -> &'static str {
    if node.def == "text" { "fontdata" } else { "resource" }
}

pub(crate) fn variable_key(node: &Node, parameters: &BTreeMap<String, Value>, variables: &dyn materialcraft_nodes::GraphVariables) -> u64 {
    let mut hasher = DefaultHasher::new();
    let mut names = std::collections::BTreeSet::new();
    let mut pending: Vec<&Value> = parameters.values().collect();
    while let Some(value) = pending.pop() {
        match value {
            // JSON represents all non-finite numbers as null. Their signs change pattern blending.
            Value::Float(v) if !v.is_finite() => v.to_bits().hash(&mut hasher),
            Value::Function(graph) => {
                let mut pending = vec![graph.as_ref()];
                while let Some(graph) = pending.pop() {
                    serde_json::to_string(graph).unwrap_or_default().hash(&mut hasher);
                    for function_node in &graph.nodes {
                        // Resolved call defaults are omitted from graph serialization
                        if let Some(instance) = &function_node.instance {
                            serde_json::to_string(&instance.defaults).unwrap_or_default().hash(&mut hasher);
                        }

                        match &function_node.source {
                            Some(Ok(source)) => pending.push(source.as_ref()),
                            Some(Err(error)) => error.hash(&mut hasher),
                            None => {}
                        }
                        if let Some(Value::Text(name)) = &function_node.value {
                            if function_node.op.starts_with("get_") {
                                names.insert(name.strip_prefix('%').unwrap_or(name));
                            } else if function_node.op == "isdefined" {
                                names.insert(name.as_str());
                            }
                        }
                    }
                }
            }
            Value::PatternGraph(graph) => {
                pending.extend(graph.nodes.iter().flat_map(|node| node.parameters.values()));
            }
            _ => {}
        }
    }

    let input_identifier = identifier(node);
    if node.def == "input_value" {
        names.insert(&input_identifier);
    }

    for name in names {
        name.hash(&mut hasher);
        variables.get(name).map(|value| serde_json::to_string(value).unwrap_or_default()).hash(&mut hasher);
        variables.literal_inputs().iter().any(|input| input == name).hash(&mut hasher);
        if node.def == "fx_map" {
            variables.assigned_integers().iter().any(|input| input == name).hash(&mut hasher);
        }
    }

    hasher.finish()
}
