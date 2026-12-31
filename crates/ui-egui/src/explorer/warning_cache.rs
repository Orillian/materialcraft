use super::{ExplorerTarget, graph_warnings::GraphWarnings};
use materialcraft_engine::{Session, eval::Cache};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

/// Preserve the last preview diagnostics across tab switches, including when the tree is hidden.
#[derive(Default)]
pub(crate) struct WarningCache {
    owner: Weak<Mutex<Cache>>,
    entries: HashMap<ExplorerTarget, GraphWarnings>,
}

impl WarningCache {
    pub(super) fn for_session(&mut self, session: &Session) -> &mut HashMap<ExplorerTarget, GraphWarnings> {
        let owner = Arc::downgrade(&session.cache);
        if !self.owner.ptr_eq(&owner) {
            self.owner = owner;
            self.entries = Default::default();
        }
        &mut self.entries
    }

    pub(super) fn release_stale(&mut self, session: &Session) {
        let previous = self.entries.len();
        self.entries.retain(|target, warnings| {
            let ExplorerTarget::Graph { document, index } = target else { return false };
            session.document_generation(*document).is_some()
                && session.package(*document).is_ok_and(|package| package.graphs.get(*index).is_some_and(|graph| warnings.matches(graph)))
        });
        if self.entries.is_empty() {
            *self = Self::default();
        } else if self.entries.len() < previous {
            self.entries.shrink_to_fit();
        }
    }
}
