mod interface;
mod port_visibility;
mod selection_base;

pub(crate) use interface::{check_value_type, rename_port};
pub(crate) use port_visibility::visibility_depends_on;

use crate::{
    GraphTarget, Result, Session, cmd,
    commands::{CommandSpec, always, bad, strp},
};
use serde_json::{Value, json};
use std::collections::HashSet;

#[derive(serde::Serialize)]
struct PortInfo<'a> {
    #[serde(flatten)]
    node: &'a materialcraft_core::Node,
    visible: bool,
}

pub(crate) fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "graph.baseFunction",
            "Set graph base function",
            [],
            None,
            "{document?, graph?, param: randomseed|outputsize, function: FunctionGraph or null} sets or removes a typed graph driver",
            always,
            base_function
        ),
        cmd!(
            "graph.selection.copyBase",
            "Copy base setting to selection",
            [],
            None,
            "{id, ids, param, document?, graph?} applies one selected node's base value and inheritance to the others, refusing drivers",
            always,
            selection_base::copy
        ),
        cmd!(
            "graph.port.add",
            "Add graph port",
            [],
            None,
            "{def: input_color|input_grayscale|input_value|output, type? for input_value, document?, graph?}",
            always,
            interface::add
        ),
        cmd!("graph.port.remove", "Remove graph port", [], None, "{id, document?, graph?} removes an unwired interface node", always, interface::remove),
        cmd!("graph.primaryInput", "Primary image input", [], None, "{id: node id or null, document?, graph?}", always, interface::primary),
        cmd!("graph.rename", "Rename graph", [], None, "{name, graph?, document?}", always, rename),
        cmd!(
            "graph.icon.import",
            "Import graph icon",
            [],
            None,
            "{document?, graph?, path} imports an image into Resources and assigns it to the graph in one edit",
            always,
            import_icon
        ),
        cmd!("graph.properties", "Inspect graph properties", [], None, "{graph?, document?}", always, |session, parameters| {
            let target = GraphTarget::resolve(session, parameters)?;
            let graph = target.get(session)?;
            let (inputs, outputs) = materialcraft_nodes::graph_interface::graph_ports(graph);
            let visibility = crate::graph_visibility::GraphVisibility::new(graph);
            let ports: Vec<_> =
                graph.nodes.iter().filter(|node| node.is_graph_port()).map(|node| PortInfo { node, visible: visibility.port_visible(node) }).collect();
            let result = graph.function.as_ref().map(|function| {
                let types = materialcraft_nodes::function::node_types(function);
                let code = function.output.and_then(|id| types.as_ref().ok()?.get(&id).copied());
                json!({"node":function.output, "type":code, "declaredType":graph.function_type, "error":types.err()})
            });
            Ok(json!({
                "document": target.document, "graph": target.graph, "identifier": graph.name, "attributes": graph.attributes,
                "package": target.package(session)?.name, "path": graph.sbs_path(), "kind":graph.kind(), "primaryInput": graph.primary_input,
                "metadata":graph.metadata,"allowPublication":graph.function.is_none() && !graph.exclude_from_publication,
                "materialModel":graph.material_model, "icon":graph.icon, "template":graph.template,
                "materialModels": if graph.function.is_some() { Vec::new() } else { material_models() },
                "identityWarnings": identity_warnings(target.package(session)?, graph),
                "inputs":inputs, "outputs":outputs, "result":result, "exposed": graph.exposed, "overrides":graph.inputs, "presets":graph.presets,
                "ports": ports,
                "images":graph.input_images, "linear":graph.input_images_linear, "fromFile":graph.input_images_from_file,
                "parentSize":graph.size, "outputSize":graph.output_size_setting(), "outputFormat":graph.format, "physicalSize":graph.physical_size,
                "pixelSize":graph.pixel_size, "pixelRatio":graph.pixel_ratio, "tiling":graph.tiling, "seed":graph.seed,
                "pixelSizeMode":graph.pixel_size_mode, "pixelRatioMode":graph.pixel_ratio_mode, "tilingMode":graph.tiling_mode, "seedMode":graph.seed_mode,
                "seedFunction":graph.seed_function, "outputSizeFunction":graph.output_size_function
            }))
        }),
        cmd!(
            "graph.attributes",
            "Graph attributes",
            [],
            None,
            "{graph?, document?, label?, category?, description?, author?, authorUrl?, tags?, group?, userData?, hideInLibrary?, icon?: local image name or empty, template?: {enabled?,category?,description?}, metadata?: [{type,key,value,package?}], type?, materialModel? and allowPublication? for material graphs}",
            always,
            attributes
        ),
    ]
}

