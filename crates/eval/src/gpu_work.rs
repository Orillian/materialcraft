use materialcraft_nodes::atomic::BlurExecution;
use std::collections::BTreeMap;

/// Actual device evaluations and transfers within one cook, including nested instances.
#[derive(Clone, Debug, Default)]
pub struct GpuWork {
    pub operations: BTreeMap<String, usize>,
    /// Completed kernel dispatches. One Blur operation can execute several kernels.
    pub dispatches: u64,
    pub input_upload_bytes: u64,
    pub reused_input_bytes: u64,
    pub readback_bytes: u64,
}

impl GpuWork {
    pub(crate) fn record(&mut self, definition: &str, execution: &BlurExecution) {
        *self.operations.entry(definition.to_owned()).or_default() += 1;
        self.record_submission(execution);
    }

    pub(crate) fn record_filters(&mut self, filters: &[materialcraft_nodes::atomic::GrayFilter], execution: &BlurExecution) {
        for filter in filters {
            *self.operations.entry(filter.definition().into()).or_default() += 1;
        }
        self.record_submission(execution);
    }

    fn record_submission(&mut self, execution: &BlurExecution) {
        self.dispatches = self.dispatches.saturating_add(u64::from(execution.dispatches));
        self.input_upload_bytes = self.input_upload_bytes.saturating_add(execution.input_upload_bytes);
        self.reused_input_bytes = self.reused_input_bytes.saturating_add(execution.reused_input_bytes);
        self.readback_bytes = self.readback_bytes.saturating_add(execution.readback_bytes);
    }
}
