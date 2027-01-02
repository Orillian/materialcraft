//! User-created templates, package selection and editable graph attributes.
use materialcraft_engine::{
    Session,
    core::{Graph, Package, Value},
    execute,
    formats::{material, project},
    new_session,
};
use serde_json::json;

fn reopened(package: &Package) -> Session {
    let bytes = project::ProjectFiles::build(package, project::SBS_ENTRY, true).unwrap().zip().unwrap();
    Session::new(project::read(&bytes, "project.mcraft").unwrap().pkg)
}

#[test]
fn a_blank_package_can_accept_a_graph_without_changing_an_identically_named_package() {
    let mut s = new_session();
    let mut ids = Vec::new();
    for _ in 0..2 {
        execute(&mut s, "file.newPackage", &json!({"name":"Same","empty":true})).unwrap();
        assert!(s.has_package() && s.graph().is_err());
        ids.push(s.document_id);
    }
    let (other, document) = (ids[0], ids[1]);
    execute(&mut s, "file.new", &json!({"document":other,"template":"empty"})).unwrap();
    assert!(s.graph().unwrap().nodes.is_empty());
    assert_eq!(s.document_id, other);
    assert!(s.package(document).unwrap().graphs.is_empty());
    assert!(execute(&mut s, "file.new", &json!({"document":document,"template":"package"})).is_err());
    assert_eq!(s.document_id, other);
}

fn image_graph(name: &str) -> Graph {
    let mut graph = Graph::new(name);
    graph.size = [5; 2];
    let value = graph.add_node("uniform", [0.0; 2]);
    let output = graph.add_node("output", [200.0, 0.0]);
    graph.node_mut(output).unwrap().params.insert("identifier".into(), Value::Text("color".into()));
    graph.connect(value, "output", output, "input").unwrap();
    graph
}

#[test]
fn changing_preview_model_preserves_type_topology_and_manual_shader() {
    let mut s = new_session();
    let initial = s.graph().unwrap().clone();
    let default = s.view3d.shader;
    let info = execute(&mut s, "graph.properties", &json!({})).unwrap();
    let choices = info["materialModels"].as_array().unwrap();
    assert!(choices.iter().any(|model| model["id"] == "lambert" && !model["channels"].as_array().unwrap().is_empty()));

    execute(&mut s, "graph.attributes", &json!({"materialModel":"lambert"})).unwrap();
    assert_eq!(s.rendered_view3d().shader.id(), "lambert");
    assert_eq!(s.graph().unwrap().attributes.graph_type, initial.attributes.graph_type);
    assert_eq!(s.graph().unwrap().nodes, initial.nodes);
    execute(&mut s, "edit.undo", &json!({})).unwrap();
    assert_eq!(s.rendered_view3d().shader, default);
    execute(&mut s, "edit.redo", &json!({})).unwrap();
    execute(&mut s, "view.3d", &json!({"shader":"blinn"})).unwrap();
    execute(&mut s, "graph.attributes", &json!({"type":"filter","materialModel":"unlit"})).unwrap();
    assert_eq!(s.rendered_view3d().shader.id(), "blinn");
    execute(&mut s, "view.3d", &json!({"followGraphModel":true})).unwrap();
    assert_eq!(s.rendered_view3d().shader.id(), "unlit");
    assert!(execute(&mut s, "graph.attributes", &json!({"materialModel":"future"})).is_err());
    s.graph_mut().unwrap().material_model = "future".into();
    let mut restored = reopened(&s.pkg);
    let info = execute(&mut restored, "graph.properties", &json!({})).unwrap();
    assert_eq!(info["materialModel"], "future");
    assert!(!info["identityWarnings"].as_array().unwrap().is_empty());
    assert_eq!(restored.rendered_view3d().shader, restored.view3d.shader);
}

// Original drawing for the resource reference tests
fn badge() -> materialcraft_engine::core::Resource {
    use materialcraft_engine::core::{Resource, ResourceBytes};
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><path d="M4 0 L8 8 L0 8 Z"/></svg>"#;
    Resource::new("badge", "triangle.svg", ResourceBytes::new(svg.to_vec()))
}

