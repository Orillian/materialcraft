use crate::MaterialCraftApp;
use materialcraft_engine::{FunctionGraphTarget, GraphTab, GraphTarget, Session, core::FunctionGraph};
use std::borrow::Cow;
use std::collections::{HashMap, hash_map::Entry};

type Key = (GraphTarget, FunctionGraphTarget);
pub(crate) type FunctionDrafts = HashMap<Key, FunctionDraft>;

/// A draft outlives its inspector, but not its document, graph or function.
pub(crate) struct FunctionDraft {
    tab: GraphTab,
    generation: u64,
    pub(crate) text: String,
}

impl FunctionDraft {
    pub(crate) fn new(session: &Session, target: GraphTarget, text: String) -> Option<Self> {
        let tab = GraphTab::new(target, target.package(session).ok()?)?;
        Some(Self { tab, generation: session.document_generation(target.document)?, text })
    }
}

/// Bind the editor directly to its draft. An untouched field follows the current function instead.
pub(super) fn edit<'a>(app: &'a mut MaterialCraftApp, key: &Key, function: &FunctionGraph, field: impl FnOnce(&mut String) -> bool) -> Cow<'a, str> {
    let draft = match app.function_json.entry(key.clone()) {
        Entry::Occupied(entry) => {
            let draft = entry.into_mut();
            field(&mut draft.text);
            draft
        }
        Entry::Vacant(entry) => {
            let mut text = serde_json::to_string_pretty(function).unwrap_or_default();
            if !field(&mut text) {
                return Cow::Owned(text);
            }

            let Some(mut draft) = FunctionDraft::new(&app.session, key.0, String::new()) else { return Cow::Owned(text) };
            draft.text = text;
            entry.insert(draft)
        }
    };
    Cow::Borrowed(&draft.text)
}

pub(super) fn refresh(app: &mut MaterialCraftApp, command: &str) {
    if app.function_json.is_empty() {
        return;
    }

    if matches!(command, "file.open" | "file.reload" | "package.close" | "package.closeAll" | "file.newAtomicSample") {
        // Replacements can reuse document ids, graph paths and local node ids
        app.function_json.retain(|(target, _), draft| app.session.document_generation(target.document) == Some(draft.generation));
    } else if matches!(
        command,
        "file.new"
            | "graph.duplicate"
            | "graph.createFromSelection"
            | "graph.delete"
            | "graph.rename"
            | "folder.remove"
            | "folder.rename"
            | "folder.attributes"
            | "explorer.move"
            | "explorer.paste"
            | "edit.undo"
            | "edit.redo"
    ) {
        // Removing an earlier graph can move a surviving draft to a different index
        for ((target, owner), mut draft) in std::mem::take(&mut app.function_json) {
            let Ok(package) = target.package(&app.session) else { continue };
            let Some(tab) = draft.tab.follow(package) else { continue };
            if tab.target.get(&app.session).is_ok_and(|graph| owner.in_graph(graph).is_ok()) {
                draft.tab = tab;
                app.function_json.insert((draft.tab.target, owner), draft);
            }
        }
    } else if matches!(
        command,
        "edit.delete"
            | "edit.deleteRelink"
            | "edit.cut"
            | "graph.removeUnused"
            | "graph.port.remove"
            | "graph.baseFunction"
            | "graph.seed"
            | "graph.size"
            | "graph.node.function"
            | "graph.node.bind"
            | "graph.node.reset"
    ) {
        app.function_json.retain(|(target, owner), _| target.get(&app.session).is_ok_and(|graph| owner.in_graph(graph).is_ok()));
    }

    if app.function_json.is_empty() {
        app.function_json = Default::default();
    }
}
