use super::annotations::{self, AnnotationLayers};
use super::canvas_events;
use super::node_colors::NodeColors;
use super::node_kind::MaterialKind;
use super::search::SearchEditor;
use super::{LibraryDrag, PortHit, WireRef, wire_id};
use crate::MaterialCraftApp;
use crate::commands::GRAPH_SCOPE;
use crate::explorer::ExplorerTarget;
use crate::graph_drag_payload::GraphDragPayload;
use crate::i18n::tr;
use crate::state::{GraphCamera, graph_zoom};
use craft_behavior::kurbo::{Point, Rect as DocRect, Vec2 as DocVec};
use craft_behavior::{CanvasView, Selection};
use craft_theme::variant::Tone;
use craft_ui::canvas::{Canvas, NavigationOptions, ViewCommands, ViewRequest, ViewTarget, WheelScheme, canvas_space};
use craft_ui::canvas_controls::CanvasGrid;
use craft_ui::contract::{Bind, DropKind, DropPlace, Props as _, Show as _, ShowCollection as _, ShowContainer as _, SpaceAction};
use craft_ui::display::Text;
use craft_ui::graph::{
    AnnotationRect, Node, NodeGraph, NodeGraphResponse, NodeId as GraphNodeId, NodeKind, NodeTextBounds, PortLabels, PortRef, Wire, wire_controls,
};
use craft_ui::runtime::env::{Env, with_env};
use craft_ui::style::{DataColor, StyleCx, TypeRole, rgba_color};
use egui::{Pos2, Rect, Ui, pos2, vec2};
use egui_phosphor::regular as icon;
use materialcraft_engine::core::NodeId;
use materialcraft_engine::nodes::PortKind;
use std::collections::{HashMap, HashSet};

/// The graph panel: toolbar row and canvas
pub fn show(app: &mut MaterialCraftApp, ui: &mut Ui) {
    if ui.rect_contains_pointer(ui.available_rect_before_wrap()) && ui.input(|input| input.pointer.primary_pressed() || input.pointer.secondary_pressed()) {
        app.inspected_graph = None;
        app.inspected_folder = None;
    }

    app.reconcile_editors();
    if !crate::pattern::active(app) {
        app.pattern_editor = None;
        if app.session.graph().is_ok_and(|graph| graph.function.is_some()) {
            let target = crate::function::FunctionTarget::Graph;
            if app.function_editor.as_ref().is_none_or(|editor| editor.target != target) {
                app.function_editor = Some(crate::function::FunctionEditor::standalone(app.session.graph));
            }
        } else if app.function_editor.as_ref().is_some_and(|editor| matches!(editor.target, crate::function::FunctionTarget::Graph)) {
            app.function_editor = None;
        }
    }

    crate::annotation::activate(app, crate::annotation::target(app));
    super::toolbar::show(app, ui);
    if app.function_editor.is_some() {
        crate::function::show_graph(app, ui);
        return;
    }

    if crate::pattern::active(app) {
        crate::pattern::show(app, ui);
        return;
    }

    canvas(app, ui);
}

/// The fit cap in points per graph unit: Fit on Screen never magnifies a small graph past it.
const FIT_CAP: f64 = 1.5;
/// The graph units fitting leaves around the nodes.
pub(super) const FIT_PAD: f64 = 40.0;

/// The screen margin the framework leaves around the bounds Fit Layers frames, in points.
const LAYERS_MARGIN: f64 = 20.0;

/// How far above a frame its title reaches, in graph units: the fit keeps the title in view.
const FRAME_TITLE: f32 = 32.0;

/// The minor lines per major step of the drawn grid: the minor lines lie on the snap grid (`graph.grid.size`), the major
/// ones every `GRID_SUBDIVISIONS` of them.
const GRID_SUBDIVISIONS: u32 = 8;

/// Keep labels legible until the card itself becomes too small to contain them.
fn node_text(zoom: f32) -> NodeTextBounds {
    let card_side = super::node_kind::NODE_W * zoom;
    NodeTextBounds::default().title(7.0_f32.min(card_side), 16.0).footer(5.5_f32.min(card_side), 13.0)
}

