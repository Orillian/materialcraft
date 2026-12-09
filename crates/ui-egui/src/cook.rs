//! Background cooking: when the open graph changes, a worker thread cooks a snapshot of the
//! package through the shared cache while the UI keeps drawing the previous results

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{Receiver, TryRecvError};

use materialcraft_engine::PreviewCook;
use materialcraft_engine::eval::{Cooked, NodeResult};

use crate::MaterialCraftApp;

/// Run `f`, turning a panic into an error naming `what`, so one bad node or command can't take
/// the app (and unsaved work) down
pub fn guard<T>(what: &str, f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|p| {
        let msg = p
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| p.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown panic payload".to_string());
        Err(format!("internal error in {what}: {msg}"))
    })
}

/// Run an engine command; a panic inside it becomes an error reply (the session is kept)
pub fn execute_guarded(session: &mut materialcraft_engine::Session, id: &str, params: &serde_json::Value) -> Result<serde_json::Value, String> {
    guard(&format!("command `{id}`"), || materialcraft_engine::execute(session, id, params).map_err(|e| e.to_string()))
}

/// A cook that crashed or died: every node of the open graph shows the error instead of stale
/// previews, and the user sees a toast
fn report_failure(app: &mut MaterialCraftApp, msg: String) {
    let ids: Vec<_> = app.session.graph().map(|g| g.nodes.iter().map(|n| n.id).collect()).unwrap_or_default();
    let mut cooked = Cooked::default();
    for id in ids {
        cooked.nodes.insert(
            id,
            NodeResult {
                base: Default::default(),
                base_values: Default::default(),
                parameters: Default::default(),
                outputs: Default::default(),
                output_bases: None,
                error: Some(msg.clone()),
                ms: 0.0,
                key: 0,
                cached: false,
                gpu: None,
            },
        );
    }
    app.session.accept_preview(PreviewCook { graph: app.session.graph, cooked, ..Default::default() });
    app.toast(msg, true);
}

#[derive(Default)]
pub struct Cooker {
    #[cfg(target_arch = "wasm32")]
    web_task: Option<std::pin::Pin<Box<dyn std::future::Future<Output = ()>>>>,
    rx: Option<Receiver<Result<PreviewCook, String>>>,
    progress: Option<crate::cook_progress::CookProgress>,
    /// Stops the running cook between nodes once its result is stale
    #[cfg(not(target_arch = "wasm32"))]
    cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// When the running cook started (app seconds)
    pub started: Option<f64>,
    /// `Session::cook_epoch` when the running cook started
    epoch: u64,
    /// Tools ▸ Suspend engine: nothing cooks until it is resumed
    pub suspended: bool,
    /// `busy` reports true while this is set (`ui.set {cookHold}`), so thumbnails hold too.
    pub hold: bool,
    /// Tools ▸ Cancel rendering stopped the running cook: it does not start again until the next edit
    stopped_by_user: bool,
    /// The retained preview cannot supply parameter values at this epoch
    cancelled_preview_epoch: Option<u64>,
}

impl Cooker {
    /// A cook is running, or a capture holds the Computing state (`hold`).
    pub fn busy(&self) -> bool {
        self.rx.is_some() || self.hold
    }

    /// A cook worker is running: what Cancel rendering stops. The capture `hold` is not one.
    pub fn running(&self) -> bool {
        self.rx.is_some()
    }

