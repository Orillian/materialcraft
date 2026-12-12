//! The library: a category tree on the left (Favorites, then the library's categories and
//! sub-categories), the matching entries as preview tiles (or a list) on the right, with search and
//! filters. Drag an entry into the graph, or double-click it to add it. Entries the open graph
//! can't take, and library nodes MaterialCraft doesn't have yet, are dimmed.

use std::collections::HashMap;

use std::sync::Arc;

use craft_behavior::dock::SplitSize;
use craft_behavior::{Axis, DisplayOrder, IconId, ItemSource, Selection, SelectionChange};
use craft_theme::variant::Tone;
use craft_theme::{Rgba, Tokens};
use craft_ui::buttons::IconButton;
use craft_ui::contract::{
    ActivateOn, Bind, CollectionEvent, LeadSource, ListDrag, Props as _, SelectMode, Show as _, ShowCollection as _, ShowContainer as _, SizeLimits, Sizing,
    Trigger,
};
use craft_ui::docking::tree::FrameRules;
use craft_ui::docking::{SplitArea, SplitFramesCx as _};
use craft_ui::layout_components::{Row, Stack};
use craft_ui::list::{List, ListRow, RowInk, ThumbAspect, ThumbSize};
use craft_ui::menu::{Menu, MenuItem};
use craft_ui::primitives::{ContentPainterCx, IconSpec, Priority, TextureState, ThumbPaint, ThumbRequest};
use craft_ui::runtime::env::Env;
use craft_ui::style::{DataColor, StyleCx, TokenGroup, rgba_color};
use craft_ui::text::TextField;
use craft_ui::tile_grid::{BadgeKind, BadgeSlot, Tile, TileBadge, TileGrid, TileStatus};
use egui::{Rect, Response, Ui, vec2};
use materialcraft_engine::node_library::CATEGORIES;
use materialcraft_engine::{LibraryCanvas, LibraryEntry, LibraryItem};

use crate::MaterialCraftApp;
use crate::function::library::FunctionLibraryDrag;
mod library_target;
use crate::graph::{LibraryDrag, node_colors::NodeColors};
use crate::i18n::{tr, trf};
use crate::thumbs::{LibraryThumb, Thumbs};
pub(crate) use library_target::LibraryTarget;

/// The category key of the Favorites row
pub(crate) const FAVORITES: &str = "@favorites";

/// The panes of the library's split area.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum LibraryPane {
    /// The category tree.
    Tree,
    /// The entries as tiles or rows.
    Tiles,
}

/// The accent of an entry's tile by category: data colours, one set for every theme.
#[derive(Clone, Debug, TokenGroup)]
#[group(path = "materialcraft.library")]
pub(crate) struct CategoryColors {
    /// Graph items, atomic and FX-Map nodes, and anything unknown.
    neutral: Rgba,
    /// Functions and values.
    function: Rgba,
    /// Pattern generators.
    pattern: Rgba,
    /// Noise generators.
    noise: Rgba,
    /// Filters.
    filter: Rgba,
    /// Material filters and PBR materials.
    material: Rgba,
    /// Mesh-based generators.
    mesh: Rgba,
    /// Spline and path tools.
    spline: Rgba,
    /// 3D view tools.
    view: Rgba,
}

impl CategoryColors {
    /// The group's values; the same for every theme.
    fn derive(_: &Tokens) -> Self {
        Self {
            neutral: Rgba::rgb(0x5c, 0x62, 0x6e),
            function: Rgba::rgb(0x4a, 0x5a, 0x8a),
            pattern: Rgba::rgb(0xb3, 0x5a, 0x2c),
            noise: Rgba::rgb(0xa8, 0x3c, 0x34),
            filter: Rgba::rgb(0x3b, 0x7f, 0x4c),
            material: Rgba::rgb(0x3a, 0x66, 0xb0),
            mesh: Rgba::rgb(0x7a, 0x4f, 0x9e),
            spline: Rgba::rgb(0x2f, 0x86, 0x8a),
            view: Rgba::rgb(0x8a, 0x76, 0x2f),
        }
    }

    /// The accent of an entry category.
    fn of(&self, category: &str) -> Rgba {
        match category.split('/').next().unwrap_or("") {
            "Function nodes" | "Functions" | "MCF functions" | "Values" => self.function,
            "Texture generators" if category.ends_with("Patterns") => self.pattern,
            "Texture generators" => self.noise,
            "Filters" => self.filter,
            "Material filters" | "PBR materials" => self.material,
            "Mesh-based generators" => self.mesh,
            "Spline & Path tools" => self.spline,
            "3D view" => self.view,
            _ => self.neutral,
        }
    }
}