#[cfg(not(target_arch = "wasm32"))]
fn import_icon(session: &mut Session, params: &Value) -> Result<Value> {
    const COMMAND: &str = "graph.icon.import";
    let target = GraphTarget::resolve(session, params)?;
    let path = strp(params, "path").ok_or_else(|| bad(COMMAND, "Choose an image file"))?;
    let bytes = crate::linked_resource::read_regular(std::path::Path::new(path)).map_err(|error| bad(COMMAND, error.to_string()))?;

    import_graph_icon_bytes(session, target, path, bytes)
}

#[cfg(target_arch = "wasm32")]
fn import_icon(_: &mut Session, _: &Value) -> Result<Value> {
    Err(bad("graph.icon.import", "Choose an image with the browser file picker"))
}

/// A picker or a generated preview supplies the image directly, without a host path.
pub fn import_graph_icon_bytes(session: &mut Session, target: GraphTarget, file: &str, bytes: Vec<u8>) -> Result<Value> {
    use materialcraft_core::{Resource, ResourceBytes};
    use materialcraft_formats::{resource_kind, safe_file_name, valid_named_icon};

    let package = target.package(session)?;
    let graph = package.graph(target.graph)?;
    let file = safe_file_name(file);
    let base = file.rsplit_once('.').map_or(file.as_str(), |(stem, _)| stem);
    let mut image = Resource::new(crate::folder_path::name(base)?, file.as_str(), ResourceBytes::new(bytes));

    if !valid_named_icon(&image) {
        return Err(bad("graph.icon.import", "The image is invalid, unsupported or too large for a graph icon"));
    }

    let kind = resource_kind(&file);
    let existing = package.resources.iter().find(|item| item.bytes == image.bytes && resource_kind(&item.file) == kind).map(|item| item.name.clone());
    if existing.as_deref() == Some(graph.icon.as_str()) {
        return Ok(json!({"icon": graph.icon}));
    }

    let external = external_icon_paths(session, target.document, |name| name == graph.icon);
    target.edit(session, "Import graph icon", |package| {
        let icon = existing.unwrap_or_else(|| {
            // A missing icon on another graph must stay unresolved
            let reserved = package.graphs.iter().filter(|graph| !graph.icon.is_empty()).map(|graph| graph.icon.as_str());
            let name = crate::file_cmds::resource_name_avoiding(package, "Resources", &image.name, reserved);

            image.name.clone_from(&name);
            image.icon_only = true;
            package.resources.push(image);
            name
        });

        set_icon(package, target.graph, icon.clone(), &external)?;

        Ok(json!({"icon": icon}))
    })
}

fn set_icon(package: &mut materialcraft_core::Package, index: usize, icon: String, external: &HashSet<String>) -> Result<()> {
    let graph = package.graph_mut(index)?;
    if graph.icon != icon {
        let previous = std::mem::replace(&mut graph.icon, icon);
        if !previous.is_empty() {
            release_icons(package, HashSet::from([previous]), external);
        }
    }

    Ok(())
}

