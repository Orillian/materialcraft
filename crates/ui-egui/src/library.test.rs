use super::*;
use materialcraft_engine::core::NodeId;
use serde_json::json;

/// Create a headless material editor for library interactions.
fn app() -> MaterialCraftApp {
    MaterialCraftApp::headless(materialcraft_engine::new_session(), crate::UiState::default())
}

/// Collect labels visible under the current library filter.
fn labels(app: &mut MaterialCraftApp) -> Vec<String> {
    let entries = app.session.library_entries();
    let target = LibraryTarget::of(app);
    visible(app, &entries, &target).order.iter().map(|&index| entries[index].label.clone()).collect()
}

#[test]
fn catalog_hits_share_entries_and_replaced_packages_release_them() {
    let mut app = app();
    let path = "sbs://test/replaced.sbs";

    for name in ["First", "Second", "Third"] {
        let catalog = entries(&mut app);
        assert!(Arc::ptr_eq(&catalog, &entries(&mut app)));
        let target = LibraryTarget::of(&app);
        let rows = visible(&mut app, &catalog, &target);
        assert!(Arc::ptr_eq(&rows, &visible(&mut app, &catalog, &target)));
        let previous = Arc::downgrade(&catalog);
        drop(catalog);

        // Through the engine's replace path, as a reload does: it is what tells the cache the sources changed
        let mut package = app.session.pkg.clone();
        package.dependencies.insert(path.into(), Arc::new(materialcraft_engine::core::Package::new(name)));
        materialcraft_engine::file_cmds::replace_package(&mut app.session, package, None);
        let replacement = entries(&mut app);

        assert!(previous.upgrade().is_none());
        assert!(!replacement.is_empty());
    }

    let last = Arc::downgrade(&entries(&mut app));
    drop(app);

    assert!(last.upgrade().is_none());
}

/// Open project graphs remain separate from reusable library entries.
#[test]
fn open_package_graphs_are_explorer_resources_not_library_entries() {
    let mut app = app();
    let mut graph = materialcraft_engine::core::Graph::new("Reusable source");
    graph.add_node("output", [0.0; 2]);
    app.session.pkg.graphs.push(graph);
    app.ui.library_search = "Reusable source".into();
    assert!(labels(&mut app).is_empty());
    app.ui.library_search.clear();
    app.ui.library_category = "@package".into();
    assert!(labels(&mut app).is_empty(), "an unknown category lists nothing");
    app.ui.library_category.clear();
    assert!(labels(&mut app).iter().any(|label| label == "Uniform color"));
}

/// Category filtering includes descendants and favorite toggles update membership.
#[test]
fn categories_include_their_sub_categories_and_favorites_follow_the_star() {
    let mut app = app();
    app.ui.library_category = "Functions".into();
    let functions = labels(&mut app);
    app.ui.library_category = "Functions/Constant".into();
    let constants = labels(&mut app);
    assert!(!constants.is_empty() && constants.len() < functions.len());
    assert!(constants.iter().all(|label| functions.contains(label)));

    app.ui.library_category = FAVORITES.into();
    assert!(labels(&mut app).is_empty());
    toggle_favorite(&mut app, "node:blur");
    toggle_favorite(&mut app, "sbs://functions.sbs#Functions/Math/Pi");
    assert_eq!(labels(&mut app), ["Blur", "Pi"]);
    toggle_favorite(&mut app, "node:blur");
    assert_eq!(labels(&mut app), ["Pi"]);
}

/// Tiles and list rows stay alphabetical across categories, favorites and search.
#[test]
fn library_previews_are_alphabetical_in_every_view() {
    let mut app = app();
    for (category, search) in [("", ""), ("Graph items", ""), ("Atomic nodes", ""), ("Functions", ""), ("", "uniform")] {
        app.ui.library_category = category.into();
        app.ui.library_search = search.into();
        let found = labels(&mut app);
        assert!(found.len() > 1);
        let keys: Vec<_> = found.iter().map(|label| tr(label).to_lowercase()).collect();
        assert!(keys.windows(2).all(|pair| pair[0] <= pair[1]), "{category}/{search}: {found:?}");
    }

    app.ui.library_show_missing = false;
    app.ui.library_show_other = false;
    let entries = app.session.library_entries();
    let target = LibraryTarget::of(&app);
    assert!(visible(&mut app, &entries, &target).order.iter().all(|&index| target.takes(&entries[index])));
}

/// The FX-Map category contains its three processing nodes, without a Dot tile.
#[test]
fn fx_map_library_does_not_list_dot() {
    let mut app = app();
    app.ui.library_category = "FxMap nodes".into();
    let mut found = labels(&mut app);
    found.sort();
    assert_eq!(found, ["Iterate", "Quadrant", "Switch"]);
}

