use craft_behavior::CommandFlags;
use craft_keymap::CommandRef;
use craft_ui::runtime::commands::{CommandState, CommandStates};

use super::{EditorTarget, MaterialCraftApp, Modality, Now, checked, creation, enabled, explorer_enabled};
use crate::explorer::{self, ExplorerTarget};

/// Compact flags for the live commands followed by the selected Explorer row's commands.
/// The catalog has a generation, while Explorer commands can change targets or disappear independently.
#[derive(Default)]
pub(crate) struct StateInputs {
    generation: Option<u64>,
    live_count: usize,
    creation_editor: Option<EditorTarget>,
    selected: Option<ExplorerTarget>,
    graph_path: Option<String>,
    explorer: Vec<CommandRef>,
    inactive_save: Option<(ExplorerTarget, CommandRef)>,
    flags: Vec<CommandFlags>,
}

impl StateInputs {
    /// The graph path in each command can change while the row stays at the same index.
    /// Keep the serialized targets and recheck availability separately on every frame
    fn update_explorer(&mut self, app: &MaterialCraftApp) -> bool {
        let selected = app.ui.explorer.selected.as_ref();
        let graph_path = selected.and_then(|target| explorer::graph_path(app, target));
        let rows_changed = self.selected.as_ref() != selected || self.graph_path != graph_path;
        if rows_changed {
            self.selected = selected.cloned();
            self.graph_path = graph_path;
            self.explorer = selected.map_or_else(Vec::new, |target| explorer::row_commands(app, target));
        }

        // The catalog covers active Save and the package menu supplies its own targeted Save
        let save = match selected {
            None | Some(ExplorerTarget::Package { .. }) => None,
            Some(_) => explorer::inactive_package_save(app).map(|(document, save)| (ExplorerTarget::Package { document }, save)),
        };
        let changed = rows_changed || self.inactive_save != save;
        self.inactive_save = save;
        changed
    }

    /// Keep evaluating live state. Only materialize the runtime's command index on change
    pub(super) fn update(&mut self, app: &MaterialCraftApp, ctx: &egui::Context) -> Option<CommandStates> {
        let modality = Modality::capture(app, ctx);
        let now = Now::of(app, ctx);
        let explorer_changed = self.update_explorer(app);

        let generation = app.catalog.generation();
        let defs = app.catalog.defs();
        let catalog_changed = self.generation != Some(generation);
        if catalog_changed {
            // The catalog ends with a shortcut for each bindable Library entry. Those commands
            // all depend on the same three facts, independent of selection, history and hover
            self.live_count = defs.iter().rposition(|def| creation(&def.command.id).is_none()).map_or(0, |index| index + 1);
            self.generation = Some(generation);
        }

        let creation_editor = (now.graph && !modality.is_blocked()).then_some(now.editor);
        let rebuild = catalog_changed || explorer_changed || self.creation_editor != creation_editor;
        self.creation_editor = creation_editor;
        self.flags.resize(self.live_count + self.explorer.len() + usize::from(self.inactive_save.is_some()), CommandFlags::DEFAULT);
        let mut states = rebuild.then(CommandStates::new);

        // Several commands share an id with different parameters. Compare in place to avoid
        // looking up each one among all the other variants of the same id on every frame
        let (live, shortcuts) = defs.split_at(self.live_count);
        let rows = self.explorer.iter().map(|command| (command, self.selected.as_ref()));
        let save = self.inactive_save.as_ref().map(|(target, command)| (command, Some(target)));
        let commands = live.iter().map(|def| (&def.command, None)).chain(rows).chain(save);
        for ((command, target), previous) in commands.zip(&mut self.flags) {
            let allowed = modality.allows(&command.id)
                && match target {
                    Some(target) => explorer_enabled(app, &now, target, &command.id),
                    None => enabled(app, &now, command),
                };
            let next = CommandFlags::new(allowed, checked(app, &command.id));
            if !rebuild && *previous == next {
                continue;
            }

            *previous = next;
            let mut state = CommandState::new().enabled(next.enabled);
            if let Some(checked) = next.checked {
                state = state.checked(checked);
            }

            // Updating existing entries shares the command index with the last frame
            states.get_or_insert_with(|| CommandStates::clone(&app.command_states)).set(command.clone(), state);
        }

        if rebuild && let Some(states) = &mut states {
            for def in shortcuts {
                // Unspecified states resolve enabled, without a check mark
                if creation(&def.command.id).is_some_and(|(editor, _)| Some(editor) != creation_editor) {
                    states.set(def.command.clone(), CommandState::new().enabled(false));
                }
            }
        }

        states
    }
}