#[test]
fn graph_icons_follow_renames_and_survive_portable_publication() {
    let mut s = new_session();
    *s.graph_mut().unwrap() = image_graph("Surface");
    s.pkg.resources.push(badge());
    s.pkg.resources.push(materialcraft_engine::core::Resource::new("broken", "empty.png", Default::default()));
    for name in ["missing", "broken"] {
        assert!(execute(&mut s, "graph.attributes", &json!({"icon":name, "label":"Bad"})).is_err());
        assert!(s.graph().unwrap().attributes.label.is_empty());
    }
    execute(&mut s, "graph.attributes", &json!({"icon":"badge", "materialModel":"lambert", "hideInLibrary":true})).unwrap();
    execute(&mut s, "resource.attributes", &json!({"resource":"badge","identifier":"newBadge","hideInLibrary":false})).unwrap();
    assert_eq!(s.graph().unwrap().icon, "newBadge");

    let bytes = material::write_material(&s.pkg, 0).unwrap();
    let (published, at) = material::read_material(&bytes).unwrap();
    let graph = &published.graphs[at];
    let icon = published.resource(&graph.icon).unwrap();

    assert_eq!(graph.material_model, "lambert");
    assert!(graph.attributes.hide_in_library);
    assert!(!icon.attributes.hide_in_library);
    assert_eq!(icon.bytes, badge().bytes);
    s.pkg.resources.clear();
    assert!(material::write_material(&s.pkg, 0).is_err());
}

#[test]
fn importing_a_graph_icon_is_one_edit_and_leaves_shared_images_intact() {
    let mut s = new_session();
    s.pkg.resources.push(badge());
    s.pkg.graphs.push(image_graph("Second"));
    for graph in &mut s.pkg.graphs {
        graph.icon = "badge".into();
    }

    let before = s.pkg.clone();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("badge.svg");
    let params = json!({"graph": "Second", "path": path});

    std::fs::write(&path, b"broken").unwrap();

    assert!(execute(&mut s, "graph.icon.import", &params).is_err());
    assert_eq!(s.pkg, before);

    let mut bytes = badge().bytes.as_slice().to_vec();
    bytes.push(b'\n');
    std::fs::write(&path, &bytes).unwrap();

    let imported = execute(&mut s, "graph.icon.import", &params).unwrap();
    let (_, second) = s.pkg.graph_by_name("Second").unwrap();

    assert_eq!(imported["icon"], second.icon);
    assert_eq!(s.pkg.resource(&second.icon).unwrap().bytes.as_slice(), bytes);
    assert_eq!(s.graph().unwrap().icon, "badge");
    assert_eq!(s.pkg.resource("badge").unwrap(), &badge());

    execute(&mut s, "graph.icon.import", &params).unwrap();
    execute(&mut s, "edit.undo", &json!({})).unwrap();

    assert_eq!(s.pkg, before);
}

#[test]
fn importing_an_icon_does_not_fill_another_graphs_missing_reference() {
    use materialcraft_engine::{GraphTarget, import_graph_icon_bytes};

    let mut session = new_session();
    let mut other = image_graph("Other");
    other.icon = "badge".into();
    session.pkg.graphs.push(other);
    let mut session = reopened(&session.pkg);
    let target = GraphTarget::active(&session);
    let image = badge();

    import_graph_icon_bytes(&mut session, target, "badge.svg", image.bytes.as_slice().to_vec()).unwrap();
    let saved = reopened(&session.pkg);

    let (_, other) = saved.pkg.graph_by_name("Other").unwrap();
    assert_eq!(other.icon, "badge");
    assert!(saved.pkg.resource(&other.icon).is_none());
    assert_eq!(saved.pkg.resource(&saved.graph().unwrap().icon).unwrap().bytes, image.bytes);
}

#[test]
fn a_replaced_or_cleared_bundled_icon_stays_changed_after_reopening() {
    use materialcraft_engine::{GraphTarget, import_graph_icon_bytes};

    let source = include_bytes!("../../../../assets/sbs/3d_gradient.mcraft");
    let mut session = Session::new(project::read(source, "gradient.mcraft").unwrap().pkg);
    let target = GraphTarget::active(&session);

    let original = session.graph().unwrap().icon.clone();
    assert!(session.pkg.resource(&original).is_some());
    let svg = badge();

    import_graph_icon_bytes(&mut session, target, &svg.file, svg.bytes.as_slice().to_vec()).unwrap();
    let mut replaced = reopened(&session.pkg);
    let icon = replaced.graph().unwrap().icon.clone();

    assert!(replaced.pkg.resource(&original).is_none());
    assert_eq!(replaced.pkg.resource(&icon).unwrap().bytes, svg.bytes);

    execute(&mut replaced, "graph.attributes", &json!({"icon":""})).unwrap();
    let cleared = reopened(&replaced.pkg);

    assert!(cleared.graph().unwrap().icon.is_empty());
    assert!(cleared.pkg.resource(&icon).is_none());
}

