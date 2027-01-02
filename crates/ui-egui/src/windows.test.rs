#[cfg(test)]
mod home_modality_tests {
    use std::sync::Arc;

    use craft_host::{PickRequest, ScriptedFiles};
    use egui_kittest::kittest::Queryable as _;

    use crate::{MaterialCraftApp, state::UiState};

    /// Home over a recent package, with a file pick waiting on the user, as the window draws it
    fn home_behind_a_pick() -> (egui_kittest::Harness<'static, MaterialCraftApp>, Arc<ScriptedFiles>) {
        let files = Arc::new(ScriptedFiles::held());
        let mut app = MaterialCraftApp::headless(materialcraft_engine::sample_session(), UiState::default());
        app.host = Arc::new(app.host.with_files(files.clone()));
        app.ui.windows.home = true;
        app.ui.recent.push("recent.sbs".into());
        crate::native_dialogs::ask(&mut app, PickRequest::open("document"), crate::native_dialogs::Then::OpenPackage);
        // Clicks behind the modal can schedule more than the default four repaint steps
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1200.0, 800.0))
            .with_max_steps(16)
            .with_context_setup(|ctx| {
                MaterialCraftApp::install_headless_runtime(ctx, None).expect("runtime");
            })
            .build_ui_state(|ui, app: &mut MaterialCraftApp| crate::windows::show(app, ui), app);
        harness.run();
        (harness, files)
    }

    #[test]
    fn a_sample_tile_and_a_recent_link_wait_behind_a_file_dialog() {
        let (mut harness, files) = home_behind_a_pick();
        let path = harness.state().session.path.clone();

        harness.query_all_by_label_contains("recent.sbs").next().expect("the recent row").click();
        harness.run();

        assert_eq!(harness.state().session.path, path, "the recent package waits behind the pick");
        assert!(harness.state().ui.windows.home);

        let card = crate::template_card::cards().into_iter().find(|card| !matches!(card.id, "empty" | "pbr")).expect("a sample template");
        harness.query_all_by_label_contains(card.label).next().expect("the sample card").click();
        harness.run();

        assert!(!harness.state().ui.windows.new_graph, "the sample waits behind the pick");
        assert!(harness.state().ui.windows.home);
        assert_eq!(files.requests().len(), 1, "Home asked for no second pick");
    }
}

#[cfg(test)]
mod open_guard_tests {
    use crate::{MaterialCraftApp, state::UiState};
    use egui::accesskit::Role;
    use egui_kittest::kittest::Queryable as _;

    fn saved_package(folder: &std::path::Path) -> std::path::PathBuf {
        let path = folder.canonicalize().unwrap().join("Second.mcraft");
        let mut source = MaterialCraftApp::headless(materialcraft_engine::new_session(), UiState::default());
        source.run("file.saveAs", serde_json::json!({"path":path})).unwrap();
        path
    }

