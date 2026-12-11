//! The app's thumbnail sources: node faces, library previews and template pictures, each over its own framework
//! `Thumbnails` store kept in the context.

use std::collections::BTreeMap;
use std::sync::Arc;

use craft_behavior::PixelSize;
use craft_host::queue::Cancel;
use craft_ui::primitives::{LoadFailure, LoadedPicture, Revision, ThumbRender, ThumbRequest, ThumbSource, ThumbnailOptions, Thumbnails, thumb_image};
use craft_ui::shell::ThumbKey;
use egui::ColorImage;
use materialcraft_engine::NodeLibrary;
use materialcraft_engine::image::{Image, Kind};
use materialcraft_engine::nodes::{CookContext, catalog, resolve_params};

/// The persistence and clear epoch of the app's picture stores; the stores themselves live in the context, so the
/// app builds this without one.
#[derive(Default)]
pub struct Thumbs {
    #[cfg(not(target_arch = "wasm32"))]
    persistence: Option<preview_cache_settings::PreviewCacheMaintenance>,
    clear_epoch: u64,
}

/// A cooked graph image as an egui thumbnail, in its stored display space.
pub fn color_image(img: &Image, side: u32) -> ColorImage {
    let (side, _) = materialcraft_engine::image::clamp_size(side, side);
    if img.width().is_multiple_of(side) && img.height().is_multiple_of(side) {
        // Integer reductions use the texture's area average, including fine details between texel centres
        let small = img.resize(side, side, true);
        return ColorImage::from_rgba_unmultiplied([side as usize; 2], &crate::graph_pixels::rgba8(&small, true));
    }
    // A node face's small bilinear pass can sample directly on the UI thread while the graph's pixel workers are busy
    let scale = 1.0 / side as f32;
    thumb_image(PixelSize::new(side, side), side, |x, y| {
        img.sample((x as f32 + 0.5) * scale, (y as f32 + 0.5) * scale, true).map(crate::graph_pixels::stored_byte)
    })
}

#[cfg(not(target_arch = "wasm32"))]
#[path = "preview_cache_settings.rs"]
mod preview_cache_settings;
#[cfg(not(target_arch = "wasm32"))]
#[path = "preview_disk_cache.rs"]
mod preview_disk_cache;

/// Use the parallel resizer when the graph has no live cook. During a cook, use
/// direct sampling for non-integral reductions so node faces need not wait for the pixel workers.
/// Integral reductions still use area averaging in either case.
fn node_face_image(img: &Image, side: u32, cook_running: bool) -> ColorImage {
    if cook_running {
        return color_image(img, side);
    }
    let (side, _) = materialcraft_engine::image::clamp_size(side, side);
    let small = img.resize(side, side, true);
    ColorImage::from_rgba_unmultiplied([side as usize; 2], &crate::graph_pixels::rgba8(&small, true))
}

#[cfg(test)]
#[test]
fn node_face_has_the_same_pixels_during_and_after_a_cook() {
    let image = Image::gray(2048, 2048, |x, y| ((x + y) % 256) as f32 / 255.0);
    for side in [64, 96] {
        assert_eq!(node_face_image(&image, side, false), node_face_image(&image, side, true));
    }
}

/// The key of a node output's picture: the cook hash and the output port.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NodeThumb {
    /// The cook result's key.
    pub cook: u64,
    /// The output port.
    pub port: usize,
}

/// A node output's image as a thumbnail source: it renders `ThumbRender::Ready` on the UI thread.
pub struct NodeFace<'a> {
    /// The cooked output.
    pub image: &'a Image,
    /// A preview cook may occupy the shared pixel workers.
    pub cook_running: bool,
}

impl ThumbSource<NodeThumb> for NodeFace<'_> {
    // The key is the cook hash of the pixels, so one key never changes picture
    fn revision(&self, _key: &NodeThumb, _request: &ThumbRequest) -> Revision {
        Revision::new(0)
    }

    fn render(&self, _key: &NodeThumb, request: &ThumbRequest) -> ThumbRender {
        ThumbRender::Ready(node_face_image(self.image, request.side, self.cook_running))
    }
}

/// The key of a library picture: a node's preview or a library graph's.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LibraryThumb {
    /// The preview of the node definition with this id.
    Node(String),
    /// The preview of a graph of a package in the library.
    Graph {
        /// The package.
        package: String,
        /// The graph.
        graph: String,
    },
}

