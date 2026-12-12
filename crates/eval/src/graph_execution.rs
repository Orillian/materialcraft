use crate::{Cache, Cooked, Options, now_ms};
use crate::{node_execution::cook_node, prepared_graph::PreparedGraph};
use craft_texture::Image;
use materialcraft_core::{Graph, Node, Package, Value};
use std::{
    collections::BTreeMap,
    sync::{Mutex, atomic::Ordering},
};

/// Resolve a document graph's output dimensions without allocating or cooking its textures.
pub fn graph_output_size(graph: &materialcraft_core::Graph, environment: materialcraft_core::EvaluationEnvironment) -> Result<[u32; 2], String> {
    if graph.output_size_function.is_none() {
        return Ok(graph.size_px());
    }
    let mut options = Options::new(&|_| None);
    options.environment = environment;
    let mut base = crate::ResolvedBaseParameters::graph(graph, &options);
    base.evaluate_graph_size(graph, &options, &graph_variables(graph, &options))?;
    Ok(base.size)
}

pub(crate) async fn cook_graph<'a>(
    package: &'a Package,
    graph_index: usize,
    options: &Options<'a>,
    cache: &Mutex<Cache>,
    calls: &crate::graph_calls::GraphCalls<'a>,
) -> Cooked {
    #[cfg(test)]
    if options.max_size == Some(1) {
        calls.properties.frames.fetch_add(1, Ordering::Relaxed);
    }
    let started_ms = now_ms();
    let mut cooked = Cooked::default();
    let Some(graph) = package.graphs.get(graph_index) else { return cooked };

    let (generation, cache_enabled) = {
        let mut history = cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let generation = *calls.history_generation.get_or_init(|| {
            history.refresh_storage();
            history.generation
        });
        (generation, history.enabled() && generation == history.generation)
    };
    let variables = graph_variables(graph, options);

    let mut prepared = PreparedGraph::new(package, graph, options, &variables);
    let mut device_graph = None;
    if let Some(roots) = &options.only
        && let Some(properties) = crate::switch_plan::properties(package, graph_index, options, calls).await
    {
        crate::switch_plan::apply(&mut prepared, &properties);
        if !prepared.inactive.is_empty() {
            let needed = prepared.required_nodes(roots);
            prepared.order.retain(|id| needed.contains(id));
        }
        device_graph = crate::gray_filter_graph::GrayFilterGraph::new(&prepared, &properties, options);
    }
    let mut sampling = crate::PreviewSampling::default();
    sampling.context = (prepared.parent_base.size, prepared.parent_base.seed, options.max_size);
    sampling.caller_format = options.parent_base.map(|base| base.format);
    let previous = options.previous_sampling.filter(|p| p.context == sampling.context);
    // Keep finished nodes in this traversal until all later consumers have checked history
    #[cfg(not(target_arch = "wasm32"))]
    let workers = if calls.sliced() { 1 } else { crate::branch_schedule::workers(&prepared, options) };
    #[cfg(target_arch = "wasm32")]
    let workers = 1;
    let reuse = crate::cook_reuse::CookReuse::new(cache_enabled, workers > 1, generation);
    if workers > 1 {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let input_cache = Mutex::new(BTreeMap::new());
            let digests = &calls.digests;
            let properties = &calls.properties;
            let execute = |id, parents: &Cooked| {
                let node = prepared.index.node(id)?;
                let input = input_image(graph, node, options, &mut input_cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner)).cloned();
                let mut partial_sampling = crate::PreviewSampling::default();
                partial_sampling.caller_format = options.parent_base.map(|base| base.format);
                let calls = crate::graph_calls::GraphCalls::for_graph(graph, &options.graph_stack, digests.clone(), properties.clone());
                let _ = calls.history_generation.set(generation);
                let result = calls.finish(
                    cook_node(
                        package,
                        graph_index,
                        &calls,
                        &prepared,
                        node,
                        parents,
                        &reuse,
                        &variables,
                        options,
                        input.as_ref(),
                        cache,
                        previous,
                        &mut partial_sampling,
                    ),
                    cache,
                )?;
                Some((result, partial_sampling))
            };
            cooked = crate::branch_schedule::run(&prepared, options, workers, execute, &mut sampling);
        }
    } else {
        if device_graph.is_some() {
            prepared.order.sort_by_key(|&id| prepared.index.node(id).is_none_or(|n| n.def != "input_grayscale"));
        } else if let Some(focus) = options.observer.and_then(|observer| observer.focus) {
            let wanted = prepared.required_nodes(&[focus]);
            prepared.order.sort_by_key(|id| !wanted.contains(id));
        }
        let mut previews = BTreeMap::new();
        for &id in &prepared.order {
            calls.checkpoint().await;
            if options.cancel.is_some_and(|cancel| cancel.load(Ordering::Relaxed)) {
                cooked.cancelled = true;
                break;
            }
            let Some(node) = prepared.index.node(id) else { continue };
            if node.def != "input_grayscale"
                && let Some((output, result)) = device_graph.take().and_then(|group| group.run(&cooked, options, cache, generation))
            {
                if options.cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                    cooked.cancelled = true;
                } else {
                    cooked.nodes.insert(output, result);
                }
                break;
            }
            let input = input_image(graph, node, options, &mut previews);
            let result =
                cook_node(package, graph_index, calls, &prepared, node, &cooked, &reuse, &variables, options, input, cache, previous, &mut sampling).await;
            if options.cancel.is_some_and(|cancel| cancel.load(Ordering::Relaxed)) {
                cooked.cancelled = true;
                break;
            }
            if let Some(observer) = options.observer {
                (observer.finished)(id, &result);
            }
            cooked.nodes.insert(id, result);
        }
    }

    if cache_enabled {
        let mut cache = cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if cache.generation == generation {
            for id in &prepared.order {
                if let Some(result) = cooked.nodes.get(id)
                    && !result.cached
                    && result.error.is_none()
                {
                    cache.put(result.key, result.outputs.clone(), result.output_bases.clone());
                }
            }
        }
    }

    if let Some(observer) = options.observer {
        cooked.scheduling_ms =
            cooked.nodes.iter().filter_map(|(id, node)| node.cached.then(|| observer.previous_ms.get(id).map(|ms| (*id, *ms))).flatten()).collect();
    }
    cooked.parent_size = Some(options.parent_base.map_or_else(|| graph.parent_size_px(), |base| base.size));
    cooked.ms = (now_ms() - started_ms) as f32;
    if !sampling.is_empty() && !cooked.cancelled && cooked.nodes.values().all(|result| result.error.is_none()) {
        cooked.preview_sampling = Some(std::sync::Arc::new(sampling));
    }
    cooked
}