/// Choose the icon for a known category or fall back to a folder.
fn category_icon(category: &str) -> IconId {
    IconId::new(match category {
        FAVORITES => "star",
        "Graph items" => "flow-arrow",
        "Atomic nodes" => "web_colors",
        "FxMap nodes" | "Material filters/Effects" => "sparkles",
        "Function nodes" => "function",
        "Texture generators" => "dice-five",
        "Texture generators/Noises" => "cloud",
        "Texture generators/Patterns" => "checkerboard",
        "Filters" => "adjustments",
        "Filters/Adjustments" => "circle-half-tilt",
        "Filters/Blending" | "Material filters/Blending" => "blend",
        "Filters/Blurs" => "droplet",
        "Filters/Channels" => "layers",
        "Filters/Effects" => "wand",
        "Filters/Normal map" => "compass",
        "Filters/Tiling" => "grid",
        "Filters/Transforms" | "Material filters/Transforms" => "bounding-box",
        "Material filters" => "sphere",
        "Material filters/1-click" => "cursor-click",
        "Material filters/PBR utilities" => "wrench",
        "Material filters/Scan processing" => "scan",
        "Mesh-based generators" => "pentagon",
        "Mesh-based generators/Mask generators" => "cube-transparent",
        "Mesh-based generators/Weathering" => "cloud-rain",
        "Mesh-based generators/Utilities" => "toolbox",
        "Spline & Path tools" | "Spline & Path tools/Spline tools" => "spline",
        "Spline & Path tools/Path tools" => "path",
        "MCF functions" => "math-operations",
        "Functions" => "wave-sine",
        "3D view" => "globe",
        "3D view/HDRI environments" => "globe-hemisphere-west",
        "3D view/HDRI tools" => "sun",
        "PBR materials" => "contrast",
        "Values" => "hash",
        _ => match category.split('/').next().unwrap_or("") {
            "Function nodes" | "MCF functions" | "Values" => "open",
            "Functions" => "wave-sine",
            "PBR materials" => "circle",
            _ => "folder",
        },
    })
}

/// The icon of an entry without a picture: its own for the graph items, else its category's.
fn entry_icon(entry: &LibraryEntry) -> IconId {
    match &entry.item {
        LibraryItem::Comment => IconId::new("note"),
        LibraryItem::Frame => IconId::new("artboard"),
        LibraryItem::Pin => IconId::new("pin"),
        LibraryItem::Node { def } if def == "dot" => IconId::new("dot-outline"),
        _ => category_icon(&entry.category),
    }
}

/// The library's entries for the open session; the session shares one list until its packages change.
pub(crate) fn entries(app: &mut MaterialCraftApp) -> Arc<Vec<LibraryEntry>> {
    app.session.library_entries()
}

/// The grid of library tiles, before its entries and events: large thumbnails (the app's own `size.thumb.lg`), so a
/// column of tiles stands beside the tree in a docked panel.
fn tile_grid<'a>() -> TileGrid<'a, String> {
    TileGrid::<String>::new(tr("Library entries")).thumb_size(ThumbSize::Large).name_lines(2)
}

/// The room the library's panes need: the tree one control wide, the tiles one tile column.
fn pane_minimums(ui: &Ui) -> (f32, f32) {
    let env = Env::of(ui);
    let control = StyleCx::of_env(ui.ctx(), &env).control().height;
    (control, tile_grid().column_width(ui))
}