/// Both processor canvases accept samplers and keep material operations separate.
#[test]
fn processor_functions_take_operations_their_canvas_allows() {
    for definition in ["pixel_processor", "value_processor"] {
        let mut app = app();
        let owner = NodeId(app.run("graph.node.add", json!({"def": definition})).unwrap()["id"].as_u64().unwrap());
        app.function_editor =
            Some(crate::function::FunctionEditor::new(app.session.graph, owner, crate::function::FunctionTarget::Parameter("function".into())));
        let target = LibraryTarget::of(&app);
        let entries = app.session.library_entries();
        let find = |id: &str| entries.iter().find(|entry| entry.id == id).unwrap();

        for id in ["function:add", "function:samplelum", "function:samplecol", "sbs://functions.sbs#Functions/Math/Pi"] {
            assert!(target.takes(find(id)), "{definition}: {id}");
        }
        assert!(!target.takes(find("node:blur")));
        assert!(target.refusal(find("node:blur")).is_some());
    }
}

/// Dot is a graph item rather than a second entry among function operations.
#[test]
fn function_control_library_does_not_list_dot() {
    let mut app = app();
    app.ui.library_category = "Function nodes/Control".into();
    assert!(!labels(&mut app).iter().any(|label| label.to_lowercase().contains("dot")));
}

/// The shared Graph items remain available when hiding entries for other canvas types.
#[test]
fn graph_items_are_available_and_insertable_in_every_editor() {
    for kind in ["material", "function", "pixel_processor", "value_processor", "fx_map"] {
        let mut app = app();
        if kind == "function" {
            app.run("file.new", json!({"kind": "function"})).unwrap();
            app.function_editor = Some(crate::function::FunctionEditor::standalone(app.session.graph));
        } else if kind != "material" {
            let owner = NodeId(app.run("graph.node.add", json!({"def": kind})).unwrap()["id"].as_u64().unwrap());
            if kind == "fx_map" {
                app.pattern_editor = Some(crate::pattern::PatternEditor::new(app.session.graph, owner));
            } else {
                app.function_editor =
                    Some(crate::function::FunctionEditor::new(app.session.graph, owner, crate::function::FunctionTarget::Parameter("function".into())));
            }
        }
        app.ui.library_category = "Graph items".into();
        app.ui.library_show_other = false;
        assert_eq!(labels(&mut app), ["Comment", "Dot node", "Frame", "Pin"], "{kind}");
        let entries = app.session.library_entries();
        let target = LibraryTarget::of(&app);
        for entry in entries.iter().filter(|entry| entry.category == "Graph items") {
            assert!(target.takes(entry), "{kind}: {}", entry.label);
            add_entry(&mut app, entry);
        }
        let items = crate::annotation::target(&app).items(&app.session).unwrap();
        assert_eq!((items.comments.len(), items.frames.len(), items.pins.len()), (1, 1, 1), "{kind}");
    }
}

/// Every known category and sub-category has an icon of its own; an unknown one is a folder, and the graph items show
/// their own icons.
#[test]
fn every_category_has_an_icon_and_graph_items_their_own() {
    let folder = IconId::new("folder");
    for (top, subs) in CATEGORIES {
        assert_ne!(category_icon(top), folder, "{top}");
        for sub in *subs {
            assert_ne!(category_icon(&format!("{top}/{sub}")), folder, "{top}/{sub}");
        }
    }
    assert_eq!(category_icon(FAVORITES), IconId::new("star"));
    assert_eq!(category_icon("Filters/Blurs"), IconId::new("droplet"));
    assert_eq!(category_icon("Functions/Random"), IconId::new("wave-sine"));
    assert_eq!(category_icon("PBR materials/Wood"), IconId::new("circle"));
    assert_eq!(category_icon("A package's own"), folder);

    let entries = app().session.library_entries();
    let icon = |id: &str| entry_icon(entries.iter().find(|entry| entry.id == id).expect(id));
    assert_eq!(icon("node:blur"), category_icon(&entries.iter().find(|entry| entry.id == "node:blur").expect("blur").category));
    let items: Vec<_> = entries.iter().filter(|entry| entry.category == "Graph items").map(entry_icon).collect();
    for own in ["note", "artboard", "pin", "dot-outline"] {
        assert!(items.contains(&IconId::new(own)), "{own}: {items:?}");
    }
}

/// A tile's accent follows its top category; patterns and noises split the texture generators.
#[test]
fn category_colours_follow_the_top_category() {
    let shade = |n: u8| Rgba::rgb(n, n, n);
    let colours = CategoryColors {
        neutral: shade(0),
        function: shade(1),
        pattern: shade(2),
        noise: shade(3),
        filter: shade(4),
        material: shade(5),
        mesh: shade(6),
        spline: shade(7),
        view: shade(8),
    };
    for (category, expected) in [
        ("Function nodes/Constant", 1),
        ("Values", 1),
        ("Texture generators/Patterns", 2),
        ("Texture generators/Noises", 3),
        ("Filters/Blurs", 4),
        ("Material filters/1-click", 5),
        ("PBR materials/Wood", 5),
        ("Mesh-based generators/Weathering", 6),
        ("Spline & Path tools/Path tools", 7),
        ("3D view/HDRI tools", 8),
        ("Graph items", 0),
        ("", 0),
    ] {
        assert_eq!(colours.of(category), shade(expected), "{category}");
    }
}

