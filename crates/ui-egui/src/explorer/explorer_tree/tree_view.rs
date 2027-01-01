//! The list and its menu replay together inside the dock's existing input layer.

use std::sync::Arc;

use craft_behavior::Selection;
use craft_ui::{
    contract::{Bind, CollectionEvent, DropAt, DropKind, DropPlace, HoverKeys, ListDrag, MemoProps, MemoView, Outbox, Props as _, SelectMode},
    list::{List, RowEvent},
    runtime::env::Env,
};
use egui::Ui;

use super::{ExplorerRows, ExplorerTarget, list_id};
use crate::{MaterialCraftApp, explorer, graph_drag_payload::GraphDragPayload, i18n::tr};

/// The row cache checks document snapshots, warnings, icon resources, paths, language and expansion.
/// Changing the highlight only invalidates the list. A replay never sends events to the host.
#[derive(MemoProps)]
struct TreeView<'a> {
    revision: u64,
    #[memo_props(covered_by = "revision", reason = "each rebuilt row set receives a fresh revision")]
    rows: &'a ExplorerRows,
    #[memo_props(covered_by = "revision", reason = "the list reads graph icon resources and the menu reads package and graph paths")]
    app: &'a MaterialCraftApp,
    #[memo_props(hash = "a highlight names its document and row")]
    selected: Option<&'a ExplorerTarget>,
    events: Outbox<'a, CollectionEvent<ExplorerTarget, RowEvent>>,
}

pub(super) fn show(app: &MaterialCraftApp, ui: &mut Ui, rows: &ExplorerRows) -> Vec<CollectionEvent<ExplorerTarget, RowEvent>> {
    // Highlight the open graph until the user picks a row
    let open = ExplorerTarget::Graph { document: app.session.document_id, index: app.session.graph };
    let selected = app.ui.explorer.selected.as_ref().or_else(|| rows.index.contains_key(&open).then_some(&open));
    let mut events = Vec::new();
    let view = TreeView { revision: rows.revision, rows, app, selected, events: Outbox::new(&mut events) };
    MemoView::new("explorer-tree", view, TreeView::draw).shown_out_of_view().show(ui);
    events
}

/// Packages and folders take drops.
fn takes_drops(target: &ExplorerTarget) -> bool {
    matches!(target, ExplorerTarget::Package { .. } | ExplorerTarget::Folder { .. })
}

impl TreeView<'_> {
    fn draw(&mut self, ui: &mut Ui) {
        let rows = self.rows;
        let mut selection = self.selected.cloned().map_or_else(Selection::default, Selection::single);
        let paths = Arc::clone(&rows.graph_paths);
        let ctx = ui.ctx().clone();
        let list = List::<ExplorerTarget>::new(tr("Explorer"))
            .id(list_id())
            .select(SelectMode::Single)
            .tree(true)
            .rename(true)
            .deletable(true)
            .hover_keys(HoverKeys::ALL)
            .can_rename(|key| match key {
                ExplorerTarget::Graph { .. } => true,
                ExplorerTarget::Folder { .. } => !key.is_resources_root(),
                _ => false,
            })
            .drag_payload(move |drag: &ListDrag<ExplorerTarget>| match &drag.grabbed {
                ExplorerTarget::Graph { document, .. } => paths.get(&drag.grabbed).map(|name| GraphDragPayload { document: *document, name: name.clone() }),
                _ => None,
            })
            .drag_payload(|drag: &ListDrag<ExplorerTarget>| match &drag.grabbed {
                ExplorerTarget::Folder { .. } if !drag.grabbed.is_resources_root() => Some(drag.grabbed.clone()),
                ExplorerTarget::Resource { .. } => Some(drag.grabbed.clone()),
                _ => None,
            })
            .takes_drop(DropKind::new(DropPlace::Onto, |payload: &GraphDragPayload, at: &DropAt<ExplorerTarget>| {
                matches!(at, DropAt::Onto(target) if takes_drops(target) && !target.is_resources() && target.document() == payload.document)
            }))
            .takes_drop(DropKind::new(DropPlace::Onto, |payload: &ExplorerTarget, at: &DropAt<ExplorerTarget>| {
                matches!(at, DropAt::Onto(target) if takes_drops(target) && target.document() == payload.document())
            }))
            .selection(Bind::bound(&mut selection));
        let graphite = crate::appearance::is_graphite(&Env::of(ui));
        let list = crate::sidebar::tree_with_links(ui, list, rows, Some(&rows.branches), |at| rows.row(&self.app.session, at, &ctx, graphite));

        // Keep the live request with its response while the menu is open
        if let Some(request) = &list.menu {
            let target = &request.key;
            let path = rows.graph_paths.get(target).map(String::as_str);
            explorer::context_menu::show(ui, &list.response, target, path, explorer::bundled(self.app, ui.ctx(), target.document()));
        }
        for event in list.events {
            self.events.send(event);
        }
    }
}

#[test]
fn a_moved_tree_replays_its_rows_and_keeps_input_and_document_edits_live() {
    use craft_ui::runtime::measure::{MemoRun, last_pass_memo_runs};
    use egui::{Key, Rect, UiBuilder, accesskit::Role, pos2, vec2};
    use egui_kittest::kittest::{By, NodeT as _, Queryable};
    use serde_json::json;

    let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), crate::UiState::default());
    app.run("graph.rename", json!({"name":"First"})).unwrap();
    app.run("file.new", json!({"name":"Second", "template":"empty"})).unwrap();
    let mut h = egui_kittest::Harness::builder()
        .with_size(vec2(780.0, 520.0))
        .with_pixels_per_point(1.0)
        .with_context_setup(|ctx| {
            MaterialCraftApp::install_headless_runtime(ctx, None).expect("runtime");
        })
        .build_ui_state(
            |ui, (app, origin)| {
                let rect = Rect::from_min_size(*origin, vec2(300.0, 340.0));
                let mut panel = ui.new_child(UiBuilder::new().max_rect(rect));
                panel.shrink_clip_rect(rect);
                explorer::show(app, &mut panel);
            },
            (app, pos2(20.0, 20.0)),
        );
    let row = |name: &'static str| By::new().role(Role::TreeItem).label(name);
    let replayed =
        |ctx: &egui::Context| last_pass_memo_runs(ctx).iter().any(|(name, _, run)| *name == std::any::type_name::<TreeView<'_>>() && *run == MemoRun::Replayed);
    h.run_steps(5);
    assert!(replayed(&h.ctx), "{:?}", last_pass_memo_runs(&h.ctx));

    h.state_mut().0.run("graph.rename", json!({"graph":0, "name":"Edited"})).unwrap();
    h.step();
    assert!(h.query(row("First")).is_none());
    let first = h.get(row("Edited"));
    let id = first.accesskit_node().id();
    let original = first.rect();

    h.run_steps(3);
    let offset = vec2(360.0, 64.0);
    h.state_mut().1 += offset;
    h.step();
    let moved = h.get(row("Edited"));
    assert!(replayed(&h.ctx), "{:?}", last_pass_memo_runs(&h.ctx));
    assert_eq!(moved.accesskit_node().id(), id);
    assert_eq!(moved.rect(), original.translate(offset));

    moved.click();
    h.run_steps(3);
    assert_eq!(h.get(row("Edited")).accesskit_node().is_selected(), Some(true));
    assert!(h.ctx.memory(|memory| memory.has_focus(list_id())));

    h.key_press(Key::ArrowDown);
    h.run_steps(3);
    assert_eq!(h.get(row("Second")).accesskit_node().is_selected(), Some(true));
}