/// Draw the shared library tree and search results for the active editor.
///
/// Every pass applies only the events its own widgets reported, so a second pass in a frame adds nothing twice.
pub fn show(app: &mut MaterialCraftApp, ui: &mut Ui) {
    let target = Arc::new(LibraryTarget::of(app));
    let all = entries(app);
    search_row(app, ui, &target);

    let (tree_min, tiles_min) = pane_minimums(ui);
    let room = ui.available_width();
    // Unless dragged, the tree takes what the tiles leave: one column of tiles in a narrow panel
    let width = if app.ui.library_tree_width > 0.0 { app.ui.library_tree_width } else { (room * 0.6).clamp(120.0, 230.0) };
    let limits = move |pane: &LibraryPane| {
        SizeLimits::at_least(match pane {
            LibraryPane::Tree => vec2(tree_min, 0.0),
            LibraryPane::Tiles => vec2(tiles_min, 0.0),
        })
    };
    let stripless = |_: &LibraryPane| true;
    let rules = FrameRules::new(&limits).stripless(&stripless);
    // The rules read only the two minimums, so their bits are the revision.
    let revision = u128::from(tree_min.to_bits()) << 32 | u128::from(tiles_min.to_bits());
    let split = SplitArea::pair(tr("Library"), Axis::X, (LibraryPane::Tree, LibraryPane::Tiles), SplitSize::FixedFirst(width), rules, revision)
        .divider_label(tr("Library divider"))
        .show(ui, |ui, body| {
            for (pane, rect) in body.group_frames::<LibraryPane>() {
                Stack::new().show_at(ui, rect, |ui, _| match pane {
                    LibraryPane::Tree => {
                        let version = egui::Id::unique((
                            app.session.document_id,
                            app.session.revision(),
                            app.session.library_generation(),
                            &app.ui.library_category,
                            &app.ui.library_expanded,
                            app.ui.library_favorites.len(),
                            &app.ui.prefs.language,
                        ))
                        .value();
                        let tree = CategoryTree { version, app, entries: &all };
                        craft_ui::contract::MemoView::new("library-categories", tree, |tree, ui| category_tree(tree.app, ui, tree.entries)).show(ui);
                    }
                    LibraryPane::Tiles => items(app, ui, &all, &target),
                });
            }
        });
    for event in split.output.pair_size() {
        if let Some(SplitSize::FixedFirst(first)) = event.value() {
            app.ui.library_tree_width = *first;
        }
    }
    if split.output.reset.is_some() {
        app.ui.library_tree_width = 0.0;
    }
}

/// The search field with the filter, favourite, reload and view buttons, across the panel: the field takes what the
/// buttons leave.
fn search_row(app: &mut MaterialCraftApp, ui: &mut Ui, target: &LibraryTarget) {
    Row::new().fill_width().show(ui, |ui, _| {
        let hint = match target.canvas {
            LibraryCanvas::Function => tr("Search functions"),
            LibraryCanvas::Pattern => tr("Search FX-Map nodes"),
            LibraryCanvas::Any | LibraryCanvas::Material => tr("Search"),
        };
        let _ = TextField::search(tr("Search the library"), Bind::bound(&mut app.ui.library_search)).placeholder(hint).sizing(Sizing::FillWidth).show(ui);
        filter_menu(app, ui);
        let selected = app.ui.library_selected.clone();
        let favorite = selected.as_ref().is_some_and(|id| app.ui.library_favorites.contains(id));
        let tooltip = if favorite { tr("Remove from Favorites") } else { tr("Add to Favorites") };
        let star = IconButton::new(IconId::new("star")).label(tooltip).tooltip(tooltip).enabled(selected.is_some()).selected(favorite).show(ui);
        if star.clicked()
            && let Some(id) = selected
        {
            toggle_favorite(app, &id);
        }
        if IconButton::new(IconId::new("refresh")).label(tr("Reload library")).tooltip(tr("Reload library")).show(ui).clicked() {
            app.run("library.reload", serde_json::json!({}));
        }
        for (as_list, icon, label) in [(false, "grid", tr("Icons")), (true, "list", tr("List"))] {
            let on = app.ui.prefs.library_list == as_list;
            if IconButton::new(IconId::new(icon)).label(label).tooltip(label).selected(on).show(ui).clicked() {
                app.ui.prefs.library_list = as_list;
            }
        }
    });
}

/// Expose availability and canvas filters without changing the selected category. A `ui.library.filter` request
/// opens or closes the menu through its `open` binding; it is cleared once the menu reports closed.
fn filter_menu(app: &mut MaterialCraftApp, ui: &mut Ui) {
    let filtered = !app.ui.library_show_missing || !app.ui.library_show_other;
    let funnel = IconButton::new(IconId::new("funnel")).label(tr("Filter")).tooltip(tr("Filter")).selected(filtered).show(ui).response;
    let request = app.hooks.library_filter;
    app.hooks.library_filter_shown = request.is_some();
    let mut want = request.unwrap_or(false);
    let menu = Menu::new(tr("Filter")).opened_by(&funnel, if request.is_some() { Trigger::Manual } else { Trigger::Press });
    let menu = if request.is_some() { menu.open(Bind::bound(&mut want)) } else { menu };
    let shown = menu.show(ui, |ui, _| {
        let missing = app.ui.library_show_missing;
        if MenuItem::new(tr("Show nodes not in MaterialCraft yet")).check(missing).show(ui).ran {
            app.ui.library_show_missing = !missing;
        }
        let other = app.ui.library_show_other;
        if MenuItem::new(tr("Show nodes for other graph types")).check(other).show(ui).ran {
            app.ui.library_show_other = !other;
        }
    });
    if request == Some(false) || (request.is_some() && shown.output.closed.is_some()) {
        app.hooks.library_filter = None;
    }
}