fn external_icon_fixture(path: &std::path::Path) -> (Session, u64, serde_json::Value) {
    let mut source = Package::new("Source");
    let mut graph = image_graph("Source");
    graph.folder = "Original".into();
    source.graphs.push(graph);
    let mut session = Session::new(source);
    let owner = session.document_id;
    let image = badge();
    let target = materialcraft_engine::GraphTarget::active(&session);
    materialcraft_engine::import_graph_icon_bytes(&mut session, target, "badge.svg", image.bytes.as_slice().to_vec()).unwrap();
    execute(&mut session, "file.saveAs", &json!({"path":path})).unwrap();
    execute(&mut session, "file.newPackage", &json!({"empty":true})).unwrap();
    session.pkg.graphs.push(image_graph("Surface"));
    let metadata = json!([{"type":"url","key":"Image","package":session.file_identity(owner).unwrap(),"value":"Resources/badge"}]);

    (session, owner, metadata)
}

#[test]
fn clearing_an_icon_preserves_external_metadata_for_publication() {
    let folder = tempfile::tempdir().unwrap();
    let (mut session, owner, metadata) = external_icon_fixture(&folder.path().join("source.sbs"));
    execute(&mut session, "graph.attributes", &json!({"metadata":metadata})).unwrap();
    material::write_material(&session.pkg, 0).unwrap();

    execute(&mut session, "graph.attributes", &json!({"document":owner,"icon":""})).unwrap();

    assert!(session.package(owner).unwrap().graphs[0].icon.is_empty());
    let bytes = material::write_material(&session.pkg, 0).unwrap();
    let (published, index) = material::read_material(&bytes).unwrap();
    let entry = &published.graphs[index].metadata[0];
    assert!(entry.package.is_empty());
    assert!(published.resources.iter().any(|asset| asset.sbs_path() == entry.value && asset.bytes == badge().bytes));
}

#[test]
fn replacing_an_icon_preserves_external_package_metadata() {
    let folder = tempfile::tempdir().unwrap();
    let (mut session, owner, metadata) = external_icon_fixture(&folder.path().join("source.sbs"));
    execute(&mut session, "package.attributes", &json!({"metadata":metadata})).unwrap();
    let target = materialcraft_engine::GraphTarget { document: owner, graph: 0 };
    let replacement = br#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8"/></svg>"#;

    materialcraft_engine::import_graph_icon_bytes(&mut session, target, "square.svg", replacement.to_vec()).unwrap();

    assert_ne!(target.get(&session).unwrap().icon, "badge");
    assert_eq!(target.package(&session).unwrap().resource("badge").unwrap().bytes, badge().bytes);
}

#[test]
fn deleting_a_graph_preserves_external_port_metadata() {
    let folder = tempfile::tempdir().unwrap();
    let (mut session, owner, metadata) = external_icon_fixture(&folder.path().join("source.sbs"));
    let port = session.graph().unwrap().nodes.iter().find(|node| node.def == "output").unwrap().id;
    execute(&mut session, "graph.node.port_settings", &json!({"id":port.0,"metadata":metadata})).unwrap();
    session.activate_document(owner).unwrap();

    execute(&mut session, "graph.delete", &json!({})).unwrap();

    assert!(session.pkg.graphs.is_empty());
    assert_eq!(session.pkg.resource("badge").unwrap().bytes, badge().bytes);
}

#[test]
fn removing_a_folder_checks_the_exact_external_resource_path() {
    let folder = tempfile::tempdir().unwrap();
    let (mut session, owner, mut metadata) = external_icon_fixture(&folder.path().join("source.sbs"));
    metadata[0]["value"] = json!("Resources/Other/badge");
    execute(&mut session, "package.attributes", &json!({"metadata":metadata})).unwrap();
    session.activate_document(owner).unwrap();

    execute(&mut session, "folder.remove", &json!({"folder":"Original"})).unwrap();

    assert!(session.pkg.resource("badge").is_none());
}

