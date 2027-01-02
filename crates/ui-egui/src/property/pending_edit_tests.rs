//! Typed text in the Properties panel reaches the target it was typed for (review on #347): attribute text is
//! committed when its inspector goes away or the window closes, and a function's unapplied JSON stays with its graph.

use crate::{MaterialCraftApp, UiState};
use craft_ui::shell::embed::CloseDecision;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{By, NodeT as _, Queryable};
use materialcraft_engine::core::{FunctionGraph, NodeId};
use materialcraft_engine::{FunctionGraphTarget, GraphTarget};
use serde_json::json;

/// The Properties panel, run as a frame runs it: the per-frame step, the panel, then the check after drawing.
fn panel(app: MaterialCraftApp) -> Harness<'static, MaterialCraftApp> {
    let mut harness = Harness::builder()
        .with_size(egui::vec2(320.0, 1200.0))
        .with_context_setup(|ctx| {
            MaterialCraftApp::install_headless_runtime(ctx, None).expect("runtime");
        })
        .build_ui_state(
            |ui, app: &mut MaterialCraftApp| {
                crate::edit_commit::step_pending_text(app);
                super::show(app, ui);
                crate::edit_commit::pending_text_drawn(app, ui.ctx());
            },
            app,
        );
    harness.run();
    harness
}

/// A one-line or multi-line text field (a field with `lines` reports the multi-line role).
fn is_text_input(role: Role) -> bool {
    matches!(role, Role::TextInput | Role::MultilineTextInput)
}

/// Types `text` into the text field labelled `label`, without leaving it.
fn type_into(harness: &mut Harness<'static, MaterialCraftApp>, label: &str, text: &str) {
    harness.get_all(By::new().label(label)).find(|node| is_text_input(node.accesskit_node().role())).expect("the field").click();
    harness.run();
    harness.event(egui::Event::Text(text.into()));
    harness.run();
}

#[test]
fn a_folder_description_typed_is_kept_when_another_target_is_inspected() {
    let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), UiState::default());
    let path = app.run("folder.create", json!({"name": "Stuff"})).unwrap()["folder"].as_str().unwrap().to_owned();
    app.inspected_folder = Some((app.session.document_id, path.clone()));
    let mut harness = panel(app);
    type_into(&mut harness, "Description", "Typed");

    // The inspector moves to the graph while the field still has focus: no blur reaches the field.
    harness.state_mut().inspected_folder = None;
    harness.run();

    let app = harness.state();
    assert_eq!(app.session.pkg.folder_descriptions.get(&path).map(String::as_str), Some("Typed"));
    assert!(app.pending_text.is_none());
}

#[test]
fn closing_the_window_commits_a_typed_label_and_asks_to_save() {
    let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), UiState::default());
    app.session.modified = false;
    let mut harness = panel(app);
    type_into(&mut harness, "Label", "Typed");

    let app = harness.state_mut();
    assert_eq!(crate::unsaved::close_requested(app), CloseDecision::Hold, "the typed label makes the package modified");
    assert_eq!(app.session.graph().unwrap().attributes.label, "Typed");
}

#[test]
fn resizing_keeps_the_graph_label_edit_until_tab_moves_to_description() {
    let studio = craft_theme::ThemePair::same(craft_theme::ThemeId::parse("craft.studio").unwrap());
    for theme in [None, Some(studio)] {
        let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), UiState::default());
        app.ui.prefs.appearance.theme = theme;
        let env = crate::appearance::root_env(&app.ui.prefs);
        let mut harness = panel(app);
        craft_ui::shell::embed::before_input(&harness.ctx, |_| craft_ui::runtime::frame::FrameInput::new(env));
        harness.run();
        type_into(&mut harness, "Label", "In progress");

        harness.set_size(egui::vec2(460.0, 1050.0));
        harness.run();
        assert!(harness.get_by_role_and_label(Role::TextInput, "Label").is_focused());
        assert!(harness.state().pending_text.is_some());
        assert!(harness.state().session.graph().unwrap().attributes.label.is_empty());

        harness.key_press(egui::Key::Tab);
        harness.run();
        assert!(harness.get_by_role_and_label(Role::MultilineTextInput, "Description").is_focused());
        assert!(harness.state().pending_text.is_none());
        assert_eq!(harness.state().session.graph().unwrap().attributes.label, "In progress");
    }
}

fn another_draft(app: &mut MaterialCraftApp) -> (GraphTarget, FunctionGraphTarget) {
    let active = GraphTarget::active(&app.session);
    app.run("graph.duplicate", json!({})).unwrap();
    let other = GraphTarget::active(&app.session);
    app.run("graph.open", json!({"graph":active.graph})).unwrap();
    let key = (other, FunctionGraphTarget::Parameter { node: NodeId(1), parameter: "p".into() });
    let draft = super::FunctionDraft::new(&app.session, other, "typed in another graph".into()).unwrap();
    app.function_json.insert(key.clone(), draft);
    key
}

#[test]
fn unapplied_function_json_is_not_shown_in_another_graph() {
    let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), UiState::default());
    another_draft(&mut app);
    let harness = function_card(app);

    let field = harness.get_all(By::new().label("Function JSON")).find(|node| is_text_input(node.accesskit_node().role())).expect("the field");
    let shown = field.accesskit_node().value().unwrap_or_default();
    assert!(!shown.contains("typed in another graph"), "the card shows another graph's draft: {shown}");
}