/// Toggle an entry while bounding the saved favorites list.
fn toggle_favorite(app: &mut MaterialCraftApp, id: &str) {
    if let Some(index) = app.ui.library_favorites.iter().position(|favorite| favorite == id) {
        app.ui.library_favorites.remove(index);
    } else if app.ui.library_favorites.len() < 512 {
        app.ui.library_favorites.push(id.to_string());
    }
}

/// Persist the expansion state of one category.
fn set_open(app: &mut MaterialCraftApp, category: &str, open: bool) {
    if open {
        app.ui.library_expanded.insert(category.to_string());
    } else {
        app.ui.library_expanded.remove(category);
    }
}

/// How many entries a category holds, its sub-categories included
fn count(entries: &[LibraryEntry], category: &str) -> usize {
    entries.iter().filter(|entry| entry.category == category || entry.category.strip_prefix(category).is_some_and(|rest| rest.starts_with('/'))).count()
}

/// One row of the category tree.
struct CategoryRow {
    /// The category key the row selects.
    category: String,
    /// The translated name.
    label: String,
    /// 0 for a top category, 1 for a sub-category.
    depth: usize,
    /// `Some(open)` for a category with sub-categories.
    open: Option<bool>,
    /// The entries the category holds.
    count: usize,
}

/// The tree's rows in display order, keyed by category: Favorites, the known categories with the sub-categories of
/// the open ones, then the categories packages add in the order the entries first name them.
struct CategoryRows(Vec<CategoryRow>);

impl CategoryRows {
    /// The rows for `entries` under the app's expanded set.
    fn of(app: &MaterialCraftApp, entries: &[LibraryEntry]) -> Self {
        let row = |label: &str, category: &str, depth: usize, open: Option<bool>, count: usize| CategoryRow {
            category: category.to_string(),
            label: tr(label).to_string(),
            depth,
            open,
            count,
        };
        let mut rows = vec![row("Favorites", FAVORITES, 0, None, app.ui.library_favorites.len())];
        for (top, subs) in CATEGORIES {
            let open = (!subs.is_empty()).then(|| app.ui.library_expanded.contains(*top));
            rows.push(row(top, top, 0, open, count(entries, top)));
            if open == Some(true) {
                for sub in *subs {
                    let category = format!("{top}/{sub}");
                    rows.push(row(sub, &category, 1, None, count(entries, &category)));
                }
            }
        }
        let mut extra: Vec<&str> = Vec::new();
        for entry in entries {
            let top = entry.category.split('/').next().unwrap_or("");
            if !top.is_empty() && !CATEGORIES.iter().any(|(name, _)| *name == top) && !extra.contains(&top) {
                extra.push(top);
            }
        }
        rows.extend(extra.into_iter().map(|top| row(top, top, 0, None, count(entries, top))));
        CategoryRows(rows)
    }
}

impl DisplayOrder<String> for CategoryRows {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn key(&self, at: usize) -> String {
        self.0[at].category.clone()
    }

    fn index_of(&self, key: &String) -> Option<usize> {
        self.0.iter().position(|row| &row.category == key)
    }

    fn depth(&self, at: usize) -> usize {
        self.0[at].depth
    }

    fn has_children(&self, at: usize) -> bool {
        self.0[at].open.is_some()
    }

    fn open(&self, at: usize) -> bool {
        self.0[at].open == Some(true)
    }
}

impl ItemSource<String> for CategoryRows {}

/// Draw known categories first, followed by categories supplied by packages.
#[derive(craft_ui::contract::MemoProps)]
struct CategoryTree<'a> {
    version: u64,
    #[memo_props(covered_by = "version", reason = "the tree reads the selected category, open rows and favorite count")]
    app: &'a mut MaterialCraftApp,
    #[memo_props(covered_by = "version", reason = "the library generation and the active package version cover the resolved entries")]
    entries: &'a [LibraryEntry],
}