/// Renders the library's pictures in the background.
pub struct LibrarySource {
    #[cfg(all(test, not(target_arch = "wasm32")))]
    render_count: Option<Arc<std::sync::atomic::AtomicUsize>>,
    library: Arc<NodeLibrary>,
    #[cfg(not(target_arch = "wasm32"))]
    persistence: Option<preview_cache_settings::PreviewCacheSettings>,
}

impl ThumbSource<LibraryThumb> for LibrarySource {
    fn revision(&self, key: &LibraryThumb, _request: &ThumbRequest) -> Revision {
        match key {
            // Native node previews come from the built-in catalog, which a library reload does not change
            LibraryThumb::Node(_) => Revision::new(0),
            LibraryThumb::Graph { package, graph } => Revision::new(self.library.preview_revision(package, graph)),
        }
    }

    fn render(&self, key: &LibraryThumb, request: &ThumbRequest) -> ThumbRender {
        // The browser has no library files to cook graphs from
        #[cfg(target_arch = "wasm32")]
        if matches!(key, LibraryThumb::Graph { .. }) {
            return ThumbRender::Blank;
        }

        let (library, key, side) = (Arc::clone(&self.library), key.clone(), request.side);
        #[cfg(not(target_arch = "wasm32"))]
        let persistence = self.persistence.clone();
        #[cfg(all(test, not(target_arch = "wasm32")))]
        let count = self.render_count.clone();
        ThumbRender::Later(Box::new(move |cancel: &Cancel| {
            #[cfg(not(target_arch = "wasm32"))]
            let rgba = library_pixels(&library, &key, side, cancel, persistence, || {
                #[cfg(test)]
                if let Some(count) = count {
                    count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
                library_render(&library, &key, side, cancel)
            });
            #[cfg(target_arch = "wasm32")]
            let rgba = library_render(&library, &key, side, cancel);
            Ok(rgba.map_or(LoadedPicture::Blank, |rgba| LoadedPicture::Image(ColorImage::from_rgba_unmultiplied([side as usize; 2], &rgba))))
        }))
    }
}

/// Renders `key` at `side`, through the disk cache when persistence is on.
#[cfg(not(target_arch = "wasm32"))]
fn library_pixels(
    library: &Arc<NodeLibrary>,
    key: &LibraryThumb,
    side: u32,
    cancel: &Cancel,
    persistence: Option<preview_cache_settings::PreviewCacheSettings>,
    render: impl FnOnce() -> Option<Vec<u8>>,
) -> Option<Vec<u8>> {
    let disk = persistence.and_then(preview_disk_cache::PreviewDiskCache::configured);
    let fingerprint = disk.as_ref().filter(|disk| disk.enabled()).and_then(|_| match key {
        LibraryThumb::Node(id) => {
            use sha2::Digest;
            Some(sha2::Sha256::digest(format!("materialcraft-atomic-preview-v1:{id}")).into())
        }
        LibraryThumb::Graph { package, graph } => library.preview_fingerprint(package, graph, cancel.flag()),
    });
    match (disk, fingerprint) {
        (Some(disk), Some(fingerprint)) => disk.get_or_render(fingerprint, side, cancel, render),
        _ => render(),
    }
}

/// Cooks `key`'s picture at `side`: display sRGB, straight alpha; `None` when cancelled or it makes no image.
fn library_render(library: &Arc<NodeLibrary>, key: &LibraryThumb, side: u32, cancel: &Cancel) -> Option<Vec<u8>> {
    if cancel.is_cancelled() {
        return None;
    }

    match key {
        LibraryThumb::Node(id) => render_native(id, side),
        LibraryThumb::Graph { package, graph } => NodeLibrary::preview_cancellable(library, package, graph, side, cancel.flag())
            .map(|image| crate::graph_pixels::rgba8(&image.resize(side, side, true), true)),
    }
}

/// The one source of template pictures, for Home and the New graph dialog alike; the function template is blank.
pub struct TemplateSource;

impl ThumbSource<ThumbKey> for TemplateSource {
    // Templates are built into the app, so their pictures never change within a run
    fn revision(&self, _key: &ThumbKey, _request: &ThumbRequest) -> Revision {
        Revision::new(0)
    }