    /// A worker channel with no worker behind it, for tests: the cook reads as running while the returned sender lives.
    #[cfg(test)]
    pub(crate) fn hold_worker(&mut self) -> std::sync::mpsc::Sender<Result<PreviewCook, String>> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.rx = Some(rx);
        tx
    }

    /// Ask the running cook to stop between nodes
    fn stop(&self) {
        if let Some(progress) = &self.progress {
            progress.screen_cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(flag) = &self.cancel {
            flag.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

/// Completed nodes may supply display pixels only while the worker still owns this document revision.
pub(crate) fn progress(app: &MaterialCraftApp) -> Option<&crate::cook_progress::CookProgress> {
    if app.session.dirty || app.cooker.suspended || app.cooker.stopped_by_user || app.cooker.epoch != app.session.cook_epoch {
        return None;
    }
    app.cooker.progress.as_ref().filter(|p| p.document == app.session.document_id && p.graph == app.session.graph)
}

pub(crate) fn display_node(app: &MaterialCraftApp, id: materialcraft_engine::core::NodeId) -> Option<&NodeResult> {
    progress(app).and_then(|preview| preview.pictures.get(&id)).or_else(|| app.session.cooked.nodes.get(&id))
}

pub(crate) fn preview_ready(app: &MaterialCraftApp) -> bool {
    !app.session.dirty && !app.cooker.busy() && app.cooker.cancelled_preview_epoch != Some(app.session.cook_epoch)
}

/// Tools ▸ Cancel rendering: stop the running cook; the next edit cooks again
pub fn cancel(app: &mut MaterialCraftApp) {
    if !app.cooker.running() {
        return;
    }

    app.cooker.stop();
    app.cooker.stopped_by_user = true;
    app.cooker.cancelled_preview_epoch = Some(app.session.cook_epoch);
    app.session.dirty = false;
}

/// Tools ▸ Suspend engine: stop cooking until it is chosen again, then cook what changed meanwhile
pub fn toggle_suspended(app: &mut MaterialCraftApp) {
    app.cooker.suspended = !app.cooker.suspended;
    if app.cooker.suspended {
        app.cooker.stop();
    } else {
        app.session.dirty = true;
    }
}

/// Collect a finished cook and start the next one if the graph changed
pub fn drive(app: &mut MaterialCraftApp, ctx: &egui::Context) {
    let obsolete = app.session.dirty || app.cooker.suspended || app.cooker.stopped_by_user || app.session.cook_epoch != app.cooker.epoch;
    if app.cooker.running() && obsolete {
        app.cooker.stop();
        app.cooker.progress = None;
    }
    #[cfg(target_arch = "wasm32")]
    if let Some(task) = &mut app.cooker.web_task {
        if obsolete {
            app.cooker.web_task = None;
        } else if task.as_mut().poll(&mut std::task::Context::from_waker(std::task::Waker::noop())).is_pending() {
            ctx.request_repaint();
        } else {
            app.cooker.web_task = None;
        }
    }
    if let Some(progress) = &mut app.cooker.progress {
        progress.collect();
    }
    if let Some(rx) = &app.cooker.rx {
        match rx.try_recv() {
            Ok(result) => {
                let stopped_by_user = std::mem::take(&mut app.cooker.stopped_by_user);
                app.cooker.rx = None;
                app.cooker.progress = None;
                app.cooker.started = None;
                #[cfg(not(target_arch = "wasm32"))]
                {
                    app.cooker.cancel = None;
                }
                match result {
                    _ if stopped_by_user => {}

                    // Partial results are discarded so the previous preview stays visible
                    Ok(c) if c.cancelled() => {
                        if app.cooker.epoch == app.session.cook_epoch {
                            app.session.dirty = true;
                        }
                    }
                    Ok(c) => {
                        if !app.cooker.suspended && !app.session.dirty && app.cooker.epoch == app.session.cook_epoch && c.graph == app.session.graph {
                            app.session.accept_preview(c);
                            app.cooker.cancelled_preview_epoch = None;
                        }
                    }
                    Err(msg) if !app.cooker.suspended && !app.session.dirty && app.cooker.epoch == app.session.cook_epoch => report_failure(app, msg),
                    Err(_) => {}
                }
                ctx.request_repaint();
            }
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                let stopped_by_user = std::mem::take(&mut app.cooker.stopped_by_user);
                app.cooker.rx = None;
                app.cooker.progress = None;
                app.cooker.started = None;
                if !stopped_by_user && !app.cooker.suspended && !app.session.dirty && app.cooker.epoch == app.session.cook_epoch {
                    report_failure(app, "the cook worker stopped unexpectedly".into());
                }
                #[cfg(not(target_arch = "wasm32"))]
                {
                    app.cooker.cancel = None;
                }
            }
        }
    }

    if app.session.dirty && !app.cooker.suspended {
        start(app, ctx);
        ctx.request_repaint();
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn start(app: &mut MaterialCraftApp, ctx: &egui::Context) {
    let screen = crate::screen_preview::Request::for_resize(app);
    let now = ctx.input(|i| i.time);
    let s = &mut app.session;
    s.dirty = false;
    let pkg = s.pkg.clone();
    let gi = s.graph;
    let environment = s.environment;
    let materials = s.material_preview.graphs();
    let sampling = s.preview_sampling();
    let cache = s.cache.clone();
    let blur_executor = s.blur_executor.clone();
    let epoch = s.cook_epoch;
    let dec = s.resource_decoder();
    let focus = s.view2d_target().map(|(id, _)| id);
    let mut visible: std::collections::HashSet<_> = app.graph.rects.iter().filter(|(_, rect)| app.graph.view.intersects(*rect)).map(|(id, _)| *id).collect();
    visible.extend(focus);
    if let [selected] = s.selection.as_slice() {
        visible.insert(*selected);
    }
    let previous_ms = s.cooked.node_times();
    let (total, size) = s.graph().map_or((0, [0; 2]), |graph| (graph.nodes.len(), graph.parent_size_px()));
    let (screen_pictures, screen_rx) = std::sync::mpsc::channel();
    let screen_cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_screen = screen_cancel.clone();
    let (pictures, incoming) = std::sync::mpsc::channel();
    let completed = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let done = completed.clone();
    let gpu_operations = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let gpu_count = gpu_operations.clone();
    let repaint_pending = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let pending = repaint_pending.clone();
    let wake = ctx.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let thread_flag = flag.clone();
    use materialcraft_engine::eval::Options;
    let spawned = std::thread::Builder::new().name("materialcraft-cook".into()).spawn(move || {
        let mut opts = Options::new(&dec);
        let finished = |id, result: &NodeResult| {
            if thread_flag.load(std::sync::atomic::Ordering::Relaxed) {
                return;
            }
            done.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if focus == Some(id) {
                stop_screen.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            if visible.contains(&id) {
                let _ = pictures.send((id, result.clone()));
            }
            if !pending.swap(true, std::sync::atomic::Ordering::AcqRel) {
                // Coalesce progress notifications until the editor has collected them.
                wake.request_repaint_after(std::time::Duration::from_millis(16));
            }
        };
        let observer = materialcraft_engine::eval::CookObserver { focus, previous_ms, finished: &finished };
        opts.observer = Some(&observer);
        opts.gpu_progress = Some(&gpu_count);
        opts.blur_executor = blur_executor.as_deref();
        opts.environment = environment;
        opts.cancel = Some(&thread_flag);
        let publish_screen = |picture| {
            let _ = screen_pictures.send(picture);
            wake.request_repaint();
        };
        let cooked = guard("cook", || {
            Ok(crate::screen_preview::during_cook(screen, &pkg, gi, &opts, &stop_screen, &publish_screen, || {
                PreviewCook::with_previous(&pkg, gi, &materials, &opts, &cache, &sampling)
            }))
        });
        let _ = tx.send(cooked);
        wake.request_repaint();
    });
    match spawned {
        Ok(_) => {
            app.cooker.progress = Some(crate::cook_progress::CookProgress {
                document: s.document_id,
                graph: gi,
                size,
                total,
                completed,
                gpu_operations,
                repaint_pending,
                incoming,
                screen: None,
                screen_rx,
                screen_cancel,
                pictures: Default::default(),
            });
            app.cooker.rx = Some(rx);
            app.cooker.epoch = epoch;
            app.cooker.cancel = Some(flag);
            app.cooker.started = Some(now);
        }
        Err(e) => {
            log::warn!("could not start a cook thread ({e}); cooking here");
            cook_here(app);
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn cook_here(app: &mut MaterialCraftApp) {
    if let Err(msg) = guard("cook", || {
        app.session.cook();
        Ok(())
    }) {
        app.session.dirty = false;
        report_failure(app, msg);
    }
}

#[cfg(target_arch = "wasm32")]
fn start(app: &mut MaterialCraftApp, ctx: &egui::Context) {
    // Leave part of a 60 Hz frame for drawing and input. A single CPU kernel finishes before the next checkpoint.
    const SLICE_MS: f64 = 8.0;
    let session = &mut app.session;
    let package = session.pkg.clone();
    let graph = session.graph;
    let materials = session.material_preview.graphs();
    let previous = session.preview_sampling();
    let cache = session.cache.clone();
    let decode = session.resource_decoder();
    let environment = session.environment;
    let (send, receive) = std::sync::mpsc::channel();
    app.cooker.web_task = Some(Box::pin(async move {
        let mut options = materialcraft_engine::eval::Options::new(&decode);
        options.environment = environment;
        let result = PreviewCook::with_slices(&package, graph, &materials, &options, &cache, &previous, Some(SLICE_MS)).await;
        let _ = send.send(Ok(result));
    }));
    app.cooker.epoch = session.cook_epoch;
    app.cooker.started = Some(ctx.input(|i| i.time));
    app.cooker.rx = Some(receive);
    session.dirty = false;
}

#[cfg(test)]
#[path = "cook.test.rs"]
mod tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "cook_cancellation.test.rs"]
mod cancellation_tests;