fn category_tree(app: &mut MaterialCraftApp, ui: &mut Ui, entries: &[LibraryEntry]) {
    let rows = CategoryRows::of(app, entries);
    let selection = rows.index_of(&app.ui.library_category).map_or_else(Selection::default, |_| Selection::single(app.ui.library_category.clone()));
    let list = List::<String>::new(tr("Library categories")).tree(true).select(SelectMode::Single).selection(Bind::given(selection));
    let out = list.show_items(ui, &rows, &mut |category, _| {
        let Some(row) = rows.0.iter().find(|row| &row.category == category) else { return ListRow::new("") };
        let name = &row.label;
        let tip = trf("{name}: {count} entries", &[("name", name), ("count", &row.count)]);
        let item = ListRow::new(name.clone()).icon(IconSpec::svg(category_icon(&row.category))).depth(row.depth).tooltip(tip);
        match row.open {
            Some(open) => item.group(open),
            None => item,
        }
    });
    for event in out.events {
        match event {
            // A click on a closed group selects it and opens it
            CollectionEvent::Selection { change: SelectionChange::Set(keys), by, .. } => {
                if let Some(category) = keys.last() {
                    app.ui.library_category = category.clone();
                    let closed_group = rows.0.iter().any(|row| &row.category == category && row.open == Some(false));
                    if matches!(by, LeadSource::Pointer) && closed_group {
                        set_open(app, category, true);
                    }
                }
            }
            // A click on the selected group toggles it
            CollectionEvent::Picked { key, .. } => {
                if let Some(open) = rows.0.iter().find(|row| row.category == key).and_then(|row| row.open) {
                    set_open(app, &key, !open);
                }
            }
            CollectionEvent::Open(change) => set_open(app, &change.key, change.open),
            _ => {}
        }
    }
}

/// The last filtered display order. Holding only a weak catalog identity lets replaced packages be released.
pub(crate) struct LibraryRows {
    catalog: std::sync::Weak<Vec<LibraryEntry>>,
    language: craft_i18n::Lang,
    search: String,
    category: String,
    favorites: Vec<String>,
    canvas: Option<LibraryCanvas>,
    show_missing: bool,
    order: Vec<usize>,
    at: HashMap<String, usize>,
}

fn visible(app: &mut MaterialCraftApp, entries: &Arc<Vec<LibraryEntry>>, target: &LibraryTarget) -> Arc<LibraryRows> {
    let language = crate::i18n::lang();
    let search = app.ui.library_search.trim();
    let category = if search.is_empty() { app.ui.library_category.as_str() } else { "" };
    let favorites: &[String] = if category == FAVORITES { &app.ui.library_favorites } else { &[] };
    let canvas = (!app.ui.library_show_other).then_some(target.canvas);
    let show_missing = app.ui.library_show_missing;
    if let Some(rows) = &app.library_rows
        && rows.catalog.as_ptr() == Arc::as_ptr(entries)
        && rows.language == language
        && rows.search == search
        && rows.category == category
        && rows.favorites == favorites
        && rows.canvas == canvas
        && rows.show_missing == show_missing
    {
        return Arc::clone(rows);
    }

    let translations = crate::i18n::host_i18n();
    let query = search.to_lowercase();
    let mut order: Vec<_> = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| {
            if (!show_missing && entry.missing.is_some()) || canvas.is_some_and(|canvas| entry.canvas != LibraryCanvas::Any && entry.canvas != canvas) {
                return false;
            }
            if !query.is_empty() {
                return translations.t(language, &entry.label).to_lowercase().contains(&query) || entry.id.to_lowercase().contains(&query);
            }
            match category {
                "" => true,
                FAVORITES => favorites.contains(&entry.id),
                category => entry.category == category || entry.category.strip_prefix(category).is_some_and(|rest| rest.starts_with('/')),
            }
        })
        .map(|(index, _)| index)
        .collect();
    order.sort_by_cached_key(|&index| (translations.t(language, &entries[index].label).to_lowercase(), entries[index].id.as_str()));
    let at = order.iter().enumerate().map(|(row, &index)| (entries[index].id.clone(), row)).collect();
    let rows = Arc::new(LibraryRows {
        catalog: Arc::downgrade(entries),
        language,
        search: search.into(),
        category: category.into(),
        favorites: favorites.to_vec(),
        canvas,
        show_missing,
        order,
        at,
    });
    app.library_rows = Some(Arc::clone(&rows));
    rows
}