/// Collect paths before the edit borrows the target package mutably.
pub(crate) fn external_icon_paths(session: &Session, document: u64, detached: impl Fn(&str) -> bool) -> HashSet<String> {
    use materialcraft_core::metadata_resource_path;

    let Some(identity) = session.file_identity(document) else { return HashSet::new() };
    let Ok(owner) = session.package(document) else { return HashSet::new() };
    let candidates = || owner.resources.iter().filter(|asset| asset.icon_only && detached(&asset.name));
    if candidates().next().is_none() {
        return HashSet::new();
    }

    let open = session.open_packages();
    let path = open.iter().find(|entry| entry.0 == document).and_then(|entry| entry.2);
    // Live documents supersede their linked snapshots
    let documents = open.iter().filter(|entry| entry.0 != document).map(|entry| entry.1);
    let sources =
        session.linked_sources.iter().filter(|(file, _)| !open.iter().any(|entry| entry.2 == Some(file.as_str()))).map(|(_, package)| package.as_ref());
    let mut paths = HashSet::new();
    for package in documents.chain(sources) {
        let entries = package.metadata.iter().chain(package.graphs.iter().flat_map(|graph| &graph.metadata));
        let ports = package.graphs.iter().flat_map(|graph| &graph.nodes).filter_map(|node| node.port_metadata.as_ref()).flat_map(|port| &port.entries);
        for entry in entries.chain(ports) {
            if let Some(source) = entry.dependency()
                && (source == identity || Some(source) == path)
                && let Some(resource) = metadata_resource_path(entry)
            {
                paths.insert(resource);
            }
        }
    }

    if paths.is_empty() {
        return HashSet::new();
    }

    candidates().map(|asset| asset.sbs_path()).filter(|path| paths.contains(path.as_str())).collect()
}

/// Check all detached icons against the surviving graphs in one pass.
pub(crate) fn release_icons(package: &mut materialcraft_core::Package, mut detached: HashSet<String>, external: &HashSet<String>) {
    use materialcraft_core::{MetadataEntry, Value as Param, metadata_resource_path};

    if detached.is_empty() || !package.resources.iter().any(|asset| asset.icon_only && detached.contains(&asset.name)) {
        return;
    }

    fn local_path(entry: &MetadataEntry) -> Option<&str> {
        entry.package.is_empty().then(|| metadata_resource_path(entry)).flatten()
    }

    let mut metadata_paths: HashSet<_> = package.metadata.iter().filter_map(local_path).collect();
    for graph in &package.graphs {
        detached.remove(&graph.icon);
        if detached.is_empty() {
            return;
        }

        for image in graph.input_images.values() {
            detached.remove(image);
        }

        let mut keep_text = |value: &Param| {
            if let Param::Text(name) = value {
                detached.remove(name);
            }
        };
        graph.inputs.values().for_each(&mut keep_text);
        graph.exposed.iter().for_each(|input| keep_text(&input.default));
        for preset in &graph.presets {
            preset.values.values().for_each(&mut keep_text);
        }

        metadata_paths.extend(graph.metadata.iter().filter_map(local_path));
        for node in &graph.nodes {
            if let Some(value) = node.params.get("resource") {
                keep_text(value);
            }
            if let Some(port) = &node.port_metadata {
                metadata_paths.extend(port.entries.iter().filter_map(local_path));
            }
        }
    }

    package.resources.retain(|asset| {
        if !asset.icon_only || !detached.contains(&asset.name) {
            return true;
        }

        if metadata_paths.is_empty() && external.is_empty() {
            return false;
        }

        let path = asset.sbs_path();
        metadata_paths.contains(path.as_str()) || external.contains(&path)
    });
}

fn base_function(session: &mut Session, parameters: &Value) -> Result<Value> {
    use materialcraft_core::{BaseParameter, FunctionGraph};
    const COMMAND: &str = "graph.baseFunction";
    let owner = GraphTarget::resolve(session, parameters)?;
    if owner.get(session)?.function.is_some() {
        return Err(bad(COMMAND, "edit the calling material graph"));
    }
    let parameter = match strp(parameters, "param") {
        Some("randomseed") => BaseParameter::RandomSeed,
        Some("outputsize") => BaseParameter::OutputSize,
        _ => return Err(bad(COMMAND, "choose randomseed or outputsize")),
    };
    let value = parameters.get("function").ok_or_else(|| bad(COMMAND, "provide a function or null to remove it"))?;
    let driver = serde_json::from_value::<Option<FunctionGraph>>(value.clone()).map_err(|error| bad(COMMAND, error.to_string()))?;
    if let Some(function) = &driver {
        crate::graph_validation::function(function).map_err(|error| bad(COMMAND, error))?;
        let target = crate::FunctionGraphTarget::GraphBase { parameter };
        crate::function_output::validate_graph_driver(owner.get(session)?, &target, function).map_err(|error| bad(COMMAND, error))?;
    }
    owner.edit(session, "Set graph base function", |package| {
        crate::FunctionGraphTarget::set_graph_base(package.graph_mut(owner.graph)?, parameter, driver)?;
        Ok(Value::Null)
    })
}

