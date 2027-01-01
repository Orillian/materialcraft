use super::TableState;
use std::collections::HashMap;

/// Row ids and pending focus belong to an inspector and its open document.
/// Leave an empty, untouched table out of the map entirely.
#[derive(Default)]
pub(crate) struct MetadataTables(pub(super) HashMap<egui::Id, (u64, u64, TableState)>);

impl MetadataTables {
    pub(in crate::properties) fn refresh(&mut self, session: &materialcraft_engine::Session, command: &str) {
        if self.0.is_empty() || !matches!(command, "file.open" | "file.reload" | "package.close" | "package.closeAll" | "file.newAtomicSample") {
            return;
        }

        self.0.retain(|_, (document, generation, _)| session.document_generation(*document) == Some(*generation));
        if self.0.is_empty() {
            self.0 = HashMap::new();
        }
    }
}
