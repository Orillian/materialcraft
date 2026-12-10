use std::sync::Arc;

use craft_ui::canvas::{HandTool, NavigationOptions};
use craft_ui::primitives::Revision;
use egui::Pos2;
use materialcraft_engine::image::Image;

use super::histogram::Histogram;

/// What the 2D view keeps between frames
pub struct View2dState {
    /// Longest side of the last painted 2D viewport, in physical screen pixels
    pub(crate) viewport_side: Option<u32>,
    /// RGBA8 backing pixels at the native size of the last displayed source
    pub shown: Option<(u32, u32, Arc<Vec<u8>>)>,
    /// Alpha handling used when the retained pixels were last displayed
    pub shown_premultiplied: bool,
    /// Cooked image and display settings used to populate the displayed pixels
    pub(super) shown_revision: Option<Revision>,
    /// Logical dimensions of a resized preview, independent of its backing pixels
    pub(super) provisional_size: Option<[u32; 2]>,
    /// The histogram of the shown image, keyed by the image and the counted channel
    pub(super) histogram: Option<(u64, Histogram)>,
    /// The background image file and the image decoded from it; none when the file could not be shown
    pub(super) background: Option<(String, Option<Arc<Image>>)>,
    /// Width and height of the image shown last frame
    pub(super) image_size: Option<[u32; 2]>,
    /// Document, graph and Parent Size on the last painted pass
    pub(super) parent_size: Option<(u64, usize, [u32; 2])>,
    /// The pixel the pointer was last over, from the top-left corner
    pub(super) hover: Option<[u32; 2]>,
    /// The UV edges of the 3D view's mesh, keyed by the mesh
    pub(super) uv_edges: Option<(String, Arc<Vec<[Pos2; 2]>>)>,
    /// The canvas tool a primary drag pans with while the Information panel is closed; it keeps its drag and glide
    /// between passes, as the tool host asks of the tool's owner.
    pub(super) hand: HandTool,
}

impl View2dState {
    /// Materialize the displayed grid only when a caller requests a screenshot.
    pub fn screenshot_pixels(&self) -> Option<(u32, u32, Arc<Vec<u8>>)> {
        let (width, height, source) = self.shown.as_ref()?;
        let Some(size) = self.provisional_size else { return self.shown.clone() };
        let pixels = super::display::resize_preview(source, [*width, *height], size);
        Some((size[0], size[1], Arc::new(pixels)))
    }
}

impl Default for View2dState {
    fn default() -> Self {
        View2dState {
            viewport_side: None,
            shown: None,
            shown_premultiplied: false,
            shown_revision: None,
            provisional_size: None,
            histogram: None,
            background: None,
            image_size: None,
            parent_size: None,
            hover: None,
            uv_edges: None,
            hand: HandTool::new(NavigationOptions::default()),
        }
    }
}
