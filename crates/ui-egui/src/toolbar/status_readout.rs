use crate::MaterialCraftApp;
use crate::i18n::tr;

/// Raw values shown at the end of the status bar. Format them only when the slot runs
#[derive(Hash)]
pub(crate) struct StatusReadout {
    threads: usize,
    compute_ms_bits: u32,
    gpu_operations: Option<usize>,
    route: Option<&'static str>,
    cache_mib: Result<usize, &'static str>,
}

/// The OS query can inspect process limits and affinity. Sample once a second as the UI draws
fn available_threads(ctx: &egui::Context) -> usize {
    let key = egui::Id::unique("materialcraft.cpu-capacity");
    let second = ctx.input(|input| input.time.floor() as i64);
    if let Some((when, count)) = ctx.data(|data| data.get_temp::<(i64, usize)>(key))
        && when == second
    {
        return count;
    }

    let count = std::thread::available_parallelism().map_or(1, |n| n.get());
    ctx.data_mut(|data| data.insert_temp(key, (second, count)));
    count
}

impl StatusReadout {
    pub(crate) fn capture(app: &MaterialCraftApp, ctx: &egui::Context) -> Self {
        let threads = available_threads(ctx);
        let cache_mib = match app.session.cache.try_lock() {
            Ok(cache) => Ok(cache.bytes() >> 20),
            Err(std::sync::TryLockError::WouldBlock) => Err("Updating"),
            Err(std::sync::TryLockError::Poisoned(_)) => Err("Unavailable"),
        };
        let route = if let [id] = app.session.selection.as_slice() {
            Some(match crate::view2d::displayed_node(app, *id) {
                Some(node) if node.error.is_some() => "Error",
                Some(node) => match node.backend() {
                    "gpu" => "GPU",
                    "cache" => "Cache",
                    _ => "CPU",
                },
                None => "Awaiting result",
            })
        } else {
            None
        };
        let cooked = &app.session.cooked;
        let settled = !app.cooker.busy() && !app.session.dirty && !cooked.nodes.is_empty();
        let gpu_operations = settled.then(|| cooked.gpu_work.operations.values().sum());
        Self { threads, compute_ms_bits: cooked.ms.to_bits(), gpu_operations, route, cache_mib }
    }

    pub(crate) fn version(&self, app: &MaterialCraftApp) -> Option<u64> {
        // While running, the progress counters and spinner advance independently of the text
        if app.cooker.busy() || crate::graph::view_export::progress(app).is_some() {
            return None;
        }

        // A widget ID would retain a debug description of every distinct compute time and message
        Some(egui::util::hash((self, &app.status, app.cooker.suspended, crate::i18n::lang())))
    }

    pub(crate) fn show(&self, app: &MaterialCraftApp, ui: &mut egui::Ui) {
        super::show_status(app, ui, self.text());
    }

    pub(super) fn text(&self) -> String {
        let cache = self.cache_mib.map_or_else(|message| tr(message).to_owned(), |mib| format!("{mib} MiB"));
        let route = self.route.map_or_else(String::new, |backend| format!("  |  {}: {}", tr("Selected node"), tr(backend)));
        let graph_gpu =
            self.gpu_operations.map_or_else(String::new, |count| format!(" · {}", crate::i18n::trf("{count} GPU operations", &[("count", &count)])));
        format!(
            "{}: {}  |  {}: {:.0} ms{graph_gpu}{route}  |  {}: {cache}  |  {} {}",
            tr("Available CPU threads"),
            self.threads,
            tr("Last compute"),
            f32::from_bits(self.compute_ms_bits),
            tr("Cache"),
            tr("Version"),
            materialcraft_engine::VERSION,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settled_status_tracks_time_work_and_cache_without_reusing_live_progress() {
        let ctx = egui::Context::default();
        let mut session = materialcraft_engine::new_session();
        session.graph_mut().unwrap().size = [4; 2];
        materialcraft_engine::execute(&mut session, "graph.node.add", &serde_json::json!({"def":"uniform"})).unwrap();
        session.cook();
        let mut app = MaterialCraftApp::headless(session, crate::UiState::default());
        app.session.dirty = false;
        let snapshot = |app: &MaterialCraftApp| {
            let readout = StatusReadout::capture(app, &ctx);
            (readout.version(app).expect("settled"), readout.text())
        };

        let first = snapshot(&app);
        assert_eq!(first, snapshot(&app));
        app.session.cooked.ms += 50.0;
        let elapsed = snapshot(&app);
        assert_ne!(first.0, elapsed.0);
        assert_ne!(first.1, elapsed.1);

        app.session.cooked.gpu_work.operations.insert("blur".into(), 3);
        let work = snapshot(&app);
        assert_ne!(elapsed.0, work.0);
        assert_ne!(elapsed.1, work.1);
        let guard = app.session.cache.lock().unwrap();
        let updating = snapshot(&app);
        assert_ne!(work.0, updating.0);
        assert_ne!(work.1, updating.1);
        drop(guard);
        assert_eq!(work, snapshot(&app));

        app.status.push_str("Saved");
        let saved = snapshot(&app);
        assert_ne!(work.0, saved.0);
        app.cooker.suspended = true;
        assert_ne!(saved.0, snapshot(&app).0);
        app.cooker.suspended = false;
        let _worker = app.cooker.hold_worker();
        assert!(StatusReadout::capture(&app, &ctx).version(&app).is_none());
    }
}