/// The visible entries as the display order of a collection, keyed by entry id.
struct EntryRows<'a> {
    entries: &'a [LibraryEntry],
    rows: &'a LibraryRows,
}

impl<'a> EntryRows<'a> {
    /// The entry with id `id`.
    fn get(&self, id: &str) -> Option<&'a LibraryEntry> {
        self.rows.at.get(id).map(|at| &self.entries[self.rows.order[*at]])
    }
}

impl DisplayOrder<String> for EntryRows<'_> {
    fn len(&self) -> usize {
        self.rows.order.len()
    }

    fn key(&self, at: usize) -> String {
        self.entries[self.rows.order[at]].id.clone()
    }

    fn index_of(&self, key: &String) -> Option<usize> {
        self.rows.at.get(key).copied()
    }
}

impl ItemSource<String> for EntryRows<'_> {}

/// What dragging `entry` from the library carries for the library canvases, when the open graph takes it.
fn library_payload(target: &LibraryTarget, entry: &LibraryEntry) -> Option<LibraryDrag> {
    match &entry.item {
        LibraryItem::Operation { .. } | LibraryItem::FunctionInstance { .. } | LibraryItem::Pattern { .. } => None,
        _ => target.takes(entry).then(|| LibraryDrag(entry.id.clone())),
    }
}

/// What dragging `entry` carries for the Function canvas, when the open graph takes it.
fn function_payload(target: &LibraryTarget, entry: &LibraryEntry) -> Option<FunctionLibraryDrag> {
    if !target.takes(entry) {
        return None;
    }
    match &entry.item {
        LibraryItem::Operation { operation } => Some(FunctionLibraryDrag::Operation(operation.clone())),
        LibraryItem::FunctionInstance { package, graph } => Some(FunctionLibraryDrag::Instance { package: package.clone(), graph: graph.clone() }),
        _ => None,
    }
}

/// The picture of an entry: its cooked thumbnail through the library's store.
struct Pictures<'a> {
    thumbs: &'a Thumbs,
    ctx: egui::Context,
    source: crate::thumbs::LibrarySource,
    request: ThumbRequest,
}

/// Paints one entry's thumbnail in the rect it is given.
type ThumbPainter = Box<dyn FnOnce(&ContentPainterCx, Rect)>;

impl Pictures<'_> {
    /// The painter of `entry`'s thumbnail when it has one to show now (the cooked picture, or an older one standing in).
    /// Only the entries the collection asks for are cooked, which are the ones in view.
    fn of(&self, entry: &LibraryEntry) -> Option<ThumbPainter> {
        let key = match &entry.item {
            LibraryItem::Node { def } if entry.missing.is_none() && def != "dot" => LibraryThumb::Node(def.clone()),
            LibraryItem::Instance { package, graph } if entry.missing.is_none() => LibraryThumb::Graph { package: package.clone(), graph: graph.clone() },
            _ => return None,
        };
        let store = self.thumbs.library_thumbs(&self.ctx);
        let state: TextureState = store.state(&self.ctx, &self.source, &key, &self.request, Priority::VISIBLE);
        state.shown()?;
        Some(Box::new(move |cx, rect| {
            store.paint(cx, rect, &state, &ThumbPaint::default());
        }))
    }
}

/// The tooltip of an entry: its name, category and description, then why the open graph can't take it.
fn entry_tooltip(target: &LibraryTarget, entry: &LibraryEntry) -> String {
    let mut tip = format!("{}\n{}", entry.label, tr(&entry.category));
    if !entry.description.is_empty() {
        tip.push_str(&format!("\n\n{}", entry.description));
    }
    if let Some(reason) = target.refusal(entry).or_else(|| entry.warning.clone()) {
        tip.push_str(&format!("\n\n{reason}"));
    }
    tip
}

/// Apply the events of the entries collection: selection, and the entry a double click adds.
fn entry_events<E>(app: &mut MaterialCraftApp, events: Vec<CollectionEvent<String, E>>, rows: &EntryRows<'_>, target: &LibraryTarget) -> Option<LibraryEntry> {
    let mut add = None;
    for event in events {
        match event {
            CollectionEvent::Selection { change: SelectionChange::Set(keys), .. } => {
                if let Some(id) = keys.last() {
                    app.ui.library_selected = Some(id.clone());
                }
            }
            CollectionEvent::ContextMenu(request) => app.ui.library_selected = Some(request.key),
            CollectionEvent::Activate(id) => add = rows.get(&id).filter(|entry| target.takes(entry)).map(|entry| (*entry).clone()),
            _ => {}
        }
    }
    add
}

