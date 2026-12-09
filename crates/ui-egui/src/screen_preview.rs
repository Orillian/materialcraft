//! Screen-sized feedback when a cached picture lacks visible detail or its new extent is unknown.
use materialcraft_engine::{
    PreviewCook,
    core::{NodeId, Package},
    eval::{Cache, NodeResult, Options, PreviewSampling},
};
use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

pub(crate) struct Request {
    pub node: NodeId,
    pub side: u32,
    pub cache_bytes: usize,
}

impl Request {
    /// A draft can resolve an unknown extent or supply detail missing from a small cached image
    pub fn for_resize(app: &crate::MaterialCraftApp) -> Option<Self> {
        const SLOW_PREVIEW_MS: f32 = 500.0;
        let s = &app.session;
        let previous = s.cooked.parent_size?;
        let size = s.graph().ok()?.parent_size_px();
        let (id, port, old) = s.view2d_output()?;
        if previous == size || !app.ui.dock.is_visible(crate::docking::Panel::View2d) {
            return None;
        }
        let screen_side = (app.view2d.viewport_side? / 2).max(1);
        let old_side = old.width().max(old.height());
        let relative = s.cooked.nodes.get(&id)?.output_base(port)?.scales_with_parent;
        let pixels = if relative {
            // A four-pixel source can be resized instantly, but it cannot describe the material
            if !(size[0] > previous[0] || size[1] > previous[1]) || size[0].max(size[1]) <= screen_side {
                return None;
            }
            screen_side
        } else {
            if s.cooked.ms < SLOW_PREVIEW_MS || !app.ui.image_camera.fit {
                return None;
            }
            // A temporary mip can spend roughly a quarter second on the material's measured workload
            const DRAFT_TIME_MS: f32 = 250.0;
            let estimated = (old_side as f32 * (DRAFT_TIME_MS / s.cooked.ms.max(1.0)).sqrt()) as u32;
            screen_side.min(estimated).max(1)
        };
        let side = 1u32 << pixels.ilog2();
        if (relative && side <= old_side) || (!relative && side >= old_side) {
            return None;
        }
        // Eight screen-sized RGBA planes can retain the small shared ancestors for this pass
        let cache_bytes =
            (u64::from(side) * u64::from(side)).saturating_mul(8 * 4 * size_of::<f32>() as u64).min(u64::from(s.cook_resources.cache_mib) << 20) as usize;
        Some(Request { node: id, side, cache_bytes })
    }
}

pub(crate) fn during_cook(
    request: Option<Request>,
    package: &Package,
    graph: usize,
    options: &Options<'_>,
    stopped: &AtomicBool,
    publish: &(impl Fn((NodeId, NodeResult)) + Sync),
    full: impl FnOnce() -> PreviewCook,
) -> PreviewCook {
    let Some(Request { node, side, cache_bytes }) = request else { return full() };
    std::thread::scope(|scope| {
        let (settled, wait) = mpsc::channel::<()>();
        let worker = std::thread::Builder::new().name("materialcraft-fit-preview".into()).spawn_scoped(scope, move || {
            // A cache hit or quick exact cook finishes before any preview work starts
            if !matches!(wait.recv_timeout(Duration::from_millis(150)), Err(mpsc::RecvTimeoutError::Timeout)) || stopped.load(Ordering::Relaxed) {
                return;
            }

            let mut preview = options.clone();
            preview.observer = None;
            preview.only = Some(vec![node]);
            preview.max_size = Some(side);
            preview.cancel = Some(stopped);
            let empty = PreviewSampling::default();
            preview.previous_sampling = Some(&empty);
            // This scratch cook must not evict the full-size working set or compete for its GPU
            preview.blur_executor = None;
            let cache = Mutex::new(Cache::new(cache_bytes));
            let evaluate = || materialcraft_engine::eval::cook(package, graph, &preview, &cache);
            // Long full-resolution batches can occupy every worker in the shared pixel pool
            let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(2));
            let mut cooked = match rayon::ThreadPoolBuilder::new().num_threads(threads).build() {
                Ok(pool) => pool.install(evaluate),
                Err(_) => return,
            };
            if !cooked.cancelled
                && !stopped.load(Ordering::Relaxed)
                && let Some(result) = cooked.nodes.remove(&node).filter(|r| r.error.is_none())
            {
                publish((node, result));
            }
        });
        let result = full();
        stopped.store(true, Ordering::Relaxed);
        let _ = settled.send(());
        if let Ok(worker) = worker {
            let _ = worker.join();
        }
        result
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use materialcraft_engine::core::Graph;
    use std::sync::Arc;

    #[test]
    fn a_manual_view_gets_a_real_draft_only_when_its_resized_source_lacks_detail() {
        let mut graph = Graph::new("Preview");
        graph.size = [1; 2];
        let node = graph.add_node("uniform", [0.0; 2]);
        let mut package = Package::new("Preview");
        package.graphs.push(graph);
        let mut app = crate::MaterialCraftApp::headless(materialcraft_engine::Session::new(package), crate::UiState::default());
        app.session.view2d.node = Some(node);
        app.view2d.viewport_side = Some(512);
        app.ui.image_camera.fit = false;
        app.session.cook();
        app.run("graph.size", serde_json::json!({"width":4096})).unwrap();
        let draft = Request::for_resize(&app).expect("a two-pixel source needs new material detail");
        assert!(draft.side > 2 && draft.side < 4096);
        app.run("graph.size", serde_json::json!({"width":512})).unwrap();
        app.session.cook();
        app.run("graph.size", serde_json::json!({"width":4096})).unwrap();
        assert!(Request::for_resize(&app).is_none(), "an adequate cached picture is immediately usable");
    }

    #[test]
    fn fitted_picture_arrives_during_a_full_cook_and_the_authored_output_follows() {
        let mut graph = Graph::new("Preview");
        graph.size = [6; 2];
        let id = graph.add_node("uniform", [0.0; 2]);
        let mut package = Package::new("Preview");
        package.graphs.push(graph);
        let options = Options::new(&|_| None);
        let stopped = AtomicBool::new(false);
        let (send, receive) = mpsc::channel();
        let cache = Arc::new(Mutex::new(Cache::default()));

        let finished = during_cook(
            Some(Request { node: id, side: 16, cache_bytes: 0 }),
            &package,
            0,
            &options,
            &stopped,
            &|picture| {
                let _ = send.send(picture);
            },
            || {
                let (source, picture) = receive.recv_timeout(Duration::from_secs(5)).unwrap();
                assert_eq!(source, id);
                assert_eq!(picture.base.size, package.graphs[0].size_px());
                assert!(picture.outputs[0].as_image().unwrap().width() < picture.base.size[0]);
                assert!(cache.lock().unwrap().is_empty());
                PreviewCook::run(&package, 0, &Default::default(), &options, &cache)
            },
        );

        assert_eq!(finished.cooked.image(id, 0).unwrap().width(), package.graphs[0].size_px()[0]);
        assert!(stopped.load(Ordering::Relaxed));
    }
}