#[test]
fn only_an_unreferenced_icon_asset_is_removed() {
    let mut s = new_session();
    s.pkg.graphs[0] = image_graph("First");
    let mut ordinary = badge();
    ordinary.name = "graph_icon_1".into();
    let mut icon = badge();

    // The output identifier does not reference the image
    icon.name = "color".into();
    icon.icon_only = true;
    s.pkg.resources.extend([ordinary, icon]);
    s.graph_mut().unwrap().icon = "color".into();

    execute(&mut s, "graph.duplicate", &json!({})).unwrap();
    execute(&mut s, "graph.attributes", &json!({"icon":"graph_icon_1"})).unwrap();

    assert!(s.pkg.resource("color").is_some());

    execute(&mut s, "graph.delete", &json!({"graph":0})).unwrap();

    assert!(s.pkg.resource("color").is_none());

    execute(&mut s, "graph.attributes", &json!({"icon":""})).unwrap();

    assert!(s.pkg.resource("graph_icon_1").is_some());
}

#[test]
fn removing_a_folder_releases_only_its_unused_icons() {
    let mut session = new_session();
    let mut unused = badge();
    unused.icon_only = true;
    let mut shared = unused.clone();
    shared.name = "shared".into();
    let mut linked = unused.clone();
    linked.name = "linked".into();
    session.pkg.resources.extend([unused, shared, linked]);
    session.graph_mut().unwrap().icon = "shared".into();
    for name in ["badge", "shared", "linked", "badge"] {
        let mut graph = image_graph(&format!("Graph{}", session.pkg.graphs.len()));
        graph.folder = "Remove".into();
        graph.icon = name.into();
        session.pkg.graphs.push(graph);
    }
    execute(&mut session, "package.attributes", &json!({"metadata":[{"type":"url","key":"Image","value":"Resources/linked"}]})).unwrap();
    let before = session.pkg.clone();

    execute(&mut session, "folder.remove", &json!({"folder":"Remove"})).unwrap();

    assert!(session.pkg.resource("badge").is_none());
    assert_eq!(session.pkg.resource("shared"), before.resource("shared"));
    assert_eq!(session.pkg.resource("linked"), before.resource("linked"));

    execute(&mut session, "edit.undo", &json!({})).unwrap();

    assert_eq!(session.pkg, before);
}

#[test]
fn an_icon_published_as_a_library_resource_survives_clearing() {
    let mut session = new_session();
    let mut image = badge();
    image.icon_only = true;
    session.pkg.resources.push(image);
    session.graph_mut().unwrap().icon = "badge".into();

    execute(&mut session, "resource.attributes", &json!({"resource":"badge","hideInLibrary":false})).unwrap();
    execute(&mut session, "graph.attributes", &json!({"icon":""})).unwrap();

    assert!(!session.pkg.resource("badge").unwrap().attributes.hide_in_library);
}

