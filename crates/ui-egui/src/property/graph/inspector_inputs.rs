use crate::MaterialCraftApp;
use materialcraft_engine::GraphTarget;

/// One snapshot for the whole inspector. An edit in an earlier section must not give the
/// old graph in a later section the revision of the edited document.
#[derive(craft_ui::contract::MemoProps)]
pub(in crate::properties) struct InspectorInputs {
    #[memo_props(hash = "the open document id and graph index identify the inspected graph")]
    pub target: GraphTarget,
    path: Option<String>,
    edit: u64,
    modified: bool,
    library: u64,
    follow_graph_model: bool,
    preview: Option<u64>,
    environment: (u32, [i32; 2], i32),
    preset: String,
    language: String,
    live_edit: Option<u64>,
}

impl InspectorInputs {
    pub fn capture(app: &MaterialCraftApp, ctx: &egui::Context) -> Self {
        let session = &app.session;
        Self {
            target: GraphTarget::active(session),
            path: session.path.clone(),
            edit: session.revision(),
            modified: session.modified,
            library: session.library_generation(),
            follow_graph_model: session.view3d.follow_graph_model,
            preview: session.view2d.node.map(|id| id.0),
            environment: (session.environment.time_seconds.to_bits(), session.environment.uv_tile, session.environment.normal_format),
            preset: app.preset_name.clone(),
            language: app.ui.prefs.language.clone(),

            // A draft needs its editor every pass until blur, commit or cancellation
            live_edit: (app.pending_text.is_some() || app.property_reveal.is_some()).then(|| ctx.cumulative_pass_nr()),
        }
    }

    pub fn layout(&self) -> u64 {
        egui::Id::unique((self.target, &self.language)).value()
    }
}