    fn render(&self, key: &ThumbKey, request: &ThumbRequest) -> ThumbRender {
        match key {
            ThumbKey::Template(id) if id != crate::template_card::FUNCTION_TEMPLATE => {
                let (id, side) = (id.clone(), request.side);
                ThumbRender::Later(Box::new(move |cancel: &Cancel| render_template(&id, side, cancel)))
            }
            _ => ThumbRender::Blank,
        }
    }
}

/// Cooks template `id` and renders it on the studio sphere at `side`.
fn render_template(id: &str, side: u32, cancel: &Cancel) -> Result<LoadedPicture, LoadFailure> {
    let light = materialcraft_render::Lighting::new("studio");
    let scene = materialcraft_render::Scene::builtin("sphere");
    let settings = materialcraft_render::Settings { distance: 2.7, supersample: 2, ..Default::default() };
    let mut session = materialcraft_engine::Session::new(materialcraft_engine::core::Package::new("t"));
    session.pkg.graphs.push(materialcraft_engine::samples::template(id, "t", 8).map_err(|_| LoadFailure::Missing)?);
    session.material_preview = materialcraft_engine::MaterialPreview::for_graph(&session.pkg, 0);
    session.cook();
    let maps = materialcraft_render::Maps::from_usages(session.material_maps());
    let rgba = materialcraft_render::render_cancellable(&scene, &maps, &light, &settings, side, side, cancel.flag()).ok_or(LoadFailure::Missing)?;
    Ok(LoadedPicture::Image(ColorImage::from_rgba_unmultiplied([side as usize; 2], &rgba)))
}

impl Thumbs {
    /// The store of node output pictures, kept in the context.
    pub fn nodes(&self, ctx: &egui::Context) -> Thumbnails<NodeThumb> {
        Thumbnails::in_context(ctx, "materialcraft-node-thumbs", ThumbnailOptions::new().max_side(96))
    }

    /// The store of the library's pictures, kept in the context: one render at a time, so the foreground cook keeps
    /// the other cores.
    pub fn library_thumbs(&self, ctx: &egui::Context) -> Thumbnails<LibraryThumb> {
        // The browser has no threads; zero lanes runs one job a frame inline
        let lanes = if cfg!(target_arch = "wasm32") { 0 } else { 1 };
        let options = ThumbnailOptions::new().max_side(80).lanes(lanes);
        // A thread even under a headless app's inline host jobs, which would render every visible tile in one frame.
        #[cfg(not(target_arch = "wasm32"))]
        let options = options.jobs(craft_host::default_jobs());
        Thumbnails::in_context(ctx, "materialcraft-library-thumbs", options)
    }

    /// The store of template pictures, kept in the context.
    pub fn templates(&self, ctx: &egui::Context) -> Thumbnails<ThumbKey> {
        Thumbnails::in_context(ctx, "materialcraft-template-thumbs", ThumbnailOptions::new().max_side(96))
    }

    /// The source that renders pictures from the installed library.
    pub fn library_source(&self, library: &Arc<NodeLibrary>) -> LibrarySource {
        LibrarySource {
            #[cfg(all(test, not(target_arch = "wasm32")))]
            render_count: None,
            library: Arc::clone(library),
            #[cfg(not(target_arch = "wasm32"))]
            persistence: self.persistence.as_ref().map(|persistence| persistence.settings.clone()),
        }
    }

    /// Once per frame from `step`: library pictures hold while `busy` or while a cache clear is pending. Returns a
    /// cache error to report. Reads no input, so a second pass in the frame sets the same hold.
    pub fn frame(&mut self, ctx: &egui::Context, busy: bool) -> Option<String> {
        #[cfg(not(target_arch = "wasm32"))]
        let clear_pending = self.persistence.as_ref().is_some_and(|persistence| persistence.settings.get().clear_pending);
        #[cfg(target_arch = "wasm32")]
        let clear_pending = false;
        self.library_thumbs(ctx).hold(busy || clear_pending);

        #[cfg(target_arch = "wasm32")]
        return None;
        #[cfg(not(target_arch = "wasm32"))]
        self.persistence.as_mut().and_then(|persistence| persistence.tick(ctx))
    }

    /// Opt in only for a native app window; offscreen harnesses never use the user's cache.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn enable_persistence(&mut self, prefs: materialcraft_engine::LibraryCachePrefs) {
        self.persistence = Some(preview_cache_settings::PreviewCacheMaintenance::new(prefs));
    }