/// A drag from the library carries a node for the material canvases and an operation for the function canvas, each
/// only where the open graph takes it.
#[test]
fn drag_payloads_follow_the_canvas() {
    let mut app = app();
    let entries = app.session.library_entries();
    let find = |id: &str| entries.iter().find(|entry| entry.id == id).expect(id).clone();
    let (blur, add) = (find("node:blur"), find("function:add"));
    let material = LibraryTarget::of(&app);
    assert!(library_payload(&material, &blur).is_some());
    assert!(library_payload(&material, &add).is_none(), "an operation is no material drag");
    assert!(function_payload(&material, &add).is_none(), "the material graph takes no operation");

    let owner = NodeId(app.run("graph.node.add", json!({"def": "pixel_processor"})).unwrap()["id"].as_u64().unwrap());
    app.function_editor = Some(crate::function::FunctionEditor::new(app.session.graph, owner, crate::function::FunctionTarget::Parameter("function".into())));
    let function = LibraryTarget::of(&app);
    assert!(matches!(function_payload(&function, &add), Some(FunctionLibraryDrag::Operation(_))));
    assert!(function_payload(&function, &blur).is_none());
    assert!(library_payload(&function, &blur).is_none());
    let pi = find("sbs://functions.sbs#Functions/Math/Pi");
    assert!(matches!(function_payload(&function, &pi), Some(FunctionLibraryDrag::Instance { .. })));
}

mod panel {
    use egui_kittest::Harness;
    use egui_kittest::kittest::{By, Queryable};

    use super::*;

    fn harness() -> Harness<'static, MaterialCraftApp> {
        let app = MaterialCraftApp::headless(materialcraft_engine::sample_session(), crate::UiState::default());
        let mut harness = Harness::builder().with_size(egui::vec2(1600.0, 960.0)).build_eframe(|cc| {
            MaterialCraftApp::install_headless_runtime(&cc.egui_ctx, None).expect("runtime");
            app
        });
        harness.run_steps(4);
        harness
    }

    fn click(h: &mut Harness<'static, MaterialCraftApp>, role: egui::accesskit::Role, label: &str) {
        h.get(By::new().role(role).label(label)).click();
        h.run_steps(3);
    }

    /// The category tree selects a category on click, opens a closed group, and lists an open group's
    /// sub-categories.
    #[test]
    fn the_category_tree_selects_and_opens_groups() {
        let mut h = harness();
        assert!(h.query_by_label("Blurs").is_none(), "a closed group hides its sub-categories");
        click(&mut h, egui::accesskit::Role::TreeItem, "Filters");
        assert_eq!(h.state().ui.library_category, "Filters");
        assert!(h.state().ui.library_expanded.contains("Filters"), "a click opens a closed group");
        click(&mut h, egui::accesskit::Role::TreeItem, "Blurs");
        assert_eq!(h.state().ui.library_category, "Filters/Blurs");
        click(&mut h, egui::accesskit::Role::TreeItem, "Filters");
        click(&mut h, egui::accesskit::Role::TreeItem, "Filters");
        assert!(!h.state().ui.library_expanded.contains("Filters"), "a click on the selected group closes it");
    }

    /// The list view selects a row, stars it with the star button, adds it from its context menu, and the icon view
    /// marks the favourite.
    #[test]
    fn the_list_view_selects_stars_and_adds() {
        let mut h = harness();
        h.state_mut().ui.library_search = "blur".into();
        click(&mut h, egui::accesskit::Role::Button, "List");
        assert!(h.state().ui.prefs.library_list);
        click(&mut h, egui::accesskit::Role::ListItem, "Blur");
        assert_eq!(h.state().ui.library_selected.as_deref(), Some("node:blur"));
        click(&mut h, egui::accesskit::Role::Button, "Add to Favorites");
        assert!(h.state().ui.library_favorites.iter().any(|id| id == "node:blur"));
        assert!(h.query_all(By::new().label("Favorite")).next().is_some(), "the list view marks the favourite");
        let nodes = h.state().session.graph().expect("graph").nodes.len();
        h.get(By::new().role(egui::accesskit::Role::ListItem).label("Blur")).click_secondary();
        h.run_steps(3);
        click(&mut h, egui::accesskit::Role::MenuItem, "Add to graph");
        assert_eq!(h.state().session.graph().expect("graph").nodes.len(), nodes + 1);
        click(&mut h, egui::accesskit::Role::Button, "Icons");
        assert!(!h.state().ui.prefs.library_list);
        assert!(h.query_by_label("Blur, Favorite").is_some(), "the icon view badges the favourite");
    }
}