fn graph_variables(graph: &materialcraft_core::Graph, options: &Options) -> BTreeMap<String, Value> {
    // Exposed parameter values: the graph's own, then the caller's overrides
    let mut variables: BTreeMap<String, Value> =
        graph.exposed.iter().filter_map(|exposed| graph.input_value(&exposed.id).map(|value| (exposed.id.clone(), value.clone()))).collect();
    for (name, value) in &options.overrides {
        variables.insert(name.clone(), value.clone());
    }
    variables.insert("$time".into(), Value::Float(options.environment.time_seconds));
    variables.insert("$uvtile".into(), Value::Int2(options.environment.uv_tile));
    variables.insert("$normalformat".into(), Value::Int(options.environment.normal_format));
    variables.insert("$physicalsize".into(), Value::Float3(graph.physical_size));
    variables
}

fn input_image<'a>(graph: &Graph, node: &Node, options: &'a Options<'_>, previews: &'a mut BTreeMap<String, Option<Image>>) -> Option<&'a Image> {
    if !node.def.starts_with("input_") {
        return None;
    }

    let identifier = crate::identifier(node);
    if let Some(image) = options.inputs.get(&identifier) {
        return Some(image);
    }

    let resource = graph.input_images.get(&identifier)?;
    let space = if graph.input_images_from_file.contains(&identifier) {
        materialcraft_nodes::BitmapColorSpace::FromFile
    } else if graph.input_images_linear.contains(&identifier) {
        materialcraft_nodes::BitmapColorSpace::Linear
    } else {
        materialcraft_nodes::BitmapColorSpace::Srgb
    };

    // Nodes sharing an input also share its first lookup, including a missing preview
    previews.entry(identifier).or_insert_with(|| options.decode_resource(&space.resource_key(resource))).as_ref()
}