/// The context menu of the entry the collection's request names: add it to the graph, or change its star. Both run after the pass.
fn entry_menu(
    app: &MaterialCraftApp,
    ui: &mut Ui,
    opener: &Response,
    key: Option<&str>,
    rows: &EntryRows<'_>,
    target: &LibraryTarget,
) -> (Option<LibraryEntry>, Option<String>) {
    let Some(entry) = key.and_then(|id| rows.get(id)) else { return (None, None) };
    let takes = target.takes(entry);
    let label = if app.ui.library_favorites.contains(&entry.id) { tr("Remove from Favorites") } else { tr("Add to Favorites") };
    let (mut add, mut favorite) = (None, None);

    let _ = Menu::context(tr("Library entry"), opener).show(ui, |ui, _| {
        if MenuItem::new(tr("Add to graph")).enabled(takes).show(ui).ran {
            add = Some(entry.clone());
        }
        if MenuItem::new(label).show(ui).ran {
            favorite = Some(entry.id.clone());
        }
    });
    (add, favorite)
}

/// Draw matching entries and dispatch compatible additions or favorite changes.
fn items(app: &mut MaterialCraftApp, ui: &mut Ui, entries: &Arc<Vec<LibraryEntry>>, target: &Arc<LibraryTarget>) {
    let order = visible(app, entries, target);
    let rows = EntryRows { entries, rows: &order };
    let empty = match app.ui.library_category.as_str() {
        FAVORITES if app.ui.library_search.trim().is_empty() => tr("Select an entry and click the star to add it to Favorites"),
        category if app.ui.library_search.trim().is_empty() && !category.is_empty() => tr("Nothing in this category yet"),
        _ => tr("Nothing matches"),
    };
    let ctx = ui.ctx().clone();
    let env = Env::of(ui);
    let cx = StyleCx::of_env(&ctx, &env);
    let (nodes, categories) = (cx.token_group::<NodeColors>(), cx.token_group::<CategoryColors>());
    let request = ThumbRequest::for_cell(tile_grid().cell_picture_side(ui), ctx.pixels_per_point());
    let pictures = Pictures { thumbs: &app.thumbs, ctx: ctx.clone(), source: app.thumbs.library_source(&app.session.library), request };
    let selection =
        app.ui.library_selected.as_ref().filter(|id| rows.index_of(id).is_some()).map_or_else(Selection::default, |id| Selection::single(id.clone()));
    let hue = |entry: &LibraryEntry| match &entry.item {
        LibraryItem::Node { def } if entry.missing.is_none() => nodes.header(def),
        _ => categories.of(&entry.category),
    };
    let (for_canvas, for_function) = (entries.clone(), entries.clone());
    let (canvas_target, function_target) = (target.clone(), target.clone());
    let library_drag =
        move |drag: &ListDrag<String>| for_canvas.iter().find(|entry| entry.id == drag.grabbed).and_then(|entry| library_payload(&canvas_target, entry));
    let function_drag =
        move |drag: &ListDrag<String>| for_function.iter().find(|entry| entry.id == drag.grabbed).and_then(|entry| function_payload(&function_target, entry));
    let favorites = &app.ui.library_favorites;

    let (add, favorite) = if app.ui.prefs.library_list {
        let out = List::<String>::new(tr("Library entries"))
            .select(SelectMode::Single)
            .selection(Bind::given(selection))
            .activate(ActivateOn::DoubleClick)
            .empty(empty)
            .drag_payload(library_drag)
            .drag_payload(function_drag)
            .show_items(ui, &rows, &mut |id, _| {
                let Some(entry) = rows.get(id) else { return ListRow::new("") };
                let mut row = ListRow::new(entry.label.clone()).tooltip(entry_tooltip(target, entry));
                row = match pictures.of(entry) {
                    Some(paint) => row.thumb(ThumbSize::Small, paint),
                    None => row.icon(IconSpec::svg(entry_icon(entry))),
                };
                if !target.takes(entry) {
                    row = row.ink(RowInk::Muted);
                }
                // A favourite shows its star at the row's end, as in tile view; a warning takes the place
                if favorites.contains(&entry.id) {
                    row = row.trailing_icon(IconId::new("star"), tr("Favorite"));
                }
                if let Some(warning) = &entry.warning {
                    row = row.trailing_icon(IconId::new("warning"), warning.clone()).trailing_tone(Tone::Warn);
                }
                row
            });
        let menu_key = out.menu.as_ref().map(|request| request.key.clone());
        let picked = entry_events(app, out.events, &rows, target);
        let (add, favorite) = entry_menu(app, ui, &out.response, menu_key.as_deref(), &rows, target);
        (picked.or(add), favorite)
    } else {
        let out = tile_grid()
            .select(SelectMode::Single)
            .selection(Bind::given(selection))
            .empty(empty)
            .drag_payload(library_drag)
            .drag_payload(function_drag)
            .show_items(ui, &rows, &mut |id, _| {
                let Some(entry) = rows.get(id) else { return Tile::new("") };
                let mut tile = Tile::new(entry.label.clone()).tooltip(entry_tooltip(target, entry)).hue(DataColor::new(rgba_color(hue(entry))));
                tile = match pictures.of(entry) {
                    Some(paint) => tile.thumb(ThumbAspect::SQUARE, paint),
                    None => tile.icon(entry_icon(entry)),
                };
                if !target.takes(entry) {
                    tile = tile.dimmed();
                }
                // A favourite's star sits in the picture's top end corner, as in 0.4.1
                if favorites.contains(&entry.id) {
                    tile = tile.badge(TileBadge::new(BadgeSlot::EndTop, BadgeKind::Glyph(IconId::new("star")), Tone::Neutral, Some(tr("Favorite").into())));
                }
                if entry.missing.is_some() {
                    tile = tile.badge(TileBadge::new(
                        BadgeSlot::EndTop,
                        BadgeKind::Glyph(IconId::new("clock")),
                        Tone::Neutral,
                        Some(tr("Not in MaterialCraft yet").into()),
                    ));
                }
                match &entry.warning {
                    Some(warning) => tile.status(TileStatus::Offline(Some(warning.clone().into()))),
                    None => tile,
                }
            });
        let opener = out.response.response.clone();
        let menu_key = out.response.menu.as_ref().map(|request| request.key.clone());
        let picked = entry_events(app, out.response.events, &rows, target);
        let (add, favorite) = entry_menu(app, ui, &opener, menu_key.as_deref(), &rows, target);
        (picked.or(add), favorite)
    };
    if let Some(id) = favorite {
        toggle_favorite(app, &id);
    }
    if let Some(entry) = add {
        add_entry(app, &entry);
    }
}

