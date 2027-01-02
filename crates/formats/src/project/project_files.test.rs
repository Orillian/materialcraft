use super::*;
use materialcraft_core::{Graph, GraphInstance, Resource};
use std::sync::Arc;

fn linked_packages() -> Package {
    let mut package = Package::new("Root");
    let mut graph = Graph::new("Root");
    let bytes = ResourceBytes::new(vec![1, 2, 3]);
    for name in ["Third", "First", "Fourth", "Fifth", "Second"] {
        let path = format!("mcraft://{name}.sbs");
        let id = graph.add_node("graph_instance", [0.0; 2]);
        graph.node_mut(id).unwrap().instance = Some(GraphInstance {
            label: String::new(),
            package: path.clone(),
            graph: name.into(),
            inputs: Vec::new(),
            outputs: Vec::new(),
            defaults: Default::default(),
        });
        let mut dependency = Package::new(name);
        let mut source = Graph::new(name);
        for index in 0..24 {
            source.add_node("uniform", [index as f32, 0.0]);
        }
        dependency.graphs.push(source);
        dependency.resources.push(Resource::new("Shared", "sample.bin", bytes.clone()));
        package.dependencies.insert(path, Arc::new(dependency));
    }
    package.graphs.push(graph);
    package
}

#[test]
fn parallel_save_keeps_dependency_paths_and_all_member_bytes() {
    let package = linked_packages();
    for archive in [false, true] {
        let (serial, names) = ProjectFiles::build_with_dependency_paths(&package, "root.sbs", archive, false).unwrap();
        assert_eq!(names.len(), package.dependencies.len());
        for workers in [0, 2, usize::MAX] {
            let (prepared, paths) = ProjectFiles::build_with_workers(&package, "root.sbs", archive, false, workers).unwrap();
            assert_eq!(paths, names);
            assert_eq!(prepared.entry, serial.entry);
            assert_eq!(prepared.files, serial.files);
            assert_eq!(prepared.sidecars, serial.sidecars);
        }
    }
}

#[test]
fn version_override_changes_only_the_project_root() {
    let package = linked_packages();
    let mut custom = package.clone();
    custom.sbs_version = Some("1.1.0.202508".into());

    for (name, archive) in [("root.sbs", false), ("root.mcraft", true)] {
        let mut original = ProjectFiles::build(&package, name, archive).unwrap();
        let mut saved = ProjectFiles::build(&custom, name, archive).unwrap();
        let root = saved.files.remove(&saved.entry).unwrap();
        let document = craft_sbs::PackageDocument::parse(root.as_slice()).unwrap();

        for field in ["formatVersion", "updaterVersion"] {
            assert_eq!(craft_sbs::xml::child_value(document.root(), field), custom.sbs_version.as_deref());
        }
        assert_ne!(root, original.files.remove(&original.entry).unwrap());
        assert_eq!(saved.files, original.files);
        assert_eq!(saved.sidecars, original.sidecars);
    }
}

#[test]
fn parallel_save_reports_the_first_missing_resource_in_path_order() {
    let mut package = linked_packages();
    for name in ["Second", "First"] {
        let dependency = package.dependencies.get_mut(&format!("mcraft://{name}.sbs")).unwrap();
        Arc::make_mut(dependency).resources.push(Resource::new(name, "missing.bin", ResourceBytes::default()));
    }

    for workers in [1, 4] {
        let Err(error) = ProjectFiles::build_with_workers(&package, "root.sbs", true, false, workers) else { panic!("saved an incomplete dependency") };
        assert!(error.to_string().contains("First"), "{error}");
    }
}

#[test]
fn inline_icons_count_toward_the_expanded_archive_limit() {
    let mut package = Package::new("Large");
    package.graphs.push(Graph::new("Tile"));
    let mut png = Cursor::new(Vec::new());
    image::RgbImage::new(8, 8).write_to(&mut png, image::ImageFormat::Png).unwrap();
    package.resources.push(Resource::new("preview", "preview.png", ResourceBytes::new(png.into_inner())));

    // Distinct archive members can share a small test allocation
    let chunk = ResourceBytes::new(vec![0; 4 << 20]);
    let limit = super::super::MAX_TOTAL_EXPANDED_BYTES as usize;
    for index in 1..limit / chunk.len() {
        package.resources.push(Resource::new(format!("part{index}"), "part.bin", chunk.clone()));
    }
    package.resources.push(Resource::new("last", "last.bin", ResourceBytes::new(vec![0])));

    // Adjust just the final member to fill the space left by the serialized XML
    let files = ProjectFiles::build(&package, "large.mcraft", true).unwrap();
    let used: usize = files.files.values().map(ResourceBytes::len).sum();
    package.resources.last_mut().unwrap().bytes = ResourceBytes::new(vec![0; limit - used + 1]);

    let full = ProjectFiles::build(&package, "large.mcraft", true).unwrap();

    assert_eq!(full.files.values().map(ResourceBytes::len).sum::<usize>(), limit);

    package.graphs[0].icon = "preview".into();

    assert!(ProjectFiles::build(&package, "large.mcraft", true).is_err());
    assert!(ProjectFiles::build(&package, "large.sbs", false).is_ok());
}