/// One port of a node as the canvas publishes it: id, label, value kind and whether it is an output.
type PortInfo = (String, String, PortKind, bool);

/// The pass's nodes, in `graph.nodes` order: the framework graph's `NodeId(i)` is entry `i` of every list here, and
/// none is sorted or filtered apart from the others.
#[derive(Default)]
struct NodeList {
    ids: Vec<NodeId>,
    rows: HashMap<NodeId, usize>,
    /// Each node's card in graph units, moved by the running move preview.
    positions: Vec<Rect>,
    kinds: Vec<MaterialKind>,
    /// Each node's ports in its kind's index order: the inputs, then the outputs.
    ports: Vec<Vec<PortInfo>>,
    failed: Vec<bool>,
    bypassed: Vec<bool>,
    wires: Vec<Wire>,
    /// The reference of each wire, in `wires` order.
    refs: Vec<WireRef>,
    /// Every node and every frame with its title: what Fit on Screen shows.
    extent: DocRect,
}

/// The material graph's nodes and wires for this pass, or nothing when no graph is open.
fn node_list(app: &MaterialCraftApp, layers: &AnnotationLayers, moving: Option<egui::Vec2>) -> Option<NodeList> {
    let graph = app.session.graph().ok()?;
    let index = materialcraft_engine::core::GraphIndex::new(graph);
    let carried = layers.carried().map(|(contents, by)| (contents.nodes.iter().copied().collect::<HashSet<_>>(), by));
    let selected: HashSet<_> = app.session.selection.iter().copied().collect();
    let mut list = NodeList::default();
    let mut bounds = Rect::NOTHING;
    for node in &graph.nodes {
        let (ins, outs) = materialcraft_engine::eval::ports_with_connections(&app.session.pkg, node, index.incoming(node.id).iter().copied());
        let ports = ins.iter().map(|port| (port.id.clone(), port.label.clone(), port.kind, false));
        let ports: Vec<PortInfo> = ports.chain(outs.iter().map(|port| (port.id.clone(), port.label.clone(), port.kind, true))).collect();
        let kind = MaterialKind::new(app, node, ins, outs);
        let mut pos = node.pos;
        if let Some(by) = moving.filter(|_| selected.contains(&node.id)) {
            pos = materialcraft_engine::graph_grid::translate(pos, by.into(), app.session.snap_grid(app.ui.prefs.snap_to_grid));
        }
        let mut rect = kind.rect(pos);
        if let Some((_, by)) = carried.as_ref().filter(|(nodes, _)| nodes.contains(&node.id)) {
            rect = rect.translate(*by);
        }
        bounds = bounds.union(rect);
        list.rows.entry(node.id).or_insert(list.ids.len());
        list.ids.push(node.id);
        list.positions.push(rect);
        list.kinds.push(kind);
        list.ports.push(ports);
        list.failed.push(crate::cook::display_node(app, node.id).is_some_and(|result| result.error.is_some()));
        list.bypassed.push(node.disabled);
    }
    for frame in &graph.frames {
        let [x, y, w, h] = frame.rect;
        bounds = bounds.union(Rect::from_min_size(pos2(x, y - FRAME_TITLE), vec2(w, h + FRAME_TITLE)));
    }
    list.extent = if bounds.is_positive() { doc_rect(bounds) } else { DocRect::ZERO };

    for connection in &graph.connections {
        let (Some(&from), Some(&to)) = (list.rows.get(&connection.from), list.rows.get(&connection.to)) else { continue };
        let port_of = |node: usize, id: &str, output: bool| list.ports.get(node)?.iter().position(|port| port.3 == output && port.0 == id);
        let (Some(from_port), Some(to_port)) = (port_of(from, &connection.from_port, true), port_of(to, &connection.to_port, false)) else { continue };
        let wire: WireRef = (connection.to, connection.to_port.clone());
        let ends = (PortRef::new(GraphNodeId::new(from as u32), from_port), PortRef::new(GraphNodeId::new(to as u32), to_port));
        list.wires.push(Wire::new(wire_id(&wire), ends.0, ends.1));
        list.refs.push(wire);
    }
    Some(list)
}

