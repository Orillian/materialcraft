use super::{Arc, LibraryEntry, LibraryRows, LibraryTarget, MaterialCraftApp, ThumbRequest};

#[derive(craft_ui::contract::MemoProps)]
pub(super) struct TileView<'a> {
    pub(super) version: u64,
    #[memo_props(covered_by = "version", reason = "a cell request depends on the side and the display scale")]
    pub(super) request: ThumbRequest,
    #[memo_props(covered_by = "version", reason = "the current order identifies the catalog and all filters")]
    pub(super) order: &'a LibraryRows,
    #[memo_props(covered_by = "version", reason = "the row cache changes whenever the catalog is replaced")]
    pub(super) entries: &'a Arc<Vec<LibraryEntry>>,
    #[memo_props(covered_by = "version", reason = "the target key covers the editor and its allowed operations")]
    pub(super) target: &'a Arc<LibraryTarget>,
    #[memo_props(covered_by = "version", reason = "selection, badges, captions, layout and live picture changes are keyed separately")]
    pub(super) app: &'a mut MaterialCraftApp,
}
