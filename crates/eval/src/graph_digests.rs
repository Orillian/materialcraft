//! Content fingerprints for nested instances in one immutable cook
use crate::cache_key::{hash_of, resource_parameter};
use materialcraft_core::{Package, Value};
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

type Key = (usize, usize, usize);

#[derive(Default)]
pub(crate) struct GraphDigests {
    subtrees: HashMap<Key, u64>,
    #[cfg(test)]
    pub(crate) bodies_hashed: usize,
    cyclic_roots: HashMap<Key, u64>,
}

impl GraphDigests {
    pub(crate) fn get(&mut self, registry: &Package, source: &Package, root_index: usize) -> u64 {
        let key = |package: &Package, index| (std::ptr::from_ref(registry) as usize, std::ptr::from_ref(package) as usize, index);
        let root = key(source, root_index);
        if let Some(hash) = self.subtrees.get(&root).or_else(|| self.cyclic_roots.get(&root)) {
            return *hash;
        }

        // Complete children before their parents without growing the native call stack
        let mut open: HashMap<Key, (u64, Vec<Key>)> = HashMap::new();
        let mut pending = vec![(source, root_index, false)];
        while let Some((package, index, finish)) = pending.pop() {
            let identity = key(package, index);
            if self.subtrees.contains_key(&identity) {
                continue;
            }

            if finish {
                if let Some((local, children)) = open.remove(&identity) {
                    let children: Vec<_> = children.into_iter().map(|child| self.subtrees.get(&child).copied()).collect();
                    self.subtrees.insert(identity, hash_of(&(local, children)));
                }
            } else if open.contains_key(&identity) || self.cyclic_roots.contains_key(&identity) {
                // Cyclic references have no bottom-up digest. Hash each reachable graph once for this root
                let hash = reachable_hash(registry, source, root_index);
                self.cyclic_roots.insert(root, hash);
                return hash;
            } else {
                #[cfg(test)]
                {
                    self.bodies_hashed += 1;
                }
                let (local, children) = graph_parts(registry, package, index);
                let keys: Vec<_> = children.iter().map(|&(package, index)| key(package, index)).collect();
                open.insert(identity, (local, keys));
                pending.push((package, index, true));
                pending.extend(children.into_iter().rev().map(|(package, index)| (package, index, false)));
            }
        }

        self.subtrees.get(&root).copied().unwrap_or_default()
    }
}

fn reachable_hash(registry: &Package, source: &Package, index: usize) -> u64 {
    let mut hasher = DefaultHasher::new();
    let mut seen = HashSet::new();
    let mut pending = vec![(source, index)];
    while let Some((package, index)) = pending.pop() {
        if seen.insert((std::ptr::from_ref(package) as usize, index)) {
            let (local, children) = graph_parts(registry, package, index);
            local.hash(&mut hasher);
            pending.extend(children);
        }
    }
    hasher.finish()
}

fn graph_parts<'a>(registry: &'a Package, package: &'a Package, index: usize) -> (u64, Vec<(&'a Package, usize)>) {
    let mut hasher = DefaultHasher::new();
    let mut dependencies = Vec::new();
    let Some(graph) = package.graphs.get(index) else { return (hasher.finish(), dependencies) };

    index.hash(&mut hasher);
    crate::graph_digest::hash(graph, &mut hasher);
    for (id, resource_name) in &graph.input_images {
        package.resource(resource_name).map(|resource| resource.bytes.content_hash()).hash(&mut hasher);
        id.hash(&mut hasher);
        graph.input_images_linear.contains(id).hash(&mut hasher);
    }

    for instance in graph.functions().flat_map(|function| &function.nodes).filter_map(|node| node.instance.as_ref()) {
        serde_json::to_string(&instance.defaults).unwrap_or_default().hash(&mut hasher);
        let source = if instance.package.is_empty() { Some(package) } else { registry.dependencies.get(&instance.package).map(AsRef::as_ref) };
        if let Some(source) = source
            && let Some((index, _)) = source.graph_by_name(&instance.graph)
        {
            dependencies.push((source, index));
        }
    }

    for node in &graph.nodes {
        let parameter = resource_parameter(node);
        if node.bindings.contains_key(parameter) || node.functions.contains_key(parameter) {
            // The caller may select another package resource when this instance runs
            for resource in &package.resources {
                resource.name.hash(&mut hasher);
                resource.bytes.content_hash().hash(&mut hasher);
            }
        } else if let Some(Value::Text(name)) = node.params.get(parameter) {
            package.resource(name).map(|resource| resource.bytes.content_hash()).hash(&mut hasher);
        }
        if node.def == "graph_instance"
            && let Some((source, index, _)) = crate::graph_instance::resolve(registry, package, node)
        {
            dependencies.push((source, index));
        }
    }
    (hasher.finish(), dependencies)
}