/// The bounds Fit Layers frames for `layers`: with `FIT_PAD` graph units around them and no screen margin, as Fit on
/// Screen frames the nodes. The framework keeps `LAYERS_MARGIN` points on every side of what it fits, so the padded
/// bounds are narrowed by that margin's share of `room`, the canvas's size in points.
pub(super) fn layers_frame(layers: DocRect, room: egui::Vec2) -> DocRect {
    if layers.area() <= 0.0 {
        return layers;
    }
    let padded = layers.inflate(FIT_PAD, FIT_PAD);
    let share = |side: f32| {
        let side = f64::from(side);
        if side > 2.0 * LAYERS_MARGIN { (side - 2.0 * LAYERS_MARGIN) / side } else { 1.0 }
    };
    DocRect::from_center_size(padded.center(), (padded.width() * share(room.x), padded.height() * share(room.y)))
}

/// A rect in graph units as the canvas's document rect.
fn doc_rect(rect: Rect) -> DocRect {
    DocRect::new(f64::from(rect.min.x), f64::from(rect.min.y), f64::from(rect.max.x), f64::from(rect.max.y))
}

/// The screen point of the graph point `at` through `view`.
fn to_screen(view: &CanvasView, at: Pos2) -> Pos2 {
    view.to_screen(Point::new(f64::from(at.x), f64::from(at.y)))
}

