use super::*;
use materialcraft_core::{Graph, GraphInstance, Package, Resource, ResourceBytes};
use std::sync::Arc;

fn library() -> NodeLibrary {
    let mut library = NodeLibrary::default();
    let mut root = Package::new("root");
    let mut graph = Graph::new("main");
    let id = graph.add_node("graph_instance", [0.0, 0.0]);
    graph.node_mut(id).unwrap().instance = Some(GraphInstance {
        label: String::new(),
        package: "child".into(),
        graph: "sub".into(),
        inputs: vec![],
        outputs: vec![],
        defaults: Default::default(),
    });
    root.graphs.push(graph);
    let mut child = Package::new("child");
    child.graphs.push(Graph::new("sub"));
    child.resources.push(Resource::new("bitmap", "bitmap.png", ResourceBytes::new(vec![1, 2, 3])));
    library.packages.insert("root".into(), Arc::new(root));
    library.packages.insert("child".into(), Arc::new(child));
    library
}

fn key(library: &NodeLibrary) -> Option<[u8; 32]> {
    library.preview_fingerprint("root", "main", &AtomicBool::new(false))
}

#[test]
fn keys_survive_reloading_and_track_nested_content_not_unrelated_packages() {
    let original = library();

    assert_eq!(key(&original), key(&library()));

    let mut changed = library();
    changed.packages.insert("unrelated".into(), Arc::new(Package::new("unused")));

    assert_eq!(key(&original), key(&changed));

    Arc::make_mut(changed.packages.get_mut("child").unwrap()).graphs[0].seed += 1;

    assert_ne!(key(&original), key(&changed));

    let mut changed = library();
    Arc::make_mut(changed.packages.get_mut("child").unwrap()).resources[0].bytes = ResourceBytes::new(vec![1, 2, 4]);

    assert_ne!(key(&original), key(&changed), "same-size replacement must invalidate the preview");
}

#[test]
fn incomplete_and_cancelled_keys_are_not_persisted() {
    let mut library = library();

    assert!(library.preview_fingerprint("root", "main", &AtomicBool::new(true)).is_none());

    library.packages.remove("child");

    assert!(key(&library).is_none());
}

#[test]
fn replacing_a_library_retires_textures_that_depend_on_a_changed_source() {
    let build = || {
        let mut library = library();
        let mut independent = Package::new("independent");
        independent.graphs.push(Graph::new("other"));
        library.packages.insert("independent".into(), Arc::new(independent));
        library
    };
    let first = build();
    let parent = first.preview_revision("root", "main");
    let child = first.preview_revision("child", "sub");
    let other = first.preview_revision("independent", "other");
    let mut changed = build();
    Arc::make_mut(changed.packages.get_mut("child").unwrap()).graphs[0].seed += 1;
    changed.reuse_preview_revisions(&first);
    assert_ne!(changed.preview_revision("root", "main"), parent);
    assert_ne!(changed.preview_revision("child", "sub"), child);
    assert_eq!(changed.preview_revision("independent", "other"), other);
}

#[test]
fn embedded_canvas_moves_keep_the_thumbnail_and_an_operation_edit_invalidates_it() {
    use materialcraft_core::{FunctionGraph, PatternGraph, PatternNodeKind, Value};
    let build = |position: [f32; 2], value| {
        let mut graph = Graph::new("main");
        let id = graph.add_node("fx_map", [0.0; 2]);
        let mut pattern = PatternGraph::with_root(PatternNodeKind::Quadrant);
        let mut function = FunctionGraph::constant(Value::Float(value));
        function.nodes[0].pos = position;
        pattern.nodes[0].position = position;
        pattern.nodes[0].parameters.insert("patternvariation".into(), Value::Function(Box::new(function)));
        graph.node_mut(id).unwrap().params.insert("pattern".into(), Value::PatternGraph(Box::new(pattern)));
        let output = graph.add_node("output", [0.0; 2]);
        graph.connect(id, "output", output, "input").unwrap();
        let mut package = Package::new("root");
        package.graphs.push(graph);
        let mut library = NodeLibrary::default();
        library.packages.insert("root".into(), Arc::new(package));
        key(&library).unwrap()
    };
    assert_eq!(build([0.0; 2], 0.25), build([80.0, 40.0], 0.25));
    assert_ne!(build([0.0; 2], 0.25), build([80.0, 40.0], 0.5));
}