#[test]
fn local_template_copies_all_work_and_its_dependencies_as_one_edit() {
    let mut s = new_session();
    s.pkg.resources.push(badge());
    s.pkg.graphs.push(image_graph("Helper"));
    let root = s.graph_mut().unwrap();
    root.size = [6, 5];
    let instance = root.add_node("graph_instance", [0.0; 2]);
    root.node_mut(instance).unwrap().params.insert("graph".into(), Value::Text("Helper".into()));
    root.add_node("blur", [100.0; 2]);
    execute(
        &mut s,
        "graph.attributes",
        &json!({
            "materialModel":"lambert","icon":"badge","category":"Library category",
            "template":{"enabled":true,"category":"Projects","description":"A\nB"}
        }),
    )
    .unwrap();
    let mut source = reopened(&s.pkg);
    let info = execute(&mut source, "graph.templates", &json!({})).unwrap();
    let choice = info.as_array().unwrap().iter().find(|choice| choice["source"].is_object()).unwrap();
    assert_eq!(choice["category"], "Projects");
    assert_eq!(choice["description"], "A\nB");
    let id = &choice["id"];
    let before = source.pkg.clone();
    execute(&mut source, "file.new", &json!({"template":id,"name":"Helper"})).unwrap();
    let copied = source.graph().unwrap();
    assert_eq!(copied.nodes.len(), before.graphs[0].nodes.len());
    assert_ne!(copied.name, "Helper");
    assert!(!copied.template.enabled);
    assert_eq!(copied.size, before.graphs[0].size);
    assert_eq!(copied.attributes.category, "Library category");
    assert_eq!(copied.material_model, "lambert");
    assert_ne!(copied.icon, before.graphs[0].icon);
    let reference = copied
        .instances()
        .next()
        .map(|instance| instance.graph.as_str())
        .or_else(|| {
            let n = copied.nodes.iter().find(|n| n.def == "graph_instance")?;
            if let Some(Value::Text(name)) = n.params.get("graph") { Some(name.as_str()) } else { None }
        })
        .unwrap();
    let (index, _) = source.pkg.graph_by_name(reference).unwrap();
    assert!(index >= before.graphs.len());
    assert_eq!(source.pkg.resource(&copied.icon).unwrap().bytes, badge().bytes);
    execute(&mut source, "edit.undo", &json!({})).unwrap();
    assert_eq!(source.pkg.graphs, before.graphs);
    assert_eq!(source.pkg.resources, before.resources);
    execute(&mut source, "edit.redo", &json!({})).unwrap();
    let origin = source.document_id;
    execute(&mut source, "file.new", &json!({"template":id,"newPackage":true})).unwrap();
    execute(&mut source, "package.close", &json!({"document":origin,"discard":true})).unwrap();
    assert!(execute(&mut source, "file.new", &json!({"template":id})).is_err());
    let copy = reopened(&source.pkg);
    assert_eq!(copy.pkg.graphs.len(), before.graphs.len());
    assert_eq!(copy.pkg.resources.len(), before.resources.len());
    assert!(copy.pkg.graphs.iter().all(|graph| !graph.template.enabled));
}

#[test]
fn function_templates_keep_the_body_without_material_controls() {
    let mut s = new_session();
    execute(&mut s, "file.new", &json!({"kind":"function","newPackage":true})).unwrap();
    assert!(execute(&mut s, "graph.attributes", &json!({"materialModel":"unlit"})).is_err());
    s.graph_mut().unwrap().function = Some(materialcraft_engine::core::FunctionGraph::constant(Value::Float(0.25)));
    execute(&mut s, "graph.attributes", &json!({"template":{"enabled":true}})).unwrap();
    let mut s = reopened(&s.pkg);
    let info = execute(&mut s, "graph.templates", &json!({})).unwrap();
    let entry = info.as_array().unwrap().iter().find(|entry| entry["kind"] == "function").unwrap();
    execute(&mut s, "file.new", &json!({"template":entry["id"]})).unwrap();
    assert_eq!(s.pkg.graphs[0].function, s.graph().unwrap().function);
    assert_ne!(s.pkg.graphs[0].name, s.graph().unwrap().name);
    assert!(!s.graph().unwrap().template.enabled);
}

#[test]
fn user_templates_resolve_by_catalog_id_and_keep_the_primary_input() {
    let id = "WorkshopFilter";
    let mut graph = Graph::new(id);
    let input = graph.add_node("input_color", [0.0; 2]);
    graph.primary_input = Some(input);
    graph.template.enabled = true;
    let mut package = Package::new("Workshop");
    package.graphs.push(graph);
    let mut s = reopened(&package);

    let entries = execute(&mut s, "graph.templates", &json!({})).unwrap();
    let entries = entries.as_array().unwrap();
    assert!(entries.iter().all(|entry| entry["id"] != id));

    let before = s.pkg.graphs.clone();
    assert!(execute(&mut s, "file.new", &json!({"template":id})).is_err());
    assert_eq!(s.pkg.graphs, before);

    let local = entries.iter().find(|e| e["source"].is_object()).unwrap();
    execute(&mut s, "file.new", &json!({"template":local["id"]})).unwrap();
    assert_ne!(s.graph().unwrap().name, id);
    assert_eq!(s.pkg.graphs[0].nodes, s.graph().unwrap().nodes);
    assert_eq!(s.pkg.graphs[0].primary_input, s.graph().unwrap().primary_input);
}