/// Add `entry` to the open graph: native nodes next to the selection, the rest in the view
pub(crate) fn add_entry(app: &mut MaterialCraftApp, entry: &LibraryEntry) {
    if entry.canvas == LibraryCanvas::Any {
        let target = crate::annotation::target(app);
        crate::annotation::activate(app, target);
        let camera = crate::annotation::camera(app);
        let at = [camera.center.x as f32, camera.center.y as f32];
        if let Some(result) = app.run("library.add", serde_json::json!({"entry": entry.id, "at": at, "snapToGrid": app.ui.prefs.snap_to_grid})) {
            let id = result["result"]["id"].as_u64().and_then(|id| u32::try_from(id).ok());
            let selection = if app.session.annotation_selection.is_some() { Vec::new() } else { id.into_iter().collect() };
            if let Some(editor) = &mut app.function_editor {
                editor.selection = selection.clone();
                editor.selected_wires = craft_behavior::Selection::default();
            }
            if let Some(editor) = &mut app.pattern_editor {
                editor.selection = selection;
                editor.selected_wires = craft_behavior::Selection::default();
            }
        }
        return;
    }

    match &entry.item {
        LibraryItem::Operation { operation } => crate::function::library::add(app, &FunctionLibraryDrag::Operation(operation.clone())),
        LibraryItem::FunctionInstance { package, graph } => {
            crate::function::library::add(app, &FunctionLibraryDrag::Instance { package: package.clone(), graph: graph.clone() })
        }
        LibraryItem::Pattern { kind } => crate::pattern::library::add(app, *kind),
        LibraryItem::Node { def } => crate::graph::add_node_near_selection(app, def),
        _ => crate::graph::add_entry_in_view(app, &entry.id),
    }
}

#[cfg(test)]
#[path = "library.test.rs"]
mod tests;