fn material_models() -> Vec<Value> {
    use materialcraft_geom::view::{PARAMETERS, Shader};
    Shader::ALL
        .iter()
        .map(|shader| {
            let channels: Vec<_> = PARAMETERS.iter().filter(|p| p.applies_to(*shader)).filter_map(|p| p.usage).collect();
            let values: Vec<_> = PARAMETERS.iter().filter(|p| p.applies_to(*shader)).flat_map(|p| p.graph_scalar_usages()).collect();
            json!({"id":shader.id(), "label":shader.label(), "channels":channels, "valueUsages":values, "height":shader.shows_height()})
        })
        .collect()
}

fn identity_warnings(package: &materialcraft_core::Package, graph: &materialcraft_core::Graph) -> Vec<String> {
    let mut warnings = Vec::new();
    if !graph.material_model.is_empty() && materialcraft_geom::view::Shader::from_id(&graph.material_model).is_none() {
        warnings.push(format!("Unknown graph material model `{}`. Using the 3D view shader.", graph.material_model));
    }
    if !graph.icon.is_empty()
        && let Err(error) = materialcraft_formats::validate_graph_icon(package, &graph.icon)
    {
        warnings.push(error.to_string());
    }
    warnings
}

fn identity(session: &Session, target: GraphTarget, parameters: &Value) -> Result<(String, String, materialcraft_core::GraphTemplate)> {
    const COMMAND: &str = "graph.attributes";
    let graph = target.get(session)?;
    let mut model = graph.material_model.clone();
    if let Some(given) = parameters.get("materialModel") {
        if graph.function.is_some() {
            return Err(bad(COMMAND, "A function graph has no material model"));
        }

        let id = given.as_str().ok_or_else(|| bad(COMMAND, "materialModel must be a shader identifier or empty text"))?;
        if !id.is_empty() && materialcraft_geom::view::Shader::from_id(id).is_none() {
            return Err(bad(COMMAND, format!("Unknown material model `{id}`")));
        }

        model = id.into();
    }

    let mut icon = graph.icon.clone();
    if let Some(given) = parameters.get("icon") {
        icon = given.as_str().ok_or_else(|| bad(COMMAND, "icon must be an image resource name or empty text"))?.into();
        if !icon.is_empty() {
            materialcraft_formats::validate_graph_icon(target.package(session)?, &icon)?;
        }
    }

    let mut template = graph.template.clone();
    if let Some(given) = parameters.get("template") {
        let fields = given.as_object().ok_or_else(|| bad(COMMAND, "template must be an object"))?;
        for (key, value) in fields {
            let text = || value.as_str().filter(|s| crate::package_property_commands::valid_text(s));
            match key.as_str() {
                "enabled" => template.enabled = value.as_bool().ok_or_else(|| bad(COMMAND, "template.enabled must be a boolean"))?,
                "category" => {
                    template.category = text()
                        .filter(|s| !s.chars().any(char::is_control))
                        .ok_or_else(|| bad(COMMAND, "template.category must be a single line"))?
                        .trim()
                        .into()
                }
                "description" => template.description = text().ok_or_else(|| bad(COMMAND, "template.description must be text"))?.into(),
                _ => return Err(bad(COMMAND, format!("Unknown template field `{key}`"))),
            }
        }
    }

    Ok((model, icon, template))
}

