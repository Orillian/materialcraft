use crate::MaterialCraftApp;
use materialcraft_engine::{GraphTarget, core::GraphData};
use std::sync::Weak;

/// The inspector can stay pinned to a background graph. A replacement may reuse both its index and name.
#[derive(Clone, Debug)]
pub(crate) struct GraphIconTarget {
    target: GraphTarget,
    generation: u64,
    snapshot: Weak<GraphData>,
}

impl GraphIconTarget {
    pub(crate) fn capture(app: &MaterialCraftApp, target: GraphTarget) -> Option<Self> {
        let generation = app.session.document_generation(target.document)?;
        let snapshot = target.get(&app.session).ok()?.weak_snapshot();
        Some(Self { target, generation, snapshot })
    }

    pub(crate) fn resolve(&self, app: &MaterialCraftApp) -> Option<GraphTarget> {
        let generation = app.session.document_generation(self.target.document)?;
        let graph = self.target.get(&app.session).ok()?;
        (generation == self.generation && self.snapshot.ptr_eq(&graph.weak_snapshot())).then_some(self.target)
    }
}