    #[test]
    fn finder_refuses_a_directory_without_leaving_home_and_opens_the_next_file() {
        let folder = tempfile::tempdir().unwrap();
        let directory = folder.path().join("First.mcraft");
        std::fs::create_dir(&directory).unwrap();
        let package = saved_package(folder.path());
        let ctx = egui::Context::default();
        let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), UiState::default());
        app.ui.windows.home = true;

        crate::windows::os_request(&mut app, &ctx, craft_platform::open::Intake::Open(vec![directory.clone()]));

        assert!(app.ui.windows.home);
        assert!(app.toasts.iter().any(|toast| toast.error && toast.text.contains("First.mcraft")));
        assert!(app.ui.recent.is_empty());

        crate::windows::os_request(&mut app, &ctx, craft_platform::open::Intake::Open(vec![directory, package.clone()]));

        assert_eq!(app.session.path.as_deref(), package.to_str());
        assert!(!app.ui.windows.home);
        assert_eq!(app.ui.recent, [package.to_str().unwrap()]);
    }

    #[test]
    fn finder_opens_a_package_at_startup_and_again_after_closing_it() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().canonicalize().unwrap().join("Brick wall.mcraft");
        let mut source = MaterialCraftApp::headless(materialcraft_engine::new_session(), UiState::default());
        source.run("graph.node.add", serde_json::json!({"def":"uniform"})).unwrap();
        source.run("file.saveAs", serde_json::json!({"path":path})).unwrap();

        let (intake, sender) = craft_platform::open::FileIntake::new(craft_host::Wake::none());
        sender.open(vec![path.clone()]);
        let ctx = egui::Context::default();
        MaterialCraftApp::install_headless_runtime(&ctx, None).unwrap();
        let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), UiState::default());
        app.ui.windows.home = true;
        app.os_requests = Some(intake);
        app.step(&ctx);

        assert!(!app.ui.windows.home);
        assert_eq!(app.session.path.as_deref(), path.to_str());
        assert_eq!(app.ui.recent.first().map(String::as_str), path.to_str());
        assert_eq!(app.session.graph().unwrap().nodes.len(), source.session.graph().unwrap().nodes.len());

        app.run("package.close", serde_json::json!({})).unwrap();
        let original = app.session.document_id;
        app.session.modified = true;
        app.ui.windows.preferences = true;
        sender.open(vec![path.clone()]);
        app.step(&ctx);
        assert_eq!(app.session.document_id, original, "a modal keeps its document");

        app.ui.windows.preferences = false;
        app.step(&ctx);
        assert_eq!(app.session.path.as_deref(), path.to_str());
        assert!(app.session.open_packages().iter().any(|&(id, _, _, modified)| id == original && modified));
    }

    #[test]
    fn os_quit_requests_a_window_close_and_preserves_unsaved_work() {
        let (intake, sender) = craft_platform::open::FileIntake::new(craft_host::Wake::none());
        let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), UiState::default());
        app.os_requests = Some(intake);
        app.session.modified = true;
        let mut harness = egui_kittest::Harness::builder().build_eframe(|cc| {
            MaterialCraftApp::install_headless_runtime(&cc.egui_ctx, None).unwrap();
            app
        });

        sender.quit();
        harness.step();
        let root = egui::ViewportId::ROOT;
        assert!(harness.output().viewport_output[&root].commands.contains(&egui::ViewportCommand::Close));

        harness.input_mut().viewports.get_mut(&root).unwrap().events.push(egui::ViewportEvent::Close);
        harness.step();
        assert_eq!(crate::unsaved::held(harness.state()), Some(&crate::unsaved::Guarded::Quit));
        assert!(!harness.state().quit_confirmed);

        let folder = tempfile::tempdir().unwrap();
        let path = saved_package(folder.path());
        let original = harness.state().session.document_id;
        sender.quit();
        sender.open(vec![path.clone()]);
        harness.step();
        assert_eq!(harness.state().session.document_id, original);
        harness.get_by_role_and_label(Role::AlertDialog, "Unsaved Changes").get_by_role_and_label(Role::Button, "Cancel");

        harness.key_press(egui::Key::Escape);
        for _ in 0..4 {
            harness.step();
            assert!(!harness.output().viewport_output[&root].commands.contains(&egui::ViewportCommand::Close), "Cancel must dismiss both Quit requests");
        }

        assert!(crate::unsaved::held(harness.state()).is_none());
        assert_eq!(harness.state().session.path.as_deref(), path.to_str());
        assert!(harness.state().session.open_packages().iter().any(|&(id, _, _, dirty)| id == original && dirty));

        sender.quit();
        harness.step();
        assert!(harness.output().viewport_output[&root].commands.contains(&egui::ViewportCommand::Close));
    }

    #[test]
    fn os_quit_during_save_is_not_replayed_when_the_picker_returns_cancel() {
        let files = std::sync::Arc::new(craft_host::ScriptedFiles::held());
        let (intake, sender) = craft_platform::open::FileIntake::new(craft_host::Wake::none());
        let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), UiState::default());
        app.host = std::sync::Arc::new(app.host.with_files(files.clone()));
        app.os_requests = Some(intake);
        app.session.modified = true;
        let mut harness = egui_kittest::Harness::builder().build_eframe(|cc| {
            MaterialCraftApp::install_headless_runtime(&cc.egui_ctx, None).unwrap();
            app
        });
        crate::unsaved::guard(harness.state_mut(), crate::unsaved::Guarded::Quit);
        harness.run_steps(3);
        harness.get_by_role_and_label(Role::AlertDialog, "Unsaved Changes").get_by_role_and_label(Role::Button, "Save").click();
        harness.run_steps(3);
        assert!(crate::unsaved::saving(harness.state()));

        sender.quit();
        assert!(files.answer(craft_host::Picked::Cancelled).is_some());
        harness.step();

        assert!(crate::unsaved::held(harness.state()).is_none());
        assert!(harness.state().session.modified);
        assert!(!harness.output().viewport_output[&egui::ViewportId::ROOT].commands.contains(&egui::ViewportCommand::Close));
    }

    #[test]
    fn os_quit_buffered_behind_preferences_does_not_reopen_prompt_after_cancel() {
        let folder = tempfile::tempdir().unwrap();
        let path = saved_package(folder.path());
        let (intake, sender) = craft_platform::open::FileIntake::new(craft_host::Wake::none());
        let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), UiState::default());
        app.os_requests = Some(intake);
        app.session.modified = true;
        app.ui.windows.preferences = true;
        let original = app.session.document_id;
        let mut harness = egui_kittest::Harness::builder().build_eframe(|cc| {
            MaterialCraftApp::install_headless_runtime(&cc.egui_ctx, None).unwrap();
            app
        });

        let root = egui::ViewportId::ROOT;
        sender.quit();
        sender.open(vec![path.clone()]);
        harness.step();
        assert!(!harness.output().viewport_output[&root].commands.contains(&egui::ViewportCommand::Close));
        assert_eq!(harness.state().session.document_id, original);

        harness.input_mut().viewports.get_mut(&root).unwrap().events.push(egui::ViewportEvent::Close);
        harness.step();
        assert_eq!(crate::unsaved::held(harness.state()), Some(&crate::unsaved::Guarded::Quit));
        harness.get_by_role_and_label(Role::AlertDialog, "Unsaved Changes").get_by_role_and_label(Role::Button, "Cancel");

        harness.key_press(egui::Key::Escape);
        harness.step();
        assert!(crate::unsaved::held(harness.state()).is_none());

        harness.state_mut().ui.windows.preferences = false;
        for _ in 0..4 {
            harness.step();
            assert!(
                !harness.output().viewport_output[&root].commands.contains(&egui::ViewportCommand::Close),
                "Cancel must discard a Quit buffered while Preferences was open"
            );
        }

        assert!(crate::unsaved::held(harness.state()).is_none());
        assert_eq!(harness.state().session.path.as_deref(), path.to_str());
        assert!(harness.state().session.open_packages().iter().any(|&(id, _, _, dirty)| id == original && dirty));
    }

    #[test]
    fn startup_shows_import_warnings_even_when_the_project_has_no_writable_path() {
        let mut session = materialcraft_engine::new_session();
        session.load_warnings.push("Missing linked graph".into());
        let app = MaterialCraftApp::headless(session, UiState::default());

        assert!(app.ui.dock.is_open(crate::docking::Panel::Console));
        assert!(app.toasts.iter().any(|toast| !toast.error));
    }

    #[test]
    fn only_real_import_warnings_bring_the_console_forward() {
        let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), UiState::default());
        let count = app.toasts.len();

        crate::windows::after_open(&mut app);
        assert_eq!(app.toasts.len(), count);

        app.session.load_warnings.push("Unresolved graph".into());
        crate::windows::after_open(&mut app);

        assert!(app.ui.dock.is_open(crate::docking::Panel::Console));
        assert!(app.toasts.len() > count);
    }

    #[test]
    fn a_failed_open_keeps_unsaved_work_without_a_discard_prompt() {
        let mut s = materialcraft_engine::sample_session();
        s.modified = true;
        let mut app = MaterialCraftApp::headless(s, UiState::default());
        let before = app.session.pkg.clone();
        crate::windows::open_path(&mut app, "does-not-exist.sbs");
        assert!(app.unsaved.is_none());
        assert!(app.toasts.iter().any(|toast| toast.error));
        assert_eq!(app.session.pkg, before);
        assert!(app.session.modified);
    }

    #[test]
    fn opening_a_path_over_a_clean_package_goes_straight_to_open() {
        let mut s = materialcraft_engine::sample_session();
        s.modified = false;
        let mut app = MaterialCraftApp::headless(s, UiState::default());
        crate::windows::open_path(&mut app, "does-not-exist.sbs");
        assert!(app.unsaved.is_none());
        assert!(app.toasts.iter().any(|toast| toast.error), "the open was attempted and its error reported");
    }
}