fn attributes(session: &mut Session, parameters: &Value) -> Result<Value> {
    let target = GraphTarget::resolve(session, parameters)?;
    let (material_model, icon, template) = identity(session, target, parameters)?;
    let allow = parameters
        .get("allowPublication")
        .map(|value| value.as_bool().ok_or_else(|| bad("graph.attributes", "allowPublication must be a boolean")))
        .transpose()?;
    if allow.is_some() && target.get(session)?.function.is_some() {
        return Err(bad("graph.attributes", "Function graphs cannot be published as materials"));
    }

    let entries = parameters
        .get("metadata")
        .map(|value| {
            serde_json::from_value::<Vec<materialcraft_core::MetadataEntry>>(value.clone())
                .map_err(|_| bad("graph.attributes", "expected metadata entries with type, key and value"))
        })
        .transpose()?;
    let valid = crate::package_property_commands::valid_text;
    if entries
        .iter()
        .flatten()
        .any(|row| !valid(&row.key) || !valid(&row.value) || !valid(&row.package) || (!row.package.is_empty() && row.dependency().is_none()))
    {
        return Err(bad("graph.attributes", "Invalid metadata text or resource reference"));
    }

    let graph_type = match parameters.get("type") {
        Some(value) => {
            let id = value.as_str().ok_or_else(|| bad("graph.attributes", "`type` must be text"))?;
            if !materialcraft_core::GRAPH_TYPES.iter().any(|(known, _)| *known == id) {
                return Err(bad("graph.attributes", format!("unknown graph type `{id}`")));
            }

            // A function graph is saved without a graph type, so the edit would be lost on reopening
            if target.get(session)?.function.is_some() {
                return Err(bad("graph.attributes", "a function graph has no graph type"));
            }

            Some(id.to_string())
        }
        None => None,
    };

    let previous = &target.get(session)?.icon;
    let external = if *previous != icon { external_icon_paths(session, target.document, |name| name == previous) } else { HashSet::new() };

    target.edit(session, "Graph attributes", |package| {
        let graph = package.graph_mut(target.graph)?;
        graph.material_model = material_model;
        graph.template = template;
        if let Some(entries) = entries {
            let graph = &mut **graph;
            crate::linked_files::edit_metadata(&mut graph.dependency_aliases, &graph.metadata, &entries);
            graph.metadata = entries;
        }
        if let Some(allow) = allow {
            graph.exclude_from_publication = !allow;
        }

        let attributes = &mut graph.attributes;
        if let Some(graph_type) = graph_type {
            attributes.graph_type = graph_type;
        }
        if let Some(hidden) = parameters.get("hideInLibrary") {
            attributes.hide_in_library = hidden.as_bool().ok_or_else(|| bad("graph.attributes", "`hideInLibrary` must be true or false"))?;
        }
        for (key, slot) in [
            ("label", &mut attributes.label),
            ("category", &mut attributes.category),
            ("description", &mut attributes.description),
            ("author", &mut attributes.author),
            ("authorUrl", &mut attributes.author_url),
            ("tags", &mut attributes.tags),
            ("group", &mut attributes.group),
            ("userData", &mut attributes.user_data),
        ] {
            if let Some(value) = parameters.get(key) {
                *slot = value.as_str().filter(|text| valid(text)).ok_or_else(|| bad("graph.attributes", format!("`{key}` must be valid text")))?.into();
            }
        }

        set_icon(package, target.graph, icon, &external)?;

        Ok(Value::Null)
    })
}

fn rename(session: &mut Session, parameters: &Value) -> Result<Value> {
    let target = GraphTarget::resolve(session, parameters)?;
    let index = target.graph;
    let package = target.package(session)?;
    let name = strp(parameters, "name").map(str::trim).filter(|name| !name.is_empty()).ok_or_else(|| bad("graph.rename", "`name` is required"))?.to_string();
    let source = package.graph(index)?;
    if package.graphs.iter().enumerate().any(|(other, graph)| other != index && graph.folder == source.folder && graph.name == name) {
        return Err(bad("graph.rename", format!("a graph is already called `{name}`")));
    }

    crate::folder_path::name(&name)?;
    let new_path = crate::folder_path::join(&source.folder, &name);
    if package.folder_paths().contains(&new_path) || package.resources.iter().any(|resource| resource.sbs_path() == new_path) {
        return Err(bad("graph.rename", "a folder or resource already has that name"));
    }

    let paths = [(source.sbs_path(), new_path)].into();
    let names = crate::graph_references::with_leaf_names(package, &paths);
    target.edit(session, "Rename graph", |package| {
        package.graph_mut(index)?.name = name.clone();
        crate::graph_references::remap(package, &names);
        Ok(json!({"name": name}))
    })
}
