use super::{CachedTexture, LibraryRows, LibraryThumb};

/// Only the last visible pictures need a live request while Craft replays the collection.
/// The weak reference tracks reordering without keeping the old catalog or its entries alive.
#[derive(Default)]
pub(crate) struct TileCache {
    pub(super) order: std::sync::Weak<LibraryRows>,
    pub(super) pictures: Vec<(LibraryThumb, Option<CachedTexture>)>,
    pub(super) layout: u64,
    pub(super) grid: Option<egui::Id>,
    pub(super) revision: u64,
    pub(super) last_frame: u64,
}