#[cfg(test)]
mod import_tests {
    use crate::{MaterialCraftApp, state::UiState};
    use materialcraft_engine::formats::{Depth, encode};
    use materialcraft_engine::image::{Image, Kind};

    #[test]
    fn importing_a_bitmap_file_is_one_undo_entry() {
        let png = encode(&Image::filled(4, 4, Kind::Color, [0.5, 0.2, 0.1, 1.0]), "png", Depth::U8, true).unwrap();
        let path = std::env::temp_dir().join(format!("mc-import-{}.png", std::process::id()));
        std::fs::write(&path, png).unwrap();
        let mut app = MaterialCraftApp::headless(materialcraft_engine::sample_session(), UiState::default());
        let base = app.session.history().len();
        crate::graph::import_bitmap_file(&mut app, &path.display().to_string());
        std::fs::remove_file(&path).ok();
        assert_eq!(app.session.history().len(), base + 1, "history: {:?}", app.session.history());
        assert_eq!(app.session.history().last().map(String::as_str), Some("Import bitmap"));
        app.session.undo();
        assert_eq!(app.session.history().len(), base);
    }
}

#[test]
fn project_dialogs_offer_separate_formats_and_import_filters_show_full_names() {
    use super::{package_filters, resource_filters};
    fn extensions(filters: &[(&'static str, &'static [&'static str])]) -> Vec<&'static str> {
        filters.iter().flat_map(|(_, extensions)| extensions.iter().copied()).collect()
    }
    let saved = package_filters(false);

    assert!(saved.iter().all(|(_, extensions)| !extensions.contains(&"mcmat")), "a package is not saved as a portable material");
    assert!(extensions(&saved).contains(&"sbs") && extensions(&saved).contains(&"mcraft"));
    assert_eq!(saved.first().map(|(_, extensions)| *extensions), Some(&["mcraft"][..]), "Save offers a MaterialCraft project first");

    let opened = package_filters(true);
    let (_, all) = opened[0];

    assert!(extensions(&opened[1..]).iter().all(|extension| all.contains(extension)), "the first entry opens every format");
    assert_eq!(all.first(), Some(&"mcraft"));
    assert_eq!(opened[1].1, saved[0].1, "the first individual Open format matches Save");
    assert!(opened.last().is_some_and(|(_, extensions)| extensions.contains(&"mcmat")));

    let bitmap = resource_filters(false);
    let vector = resource_filters(true);

    for (label, extensions) in bitmap.iter().chain(&vector) {
        assert!(extensions.iter().all(|extension| label.contains(&format!("*.{extension}"))), "{label}");
    }
    assert_ne!(bitmap, vector);
}
