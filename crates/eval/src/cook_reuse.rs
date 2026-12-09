use crate::{Cache, NodeResult, cache::CachedOutputs, cache_key::graph_tree_hash_with_registry};
use materialcraft_core::Package;
use std::{
    collections::{HashMap, HashSet},
    sync::{Condvar, Mutex, MutexGuard, PoisonError},
};

/// Short-lived results shared by independent branches until the traversal commits to history.
pub(crate) struct CookReuse {
    enabled: bool,
    parallel: bool,
    state: Mutex<Results>,
    ready: Condvar,
    graphs: Mutex<HashMap<(usize, usize), u64>>,
}

#[derive(Default)]
struct Results {
    produced: HashMap<u64, CachedOutputs>,
    computing: HashSet<u64>,
}

pub(crate) struct Pending<'a>(&'a CookReuse, u64);

impl Drop for Pending<'_> {
    fn drop(&mut self) {
        self.0.state().computing.remove(&self.1);
        self.0.ready.notify_all();
    }
}

impl CookReuse {
    pub(crate) fn new(enabled: bool, parallel: bool) -> Self {
        Self { enabled, parallel, state: Mutex::default(), ready: Condvar::new(), graphs: Mutex::default() }
    }

    fn state(&self) -> MutexGuard<'_, Results> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn lookup(&self, key: u64, cache: &Mutex<Cache>) -> (Option<CachedOutputs>, Option<Pending<'_>>) {
        if !self.enabled {
            return (None, None);
        }
        let mut state = self.state();
        loop {
            if let Some(hit) = state.produced.get(&key).cloned().or_else(|| cache.lock().unwrap_or_else(PoisonError::into_inner).get(key)) {
                return (Some(hit), None);
            }
            if !self.parallel {
                return (None, None);
            }
            if state.computing.insert(key) {
                return (None, Some(Pending(self, key)));
            }
            state = self.ready.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
    }

    pub(crate) fn record(&self, result: &NodeResult) {
        if self.enabled && !result.cached && result.error.is_none() {
            self.state().produced.insert(result.key, CachedOutputs { values: result.outputs.clone(), bases: result.output_bases.clone() });
        }
    }

    pub fn graph_key(&self, registry: &Package, source: &Package, index: usize) -> u64 {
        let identity = (std::ptr::from_ref(source) as usize, index);
        *self.graphs.lock().unwrap_or_else(PoisonError::into_inner).entry(identity).or_insert_with(|| graph_tree_hash_with_registry(registry, source, index))
    }
}
