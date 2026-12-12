//! Edit ▸ Preferences: edits stay in the draft until Apply or OK, and the node creation shortcuts they set

use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{By, Queryable};
use materialcraft_ui_egui::{MaterialCraftApp, UiState};

fn app() -> MaterialCraftApp {
    let mut app = MaterialCraftApp::headless(materialcraft_engine::sample_session(), UiState::default());
    app.ui.windows.home = false;
    app
}

/// The window alone over the installed runtime; it is drawn while `ui.windows.preferences` is set, as the app's
/// window dispatcher does.
fn window_harness(app: MaterialCraftApp) -> Harness<'static, MaterialCraftApp> {
    let mut harness = Harness::builder()
        .with_size(vec2(1600.0, 960.0))
        .with_pixels_per_point(1.0)
        .with_context_setup(|ctx| {
            MaterialCraftApp::install_headless_runtime(ctx, None).expect("runtime");
        })
        .build_ui_state(
            |ui, app: &mut MaterialCraftApp| {
                if app.ui.windows.preferences {
                    materialcraft_ui_egui::preferences::show(app, ui);
                }
            },
            app,
        );
    harness.run_steps(4);
    harness
}

/// The whole app, for a test whose keys run app commands.
fn app_harness(app: MaterialCraftApp) -> Harness<'static, MaterialCraftApp> {
    let mut harness = Harness::builder().with_size(vec2(1600.0, 960.0)).with_pixels_per_point(1.0).build_eframe(|cc| {
        MaterialCraftApp::install_headless_runtime(&cc.egui_ctx, None).expect("runtime");
        app
    });
    harness.run_steps(6);
    harness
}

fn open(harness: &mut Harness<'static, MaterialCraftApp>) {
    harness.state_mut().ui.windows.preferences = true;
    harness.run_steps(4);
}

fn click(harness: &mut Harness<'static, MaterialCraftApp>, role: Role, label: &str) {
    harness.get(By::new().role(role).label(label)).click();
    harness.run_steps(4);
}

/// Types `text` over the number field named `label` and commits it by moving the focus on with Tab (Enter would also
/// press the window's default button).
fn type_number(harness: &mut Harness<'static, MaterialCraftApp>, label: &str, text: &str) {
    harness.get(By::new().role(Role::SpinButton).label(label)).click();
    harness.step();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.event(Event::Text(text.into()));
    harness.key_press(Key::Tab);
    harness.run_steps(4);
}

/// Picks `option` on the choice row named `row`, a segment or an entry of its drop-down.
#[test]
fn draft_limits_preserve_recents_and_undo_until_applied() {
    let mut harness = window_harness(app());
    for _ in 0..3 {
        harness.state_mut().run("graph.node.add", serde_json::json!({"def": "uniform"})).unwrap();
    }
    for path in ["first.sbs", "second.sbs", "third.sbs"] {
        harness.state_mut().ui.add_recent(path);
    }
    let history = harness.state().session.history();
    let undo_limit = harness.state().session.history_prefs.undo_limit;
    open(&mut harness);
    type_number(&mut harness, "Undo history (steps)", "1");
    type_number(&mut harness, "Recent packages list contains", "1");
    assert_eq!(harness.state().session.history(), history, "an edit reached the session before Apply");
    assert_eq!(harness.state().ui.recent.len(), 3, "an edit trimmed the recent list before Apply");

    click(&mut harness, Role::Button, "Cancel");
    assert_eq!(harness.state().session.history(), history);
    assert_eq!(harness.state().session.history_prefs.undo_limit, undo_limit);
    assert_eq!(harness.state().ui.recent.len(), 3);

    open(&mut harness);
    type_number(&mut harness, "Undo history (steps)", "1");
    type_number(&mut harness, "Recent packages list contains", "1");
    click(&mut harness, Role::Button, "Apply");
    assert_eq!(harness.state().session.history_prefs.undo_limit, 1);
    assert_eq!(harness.state().ui.recent, ["third.sbs"]);
}

