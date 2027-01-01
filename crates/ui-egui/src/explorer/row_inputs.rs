use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex, Weak};

use materialcraft_engine::{
    Session,
    core::{GraphData, Package},
    eval::Cache,
};

use super::ExplorerTarget;

pub(super) type OpenPackage<'a> = (u64, &'a Package, Option<&'a str>, bool);

/// Row text and hierarchy depend on the open documents, their presentation and preview diagnostics.
/// The retained list also paints each graph's icon. Selection and hover are independent of the row set.
pub(super) struct RowInputs {
    session: Weak<Mutex<Cache>>,
    metadata: u64,
    graphs: Vec<Weak<GraphData>>,
    closed: HashSet<ExplorerTarget>,
}

impl RowInputs {
    /// Resource bytes have a precomputed hash, so replacing a graph icon invalidates its picture without scanning any image data.
    pub(super) fn metadata(session: &Session, packages: &[OpenPackage<'_>], preview_ready: bool) -> u64 {
        let mut hasher = DefaultHasher::new();
        let preview = preview_ready.then(|| (session.document_id, session.preview_generation()));
        (crate::i18n::current().code, session.library_generation(), session.package_generation(), preview).hash(&mut hasher);
        for (document, package, path, modified) in packages {
            (document, &package.name, path, modified, &package.folders, package.graphs.len(), package.resources.len()).hash(&mut hasher);
            for resource in &package.resources {
                (&resource.name, &resource.folder, &resource.file, resource.bytes.content_hash()).hash(&mut hasher);
            }
        }
        hasher.finish()
    }

    pub(super) fn capture(session: &Session, packages: &[OpenPackage<'_>], metadata: u64, closed: &HashSet<ExplorerTarget>) -> Self {
        let graphs = packages.iter().flat_map(|(_, package, ..)| package.graphs.iter().map(|graph| graph.weak_snapshot())).collect();
        Self { session: Arc::downgrade(&session.cache), metadata, graphs, closed: closed.clone() }
    }

    pub(super) fn matches(&self, session: &Session, packages: &[OpenPackage<'_>], metadata: u64, closed: &HashSet<ExplorerTarget>) -> bool {
        if self.metadata != metadata || self.closed != *closed || !self.session.ptr_eq(&Arc::downgrade(&session.cache)) {
            return false;
        }

        // Weak snapshots also see edits made to an inactive package without a new session revision
        let mut snapshots = self.graphs.iter();
        for (_, package, ..) in packages {
            for graph in &package.graphs {
                if !snapshots.next().is_some_and(|held| held.ptr_eq(&graph.weak_snapshot())) {
                    return false;
                }
            }
        }
        snapshots.next().is_none()
    }
}