/// The material graph on a `Canvas`: the canvas pans and zooms with no edges, and the framework node graph inside it
/// draws the nodes, wires and annotations and reports the gestures, which `canvas_events` maps onto commands. The
/// body runs twice when the canvas measures first; only the run with a canvas space (the real one) returns the
/// graph's response, so the events, the publish and the queue drop happen once per pass.
fn canvas(app: &mut MaterialCraftApp, ui: &mut Ui) {
    if app.ui.frame_all || app.graph.framed_graph != Some(app.session.graph) {
        app.ui.frame_all = false;
        app.graph.framed_graph = Some(app.session.graph);
        app.graph.selected_wires = Selection::default();
        // An empty graph has nothing to fit: it opens at the default view, with the graph origin near the top left.
        if app.session.graph().is_ok_and(|graph| graph.nodes.is_empty() && graph.frames.is_empty()) {
            app.ui.graph_camera = GraphCamera::default();
        } else {
            app.graph.request_view(ViewRequest::Place(ViewCommands::FitOnScreen));
        }
    }

    let ctx = ui.ctx().clone();
    let pixels_per_point = ctx.pixels_per_point();
    let layers = annotations::layers(app);
    let given = app.ui.graph_camera.view(ui.available_rect_before_wrap());
    let moving = app.graph.drag_offset(&ctx, &given);
    let Some(list) = node_list(app, &layers, moving) else { return };
    let (backdrops, notes, markers) = (layers.backdrops(), layers.notes(), layers.markers());
    let kinds: Vec<&dyn NodeKind<()>> = list.kinds.iter().map(|kind| kind as &dyn NodeKind<()>).collect();
    let source = super::CanvasNodes(list.ids.len());
    let selection = canvas_events::given_selection(&app.session.selection, &list.rows);
    let mut wire_selection = app.graph.selected_wires.clone();
    let queued = app.graph.pending_views.clone();
    // The camera holds the graph point at the canvas's top left, so the view is built in the room the canvas fills this
    // pass: a resize or a newly placed camera keeps the top left, as the canvas would keep the centre of a stale rect.
    // Fitting frames the nodes with 40 graph units around them and no screen margin, as 0.4.1's camera fit did
    let framed = if list.extent.area() > 0.0 { list.extent.inflate(FIT_PAD, FIT_PAD) } else { list.extent };
    let target = ViewTarget::unbounded(framed).fit_ceiling(FIT_CAP * f64::from(pixels_per_point)).fit_margin(0.0);
    // Fit Layers (F) shows the selected nodes, else the whole graph.
    let picked = selection.items.iter().filter_map(|id| list.positions.get(id.0 as usize)).copied().fold(Rect::NOTHING, Rect::union);
    let room = given.rect.size();
    let layer_bounds = || Some(layers_frame(if picked.is_positive() { doc_rect(picked) } else { list.extent }, room));
    let mut navigation = NavigationOptions::default();
    navigation.wheel = WheelScheme::Zoom;
    navigation.pinch_zooms = true;
    navigation.invert_wheel_zoom = app.ui.prefs.invert_zoom;
    // Space and, with the preference, Tab open the node search (the graph's commands), as in production.
    let tab_search = app.ui.prefs.tab_opens_node_search && crate::graph::pointer_over_canvas(app, ui.ctx());
    let shown_key = super::shown_key(app, &ui.ctx().clone());

    let grid_step = f64::from(app.session.grid_size) * f64::from(GRID_SUBDIVISIONS);

    let mut shown = None;
    // The editor is an instance of the graph scope around its canvas, as the 2D view is of its own: the graph keys
    // reach the canvas when it has the keyboard, as an opened graph does, and the node graph inside it.
    let _ = craft_ui::layout_components::Stack::new().fill().command_scope(crate::commands::GRAPH_SCOPE).show(ui, |ui, _| {
        shown = Some(with_env(
            ui,
            |scope| {
                scope.values.set(graph_zoom(pixels_per_point));
            },
            |ui| {
                Canvas::new(tr("Graph"))
                    .document(target)
                    .layer_bounds(&layer_bounds)
                    .queued(&queued)
                    .navigation(navigation)
                    .focus_on_show(shown_key)
                    .keeps_tab(tab_search)
                    .ground(crate::graph::canvas::ground(ui))
                    .view(Bind::given(given))
                    .show(ui, |ui, body| {
                        let space = canvas_space(&body.env)?;
                        let _ = CanvasGrid::new(tr("Grid"))
                            .spacing(DocVec::new(grid_step, grid_step))
                            .subdivisions(GRID_SUBDIVISIONS)
                            .color(grid_ink(ui))
                            .picture()
                            .show_at(ui, body.rect);
                        let mut graph = NodeGraph::new(&list.positions, &kinds, &list.wires)
                            .label(tr("Node graph"))
                            .command_scope(GRAPH_SCOPE)
                            .space(SpaceAction::None)
                            .keeps_tab(tab_search)
                            .allow_empty(true)
                            .selection(Bind::given(selection.clone()))
                            .wire_selection(Bind::bound(&mut wire_selection))
                            .port_labels(PortLabels::Outside)
                            .backdrops(&backdrops)
                            .notes(&notes)
                            .markers(&markers)
                            .text_bounds(node_text(space.view.zoom as f32))
                            .annotation_selection(Bind::given(layers.selected()))
                            .takes_drop(DropKind::new(DropPlace::Spot, |_: &GraphDragPayload, _| true))
                            .takes_drop(DropKind::new(DropPlace::Spot, |target: &ExplorerTarget, _| matches!(target, ExplorerTarget::Resource { .. })))
                            .takes_drop(DropKind::new(DropPlace::Spot, |_: &LibraryDrag, _| true));
                        graph = graph.zoom(crate::state::graph_transform(&space.view));
                        let response: NodeGraphResponse<()> = graph.show_items(ui, &source, &mut |id, _| {
                            let at = id.0 as usize;
                            list.kinds[at].prepare_thumbnail(app, &ctx, list.ids[at]);
                            let node = Node::new(*id, kinds[at]);
                            node.failed(list.failed.get(at).copied().unwrap_or(false)).bypassed(list.bypassed.get(at).copied().unwrap_or(false))
                        });
                        Some((response, space.view))
                    })
            },
        ));
    });
    let Some(shown) = shown else { return };

    let canvas_rect = shown.output.response.rect;
    app.ui.graph_camera = GraphCamera::from_view(&shown.output.view.unwrap_or(given));
    app.graph.camera_rect = shown.output.view.map_or(given.rect, |view| view.rect);
    if let Some((response, view)) = shown.inner.flatten() {
        app.graph.pending_views.clear();
        app.graph.selected_wires = wire_selection;
        publish(app, &list, &view, &response.annotation_rects);
        app.graph.inspected_node = super::node_selection::inspected(&app.session.selection, app.graph.inspected_node);
        canvas_events::apply(app, ui, &response, &list.ids, &list.rows);
        app.graph.inspected_node = super::node_selection::inspected(&app.session.selection, app.graph.inspected_node);
    }

    super::search::show(app, ui, SearchEditor::Material);
    footer(app, ui, canvas_rect);
}

