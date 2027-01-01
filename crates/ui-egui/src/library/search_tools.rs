use super::{LibraryCanvas, MaterialCraftApp};

/// Result scrolling and preview arrivals don't change the search controls. Let the
/// runtime track text focus, keyboard input, hover, popup layers and available room.
#[derive(craft_ui::contract::MemoProps)]
pub(super) struct SearchTools<'a> {
    pub(super) version: u64,
    #[memo_props(covered_by = "version", reason = "the search hint depends on the active editor")]
    pub(super) canvas: LibraryCanvas,
    #[memo_props(covered_by = "version", reason = "the search controls read only the query, view, filters and favorite state")]
    pub(super) app: &'a mut MaterialCraftApp,
}