    /// Applies the cache preferences; a new `clear_epoch` drops every library picture so they render again.
    pub fn configure_cache(&mut self, ctx: &egui::Context, _prefs: materialcraft_engine::LibraryCachePrefs, clear_epoch: u64) {
        let clear = clear_epoch != self.clear_epoch;
        self.clear_epoch = clear_epoch;
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(persistence) = &self.persistence {
            persistence.settings.update(_prefs.into(), clear);
        }

        if clear {
            self.library_thumbs(ctx).cache().clear(ctx);
        }
    }

    /// Drops every node output picture.
    pub fn clear_nodes(&self, ctx: &egui::Context) {
        self.nodes(ctx).cache().clear(ctx);
    }
}

/// Wave height used by native node previews
fn sample_height(side: u32) -> Image {
    Image::generate_uv(side, side, Kind::Gray, |u, v| {
        [0.5 + 0.25 * (u * std::f32::consts::TAU).sin() + 0.25 * (v * std::f32::consts::TAU).cos(), 0.0, 0.0, 0.0]
    })
}

fn render_native(id: &str, side: u32) -> Option<Vec<u8>> {
    // Strong relief keeps normal inputs legible in small previews
    const NORMAL_INTENSITY: f32 = 4.0;

    let def = catalog().iter().find(|def| def.id == id && def.id != "graph_instance")?;
    let gray = (!def.inputs.is_empty()).then(|| sample_height(side));
    let mut color = None;
    let mut normal = None;
    let no_resource = |_: &str| None;
    let variables = BTreeMap::new();
    let inputs: Vec<Option<Image>> = def
        .inputs
        .iter()
        .enumerate()
        .map(|(index, port)| {
            // Masks and secondary inputs stay empty so the main effect shows
            if index > 0 && !matches!(def.id, "blend" | "height_blend" | "normal_blend" | "rgba_merge") {
                return None;
            }

            let gray = gray.as_ref()?;
            Some(if port.id.contains("normal") || def.category.contains("Normal") && port.kind == materialcraft_engine::nodes::PortKind::Color {
                normal.get_or_insert_with(|| materialcraft_engine::nodes::atomic::height_to_normal(gray, NORMAL_INTENSITY, false, true, false)).clone()
            } else if port.kind == materialcraft_engine::nodes::PortKind::Color {
                // A blue-to-sand palette distinguishes color inputs from the grayscale height
                color.get_or_insert_with(|| gray.map(Kind::Color, |pixel| [0.15 + 0.7 * pixel[0], 0.35 + 0.3 * pixel[0], 0.8 - 0.5 * pixel[0], 1.0])).clone()
            } else if index == 1 {
                gray.map(Kind::Gray, |v| [1.0 - v[0], 0.0, 0.0, 0.0])
            } else {
                gray.clone()
            })
        })
        .collect();

    let params = resolve_params(def, &BTreeMap::new());
    let ctx = CookContext {
        input_formats: &[],
        format: materialcraft_engine::core::OutputFormat::U16,
        w: side,
        h: side,
        seed: 3,
        tile: true,
        inputs: &inputs,
        params: &params,
        resource: &no_resource,
        vars: &variables,
    };

    let images = (def.cook)(&ctx).ok()?;
    Some(crate::graph_pixels::rgba8(&images.first()?.resize(side, side, true), true))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_node_faces_keep_fine_alternating_detail_and_alpha() {
        let image = Image::generate(256, 128, Kind::Color, |x, y| {
            let value = ((x + y) % 2) as f32;
            [value, value, value, 0.5]
        });
        let average = Image::filled(8, 8, Kind::Color, [0.5; 4]);

        assert_eq!(color_image(&image, 8), color_image(&average, 8));
    }

    #[test]
    fn thumbnail_brightness_is_independent_of_thin_stripe_alignment() {
        let thumbnail = |phase| color_image(&Image::gray(512, 128, |x, _| f32::from(u8::from(x % 32 == phase))), 16);
        let aligned = thumbnail(0);
        assert!(aligned.pixels[0].r() > 0);
        assert_eq!(aligned, thumbnail(3));
    }

    #[test]
    fn node_faces_preserve_filtered_pixels_and_alpha_at_each_thumbnail_size() {
        for kind in [Kind::Gray, Kind::Color] {
            let image = Image::generate_uv(6, 4, kind, |u, v| [u * v, 1.0 - v, u, v]);
            for side in [2, 5, 9] {
                let resized = image.resize(side, side, true);
                let expected = ColorImage::from_rgba_unmultiplied([side as usize; 2], &crate::graph_pixels::rgba8(&resized, true));
                assert_eq!(color_image(&image, side), expected);
            }
        }
    }
}