/// Stores what the canvas showed this pass in screen points, for `ui.inspect`, scripted input and the event mapping:
/// the node cards, each node's ports in its kind's order, the wires' control points and the annotations' rects.
fn publish(app: &mut MaterialCraftApp, list: &NodeList, view: &CanvasView, annotation_rects: &[AnnotationRect]) {
    let screen_rect = |rect: &Rect| Rect::from_two_pos(to_screen(view, rect.min), to_screen(view, rect.max));
    let rects = list.ids.iter().zip(&list.positions).map(|(id, rect)| (*id, screen_rect(rect))).collect();
    let mut ports = Vec::new();
    for (((id, rect), kind), node_ports) in list.ids.iter().zip(&list.positions).zip(&list.kinds).zip(&list.ports) {
        for (index, (port, label, value, output)) in node_ports.iter().enumerate() {
            let pos = to_screen(view, rect.min + kind.port_offset(index, rect.size()));
            ports.push(PortHit { node: *id, output: *output, port: port.clone(), label: label.clone(), pos, kind: *value });
        }
    }
    let end = |port: PortRef| {
        let (rect, kind) = (list.positions.get(port.node.0 as usize)?, list.kinds.get(port.node.0 as usize)?);
        Some((rect.min + kind.port_offset(port.port, rect.size()), kind.port_side(port.port)))
    };
    let wires = list
        .wires
        .iter()
        .zip(&list.refs)
        .filter_map(|(wire, reference)| {
            let ((from, from_side), (to, to_side)) = (end(wire.from)?, end(wire.to)?);
            Some((reference.clone(), wire_controls(from, from_side, to, to_side).map(|at| to_screen(view, at))))
        })
        .collect();
    app.graph.publish(view.rect, rects, ports, wires, annotations::screen_rects(annotation_rects));
}

/// The failed and missing node counts at the canvas's bottom end corner, failures lowest; captions over the view,
/// which sense nothing, so every press stays the canvas's.
fn footer(app: &MaterialCraftApp, ui: &mut Ui, rect: Rect) {
    let (failed, placeholders) = app.session.cook_failures();
    if failed.is_empty() && placeholders == 0 {
        return;
    }
    let env = Env::of(ui);
    let (inset, gap) = (env.tokens.space.pad.regular, env.tokens.space.gap.tight);
    let mut corner = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(inset)).layout(egui::Layout::bottom_up(egui::Align::Max)));
    corner.spacing_mut().item_spacing.y = gap;
    if !failed.is_empty() {
        let text = format!("{} {} {}", icon::WARNING, failed.len(), tr("node(s) failed"));
        Text::new(text).role(TypeRole::Caption).tone(Tone::Bad).show(&mut corner);
    }
    // Placeholders for missing SBS nodes are a soft warning, not a failure
    if placeholders > 0 {
        let text = format!("{} {placeholders} {}", icon::WARNING, tr("missing node(s), see the Console"));
        Text::new(text).role(TypeRole::Caption).tone(Tone::Warn).show(&mut corner);
    }
}

/// The graph editors' grid ink: the node colours' faint grid, so every editor's canvas grid reads as 0.4.1's.
pub(crate) fn grid_ink(ui: &Ui) -> DataColor {
    let env = Env::of(ui);
    DataColor::new(rgba_color(StyleCx::of_env(ui.ctx(), &env).token_group::<NodeColors>().grid()))
}

/// The graph editors' ground: the node colours' neutral grey, so every editor's canvas lies on 0.4.1's.
pub(crate) fn ground(ui: &Ui) -> DataColor {
    let env = Env::of(ui);
    DataColor::new(rgba_color(StyleCx::of_env(ui.ctx(), &env).token_group::<NodeColors>().ground()))
}
