use super::{InspectorInputs, PortInputs, Snapshot};
use crate::MaterialCraftApp;

/// The immutable graph is borrowed for just this pass. The replay keeps no document snapshot.
#[derive(craft_ui::contract::MemoProps)]
pub(super) struct InspectorGroup<'a, 'graph> {
    pub inputs: &'a InspectorInputs,
    pub ports: Option<PortInputs>,
    #[memo_props(covered_by = "inputs", reason = "the snapshot follows the document, graph index and revision")]
    pub snapshot: &'a Snapshot<'graph>,
    #[memo_props(covered_by = "inputs", reason = "session inputs are shared and the port section additionally keys on published results and menu requests")]
    pub app: &'a mut MaterialCraftApp,
}