#[test]
fn draft_cook_cache_budget_reaches_the_session_only_on_apply_or_ok() {
    let mut harness = window_harness(app());
    let initial = harness.state().session.cook_resources.cache_mib;
    assert_ne!(initial, 1024, "the trial picks a size the session does not have");
    open(&mut harness);
    type_number(&mut harness, "Cook cache limit (MiB, 0 = off)", "1024");
    assert_eq!(harness.state().session.cook_resources.cache_mib, initial, "the pick reached the session before Apply");
    click(&mut harness, Role::Button, "Cancel");
    assert_eq!(harness.state().session.cook_resources.cache_mib, initial);

    open(&mut harness);
    type_number(&mut harness, "Cook cache limit (MiB, 0 = off)", "1024");
    click(&mut harness, Role::Button, "Apply");
    assert_eq!(harness.state().session.cook_resources.cache_mib, 1024);

    type_number(&mut harness, "Cook cache limit (MiB, 0 = off)", "0");
    assert_eq!(harness.state().session.cook_resources.cache_mib, 1024, "a second pick reached the session before OK");
    click(&mut harness, Role::Button, "OK");
    assert_eq!(harness.state().session.cook_resources.cache_mib, 0);
}

/// board-q151: in the whole app, Enter in a Preferences number field commits the typed value into the draft and the
/// window stays open, as production's windows never closed on Enter.
#[test]
fn enter_in_a_number_field_commits_and_keeps_preferences_open() {
    let mut harness = app_harness(app());
    let before = harness.state().session.history_prefs.undo_limit;
    let typed = if before == 7 { "8" } else { "7" };
    open(&mut harness);
    harness.get(By::new().role(Role::SpinButton).label("Undo history (steps)")).click();
    harness.step();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.event(Event::Text(typed.into()));
    harness.key_press(Key::Enter);
    harness.run_steps(4);
    assert!(harness.state().ui.windows.preferences, "Enter in the number field closed Preferences");
    assert_eq!(harness.state().session.history_prefs.undo_limit, before, "Enter applied the draft");
    click(&mut harness, Role::Button, "Apply");
    assert_eq!(harness.state().session.history_prefs.undo_limit.to_string(), typed, "Enter committed the typed value to the draft");
}

/// The applied node creation shortcuts, as (command key, binding texts).
fn node_overrides(harness: &Harness<'static, MaterialCraftApp>) -> Vec<(String, Vec<String>)> {
    harness.state().ui.shortcut_overrides.iter().filter(|(key, _)| key.starts_with("node.add.")).map(|(key, texts)| (key.to_owned(), texts.to_vec())).collect()
}

#[test]
fn a_shortcut_is_captured_refused_when_taken_and_adds_its_node_over_the_graph() {
    let mut harness = app_harness(app());
    harness.state_mut().ui.preferences_page = "shortcuts".into();
    open(&mut harness);

    click(&mut harness, Role::Button, "Shortcut for Blur");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::S);
    harness.run_steps(3);
    // The app hands its toasts to the notice center each frame, which shows the refusal
    assert!(harness.query_all_by_label_contains("is already the shortcut of").next().is_some(), "a chord an app command holds is refused with an error notice");
    assert!(node_overrides(&harness).is_empty(), "the refused chord is not taken");

    click(&mut harness, Role::Button, "Shortcut for Blur");
    harness.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::B);
    harness.run_steps(3);
    assert!(node_overrides(&harness).is_empty(), "the shortcut stays in the draft until OK");

    // The same keys on another entry move the shortcut there; the search brings it into view
    harness.get(By::new().label("Search")).click();
    harness.step();
    harness.event(Event::Text("levels".into()));
    harness.run_steps(3);
    click(&mut harness, Role::Button, "Shortcut for Levels");
    harness.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::B);
    harness.run_steps(3);
    click(&mut harness, Role::Button, "OK");

    let applied = node_overrides(&harness);
    assert_eq!(applied.len(), 1, "the chord moved, so one node shortcut remains, not one per entry: {applied:?}");
    assert!(applied[0].0.ends_with("levels"), "the chord belongs to Levels: {applied:?}");
    assert!(!applied[0].1.is_empty());

    let nodes = harness.state().session.graph().unwrap().nodes.len();
    let blank = harness.state().graph.view.left_bottom() + vec2(12.0, -12.0);
    harness.hover_at(blank);
    for pressed in [true, false] {
        harness.event(Event::PointerButton { pos: blank, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
        harness.step();
    }
    harness.run_steps(2);
    harness.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::B);
    harness.run_steps(3);
    let graph = harness.state().session.graph().unwrap();
    assert_eq!(graph.nodes.len(), nodes + 1, "the keys over the focused graph add a node");
    assert_eq!(graph.nodes.last().unwrap().def, "levels");
}

