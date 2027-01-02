use super::*;
use crate::state::UiState;
use materialcraft_engine::sample_session;
use std::cell::Cell;
use std::rc::Rc;

/// The desktop app's exit hook runs in `on_exit`, the one exit path macOS has (its quit ends the
/// process before `run_native` returns), and only once.
#[test]
fn leaving_runs_the_exit_hook_once() {
    let runs = Rc::new(Cell::new(0));
    let counted = runs.clone();
    let mut app = MaterialCraftApp::headless(sample_session(), UiState::default());
    app.at_exit = Some(Box::new(move || counted.set(counted.get() + 1)));
    eframe::App::on_exit(&mut app);
    assert_eq!(runs.get(), 1);
    eframe::App::on_exit(&mut app);
    assert_eq!(runs.get(), 1, "a second exit must not run the hook again");
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn file_requests_wake_the_window_without_keeping_its_context_alive() {
    use std::sync::atomic::{AtomicBool, Ordering};

    // Finish indexing before the font worker can hold this context for a repaint
    let _ = craft_ui::fonts::system_ui_face();
    let wake = Arc::new(AtomicBool::new(false));
    let observed = Arc::clone(&wake);
    let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
    let options = StartOptions { settings: craft_settings::Location::Memory, ..Default::default() };
    let mut app = MaterialCraftApp::new(&cc, materialcraft_engine::new_session(), options);
    eframe::App::raw_input_hook(&mut app, &cc.egui_ctx, &mut egui::RawInput::default());
    cc.egui_ctx.set_repaint_observer(move |_| observed.store(true, Ordering::Relaxed));

    // Queue a pick without pumping the native dialog
    let ticket = app.host.files().pick(craft_host::PickRequest::open("document"));
    assert!(wake.load(Ordering::Relaxed));
    app.host.files().forget(ticket);

    let probe = Arc::downgrade(&wake);
    drop(wake);
    drop(app);
    drop(cc);
    assert!(probe.upgrade().is_none(), "the window still owns its repaint observer");
}
