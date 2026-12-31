//! Package image thumbnails shared by Explorer and the project catalog.
use craft_ui::primitives::{
    ContentPainterCx, LoadFailure, LoadedPicture, Priority, Revision, TextureState, ThumbPaint, ThumbRender, ThumbRequest, ThumbSource, ThumbnailOptions,
    Thumbnails,
};
use materialcraft_engine::{
    core::{Package, ResourceBytes},
    formats::{self, ResourceKind},
};

pub(crate) struct GraphIcon(ResourceBytes);

// Explorer and the gallery can show the same resource at different sizes in one frame.
type IconKey = (u64, u32);
const MAX_SIDE: u32 = 128;

impl GraphIcon {
    pub(crate) fn from_package(package: &Package, name: &str) -> Option<Self> {
        if name.is_empty() {
            return None;
        }
        let resource = package.resource(name)?;
        if resource.bytes.is_empty() || !matches!(formats::resource_kind(&resource.file), ResourceKind::Bitmap | ResourceKind::Svg) {
            return None;
        }
        Some(Self(resource.bytes.clone()))
    }

    /// Decode on the thumbnail worker with a small, independent budget for Library tiles.
    pub(super) fn tile(&self, side: u32, cancel: &craft_host::queue::Cancel) -> Option<Vec<u8>> {
        if cancel.is_cancelled() || !(1..=MAX_SIDE).contains(&side) {
            return None;
        }

        let mut reader = image::ImageReader::new(std::io::Cursor::new(self.0.as_slice())).with_guessed_format().ok()?;
        // SVG and TGA have no reliable magic number. DDS needs the package decoder as well.
        // Bundled PNGs stay on the byte path without expanding to floating-point pixels.
        if matches!(reader.format(), None | Some(image::ImageFormat::Dds)) {
            let image = formats::decode_graph_icon(self.0.as_slice()).ok()?;
            if cancel.is_cancelled() {
                return None;
            }
            return Some(crate::graph_pixels::rgba8(&image.resize(side, side, true), image.is_gray()));
        }
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(2048);
        limits.max_image_height = Some(2048);
        limits.max_alloc = Some(32 * 1024 * 1024);
        reader.limits(limits);
        let image = reader.decode().ok()?;
        if cancel.is_cancelled() {
            return None;
        }
        let rgba = if image.width() == side && image.height() == side { image.into_rgba8() } else { image.thumbnail_exact(side, side).into_rgba8() };
        Some(rgba.into_raw())
    }

    fn thumbnails(ctx: &egui::Context) -> Thumbnails<IconKey> {
        let options = ThumbnailOptions::new().max_side(MAX_SIDE);
        #[cfg(not(target_arch = "wasm32"))]
        let options = options.lanes(1).jobs(craft_host::default_jobs());
        Thumbnails::in_context(ctx, "materialcraft-graph-icons", options)
    }

    fn state(&self, thumbnails: &Thumbnails<IconKey>, cx: &ContentPainterCx<'_>, rect: egui::Rect) -> TextureState {
        let request = ThumbRequest::for_cell(rect.size().max_elem(), cx.pixels_per_point());
        let key = (self.0.content_hash(), request.side.min(MAX_SIDE));
        thumbnails.state(cx.painter.ctx(), self, &key, &request, Priority::VISIBLE)
    }

    pub(crate) fn paint(self, cx: &ContentPainterCx<'_>, rect: egui::Rect) {
        let thumbnails = Self::thumbnails(cx.painter.ctx());
        let state = self.state(&thumbnails, cx, rect);
        thumbnails.paint(cx, rect, &state, &ThumbPaint::default());
    }

    pub(crate) fn paint_tile(self, cx: &ContentPainterCx<'_>, rect: egui::Rect) {
        let thumbnails = Self::thumbnails(cx.painter.ctx());
        let state = self.state(&thumbnails, cx, rect);
        if let Some(texture) = state.shown() {
            crate::library::asset_picture(cx, rect, texture, None);
        } else {
            thumbnails.paint(cx, rect, &state, &ThumbPaint::default());
        }
    }
}

impl ThumbSource<IconKey> for GraphIcon {
    fn revision(&self, key: &IconKey, _request: &ThumbRequest) -> Revision {
        Revision::new(key.0)
    }

    fn render(&self, _: &IconKey, request: &ThumbRequest) -> ThumbRender {
        let bytes = self.0.clone();
        let side = request.side;
        ThumbRender::Later(Box::new(move |cancel| {
            if cancel.is_cancelled() {
                return Err(LoadFailure::Missing);
            }
            let image = formats::decode(bytes.as_slice(), false).map_err(|_| LoadFailure::Missing)?;
            let largest = image.width().max(image.height()).max(1);
            let [width, height] = [image.width(), image.height()].map(|n| (n * side.min(largest) / largest).max(1));
            let rgba = crate::graph_pixels::rgba8(&image.resize(width, height, true), image.is_gray());
            Ok(LoadedPicture::Image(egui::ColorImage::from_rgba_unmultiplied([width as usize, height as usize], &rgba)))
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_tiles_use_package_images_without_a_raster_signature() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="4"><rect width="8" height="4" fill="red"/></svg>"#;
        let cancel = craft_host::queue::Cancel::new();
        let source = formats::decode(svg, false).unwrap();
        let dds = formats::encode(&source, "dds", formats::Depth::U8, true).unwrap();
        let tga = formats::encode(&source, "tga", formats::Depth::U8, true).unwrap();
        for bytes in [svg.to_vec(), dds, tga] {
            let pixels = GraphIcon(ResourceBytes::new(bytes)).tile(16, &cancel).unwrap();
            assert_eq!(pixels.len(), 16 * 16 * 4);
            assert!(pixels.as_chunks::<4>().0.iter().all(|rgba| rgba[0] > rgba[1] && rgba[3] > 0));
        }
    }
}