/// The function card of parameter `p` of node 1 in the active graph, with its text editor open.
fn function_card(app: MaterialCraftApp) -> Harness<'static, MaterialCraftApp> {
    let function = FunctionGraph::default();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(320.0, 1200.0))
        .with_context_setup(|ctx| {
            MaterialCraftApp::install_headless_runtime(ctx, None).expect("runtime");
        })
        .build_ui_state(move |ui, app: &mut MaterialCraftApp| super::function_card::show(app, ui, NodeId(1), "p", &function), app);
    harness.run();
    assert!(harness.query_by_label("Function JSON").is_none());
    harness.get_by_role_and_label(Role::Button, "Edit function as text").click();
    harness.run();
    harness
}

#[test]
fn editing_and_reverting_function_json_keeps_another_graphs_draft() {
    let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), UiState::default());
    let active = GraphTarget::active(&app.session);
    let other = another_draft(&mut app);
    let mut harness = function_card(app);

    type_into(&mut harness, "Function JSON", " ");
    let mine = (active, FunctionGraphTarget::Parameter { node: NodeId(1), parameter: "p".into() });
    assert!(harness.state().function_json.contains_key(&mine), "the shown graph has its own draft");
    assert_eq!(harness.state().function_json[&other].text, "typed in another graph", "typing here keeps the other draft");

    harness.get_by_label("Revert").click();
    harness.run();
    let drafts = &harness.state().function_json;
    assert!(!drafts.contains_key(&mine), "Revert drops the shown draft");
    assert_eq!(drafts[&other].text, "typed in another graph", "Revert keeps the other graph's draft");
}

#[test]
fn renaming_a_folder_in_properties_keeps_the_original_function_draft_after_duplication() {
    use materialcraft_engine::core::Value;

    let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), UiState::default());
    let original = GraphTarget::active(&app.session);
    let graph = app.session.graph_mut().unwrap();
    graph.folder = "Before".into();
    let node = graph.add_node("blur", [0.0; 2]);
    graph.node_mut(node).unwrap().params.insert("p".into(), Value::Function(Box::default()));
    let owner = FunctionGraphTarget::Parameter { node, parameter: "p".into() };
    let draft = super::FunctionDraft::new(&app.session, original, "pending JSON".into()).unwrap();
    app.function_json.insert((original, owner.clone()), draft);

    app.run("folder.attributes", json!({"folder":"Before", "identifier":"After"})).unwrap();
    app.run("graph.duplicate", json!({})).unwrap();
    app.run("graph.open", json!({"graph":original.graph})).unwrap();

    assert_eq!(app.session.graph().unwrap().folder, "After");
    assert_eq!(app.function_json[&(original, owner)].text, "pending JSON");
    assert_eq!(app.function_json.len(), 1);

    let mut harness = Harness::builder()
        .with_size(egui::vec2(320.0, 1200.0))
        .with_context_setup(|ctx| {
            MaterialCraftApp::install_headless_runtime(ctx, None).expect("runtime");
        })
        .build_ui_state(move |ui, app: &mut MaterialCraftApp| super::function_card::show(app, ui, node, "p", &FunctionGraph::default()), app);
    harness.run();
    harness.get_by_role_and_label(Role::Button, "Edit function as text").click();
    harness.run();

    let field = harness.get_all(By::new().label("Function JSON")).find(|node| is_text_input(node.accesskit_node().role())).unwrap();
    assert_eq!(field.accesskit_node().value().as_deref(), Some("pending JSON"));
}

#[test]
fn deleting_a_graph_or_node_releases_its_drafts_without_retargeting_a_survivor() {
    use materialcraft_engine::core::{BaseParameter, Value};

    let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), UiState::default());
    let first = GraphTarget::active(&app.session);
    let graph = app.session.graph_mut().unwrap();
    let node = graph.add_node("blur", [0.0; 2]);
    graph.node_mut(node).unwrap().params.insert("p".into(), Value::Function(Box::default()));
    graph.seed_function = Some(FunctionGraph::default());
    app.run("graph.duplicate", json!({})).unwrap();
    let second = GraphTarget::active(&app.session);
    let node_source = FunctionGraphTarget::Parameter { node, parameter: "p".into() };
    let seed_source = FunctionGraphTarget::GraphBase { parameter: BaseParameter::RandomSeed };
    for (target, text) in [(first, "deleted"), (second, "kept")] {
        for source in [&node_source, &seed_source] {
            let draft = super::FunctionDraft::new(&app.session, target, text.into()).unwrap();
            app.function_json.insert((target, source.clone()), draft);
        }
    }

    app.run("graph.delete", json!({"graph":first.graph})).unwrap();

    let shifted = GraphTarget::active(&app.session);
    assert_ne!(shifted, second);
    assert_eq!(app.function_json.len(), 2);
    for source in [&node_source, &seed_source] {
        assert_eq!(app.function_json[&(shifted, source.clone())].text, "kept");
    }

    app.run("edit.undo", json!({})).unwrap();
    assert_eq!(app.function_json[&(second, node_source.clone())].text, "kept");
    assert!(!app.function_json.contains_key(&(first, seed_source.clone())));
    app.run("edit.redo", json!({})).unwrap();
    app.run("graph.select", json!({"ids":[node.0]})).unwrap();
    app.run("edit.delete", json!({})).unwrap();
    assert!(!app.function_json.contains_key(&(shifted, node_source)));
    assert!(app.function_json.contains_key(&(shifted, seed_source)));

    app.run("graph.seed", json!({"seed":1})).unwrap();
    assert!(app.function_json.is_empty());
}

#[test]
fn a_field_holding_typed_text_lets_the_window_go_idle() {
    let app = MaterialCraftApp::headless(materialcraft_engine::new_session(), UiState::default());
    let mut harness = panel(app);
    // Typing runs the harness until no frame is asked for: a field that asks for every frame never gets there.
    type_into(&mut harness, "Label", "Typed");
    assert!(harness.try_run().is_ok(), "the window keeps repainting while the field is shown");
    assert!(harness.state().pending_text.is_some(), "the text stays held while its field is shown");
}