/// q162: F6 moves to the next pane by default, but a node shortcut on F6 in the user's overrides (an old node map
/// migrates there) takes the key: F6 over the focused graph adds the node and leaves the keyboard on the graph.
#[test]
fn a_users_f6_node_shortcut_wins_over_the_pane_move() {
    let mut app = app();
    let library = std::sync::Arc::clone(&app.session.library);
    let blur = library.entries(&library.packages).into_iter().find(|entry| entry.label == "Blur" && entry.missing.is_none()).expect("the library lists Blur");
    app.ui.shortcut_overrides.insert(format!("node.add.{}", blur.id), vec!["F6".to_owned()]);
    app.apply_prefs();
    let mut harness = app_harness(app);

    let nodes = harness.state().session.graph().unwrap().nodes.len();
    let blank = harness.state().graph.view.left_bottom() + vec2(12.0, -12.0);
    harness.hover_at(blank);
    for pressed in [true, false] {
        harness.event(Event::PointerButton { pos: blank, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
        harness.step();
    }
    harness.run_steps(2);
    let focused = harness.ctx.memory(|memory| memory.focused());
    assert!(focused.is_some(), "a press on the graph gives it the keyboard");
    harness.key_press(Key::F6);
    harness.run_steps(3);
    let graph = harness.state().session.graph().unwrap();
    assert_eq!(graph.nodes.len(), nodes + 1, "F6 over the focused graph adds the node");
    assert_eq!(graph.nodes.last().unwrap().def, "blur");
    assert_eq!(harness.ctx.memory(|memory| memory.focused()), focused, "F6 moved no pane");
}

/// Apply commits only what the user changed: a grid size a command set while the window was open stays.
#[test]
fn apply_keeps_a_preference_a_command_changed_while_open() {
    let mut harness = window_harness(app());
    let initial = harness.state().session.cook_resources.cache_mib;
    assert_ne!(harness.state().ui.prefs.grid_size, 48, "the trial sets a size the preferences do not have");
    open(&mut harness);
    type_number(&mut harness, "Cook cache limit (MiB, 0 = off)", "1024");
    harness.state_mut().run("graph.grid.size", serde_json::json!({"size": 48})).unwrap();
    assert_eq!(harness.state().ui.prefs.grid_size, 48, "the command set the committed size");
    click(&mut harness, Role::Button, "Apply");
    assert_ne!(harness.state().session.cook_resources.cache_mib, initial, "the user's edit applied");
    assert_eq!(harness.state().ui.prefs.grid_size, 48, "Apply put back the grid size the window opened with");
    assert_eq!(harness.state().session.grid_size, 48);
}

/// `ui.set` on another field keeps the open window's staged edit, and closing the window through it drops the edit.
#[test]
fn ui_set_keeps_the_open_preferences_draft() {
    let mut harness = window_harness(app());
    let ctx = egui::Context::default();
    let set = |harness: &mut Harness<'static, MaterialCraftApp>, patch: serde_json::Value| {
        let reply = materialcraft_ui_egui::control::handle(harness.state_mut(), &ctx, "ui.set", &patch);
        assert!(reply.get("error").is_none(), "{reply}");
        harness.run_steps(4);
    };
    open(&mut harness);
    type_number(&mut harness, "Cook cache limit (MiB, 0 = off)", "1024");
    set(&mut harness, serde_json::json!({"preferencesPage": "graph"}));
    set(&mut harness, serde_json::json!({"preferencesPage": "general"}));
    click(&mut harness, Role::Button, "Apply");
    assert_eq!(harness.state().session.cook_resources.cache_mib, 1024, "the staged pick survived the patches");

    type_number(&mut harness, "Cook cache limit (MiB, 0 = off)", "0");
    set(&mut harness, serde_json::json!({"windows": {"preferences": false}}));
    open(&mut harness);
    click(&mut harness, Role::Button, "OK");
    assert_eq!(harness.state().session.cook_resources.cache_mib, 1024, "closing through ui.set dropped the staged pick");
}
