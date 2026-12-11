use materialcraft_core::{FunctionGraph, GraphPort, Package};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// Resolve each distinct source body once for this document edit.
pub fn resolve_instances(function: &mut FunctionGraph, local: &Package, sources: &BTreeMap<String, Arc<Package>>) {
    InstanceResolver::new(local, sources).resolve(function);
}

type Key = (usize, usize);
type Resolved = (Arc<FunctionGraph>, u32);
type Bodies = BTreeMap<Key, Resolved>;
type CyclicBodies = BTreeMap<(Key, Vec<Key>), Resolved>;

/// Share resolved bodies across all editable function canvases in one immutable source snapshot.
pub struct InstanceResolver<'a> {
    local: &'a Package,
    sources: &'a BTreeMap<String, Arc<Package>>,
    bodies: Bodies,
    cyclic: CyclicBodies,
}

impl<'a> InstanceResolver<'a> {
    pub fn new(local: &'a Package, sources: &'a BTreeMap<String, Arc<Package>>) -> Self {
        Self { local, sources, bodies: BTreeMap::new(), cyclic: BTreeMap::new() }
    }

    pub fn resolve(&mut self, function: &mut FunctionGraph) {
        resolve(function, self.local, self.sources, &mut BTreeSet::new(), &mut self.bodies, &mut self.cyclic);
    }
}

fn resolve(
    function: &mut FunctionGraph,
    local: &Package,
    sources: &BTreeMap<String, Arc<Package>>,
    active: &mut BTreeSet<Key>,
    bodies: &mut Bodies,
    cyclic: &mut CyclicBodies,
) -> bool {
    let mut has_cycle = false;
    for node in &mut function.nodes {
        let Some(instance) = &mut node.instance else {
            node.source = None;
            continue;
        };

        let source = if instance.package.is_empty() { Some(local) } else { sources.get(&instance.package).map(AsRef::as_ref) };
        let resolved = (|| {
            let source = source.ok_or_else(|| format!("Missing source file for `{}`", instance.graph))?;
            let (index, graph) = source.graph_by_name(&instance.graph).ok_or_else(|| format!("Missing Function Graph `{}`", instance.graph))?;
            instance.label = graph.display_name().into();
            let body = graph.function.as_ref().ok_or("Only Function Graphs can be used in a function")?;
            let key = (std::ptr::from_ref(source) as usize, index);
            if active.contains(&key) {
                has_cycle = true;
                return Err("Function Graph dependency cycle".into());
            }

            if graph.exposed.iter().map(|parameter| &parameter.id).collect::<std::collections::BTreeSet<_>>().len() != graph.exposed.len() {
                return Err("Function inputs must have unique identifiers".into());
            }

            let previous: BTreeMap<_, _> = instance.inputs.iter().zip(&node.inputs).map(|(port, value)| (port.identifier.clone(), *value)).collect();
            instance.defaults = graph
                .exposed
                .iter()
                .map(|parameter| {
                    // An open socket reads its typed zero. Keep the authored value on the source for editing and saving.
                    let value = match materialcraft_core::ValueType::of(&parameter.default) {
                        Some(kind) if parameter.connectable => kind.default_value(),
                        _ => graph.input_value(&parameter.id).unwrap_or(&parameter.default).clone(),
                    };
                    (parameter.id.clone(), value)
                })
                .collect();
            instance.inputs = graph
                .exposed
                .iter()
                .map(|parameter| GraphPort { identifier: parameter.id.clone(), type_code: super::value_type::type_code(&parameter.default) })
                .collect();
            let declared_sources: std::collections::BTreeSet<_> =
                instance.inputs.iter().filter_map(|port| previous.get(&port.identifier).copied().flatten()).collect();
            let mut conflicting_input = false;

            // Keep connected removed inputs visible so saving never discards a wire
            for (name, value) in &previous {
                if value.is_some() && !instance.inputs.iter().any(|port| port.identifier == *name) {
                    instance.inputs.push(GraphPort { identifier: name.clone(), type_code: 0 });

                    // A legacy connector may repeat a declared wire without supplying another argument
                    conflicting_input |= value.is_some_and(|source| !declared_sources.contains(&source));
                }
            }

            node.inputs = instance.inputs.iter().map(|port| previous.get(&port.identifier).copied().flatten()).collect();

            let (body, type_code) = if let Some(resolved) = bodies.get(&key) {
                resolved.clone()
            } else if let Some(resolved) = (!cyclic.is_empty()).then(|| cyclic.get(&(key, active.iter().copied().collect()))).flatten() {
                has_cycle = true;
                resolved.clone()
            } else {
                let mut body = body.clone();
                active.insert(key);
                let nested_cycle = super::with_call_stack(|| resolve(&mut body, source, sources, active, bodies, cyclic));
                has_cycle |= nested_cycle;
                active.remove(&key);
                let output = super::output_node(&body).ok_or_else(|| format!("{}: no output node defined", instance.graph))?;
                let types = super::node_types(&body)?;
                let type_code = types.get(&output.id).copied().unwrap_or(256);
                let resolved = (Arc::new(body), type_code);
                // A partial body depends on which caller is currently on the stack
                if !nested_cycle {
                    bodies.insert(key, resolved.clone());
                } else {
                    cyclic.insert((key, active.iter().copied().collect()), resolved.clone());
                }
                resolved
            };
            instance.outputs = vec![GraphPort { identifier: "output".into(), type_code }];
            node.type_code = type_code;
            if conflicting_input {
                return Err(format!("{}: a connected input no longer exists in the source", instance.graph));
            }

            Ok(body)
        })();
        node.source = Some(resolved);
    }
    has_cycle
}
