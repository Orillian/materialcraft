use super::PortInputs;
use crate::MaterialCraftApp;
use craft_ui::runtime::overlay;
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
    generating_icon: bool,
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
            generating_icon: app.graph_icon_job.is_some(),
            preview: session.view2d.node.map(|id| id.0),
            environment: (session.environment.time_seconds.to_bits(), session.environment.uv_tile, session.environment.normal_format),
            preset: app.preset_name.clone(),
            language: app.ui.prefs.language.clone(),

            // A draft needs its editor every pass until blur, commit or cancellation
            live_edit: (app.pending_text.is_some() || app.property_reveal.is_some()).then(|| ctx.cumulative_pass_nr()),
        }
    }

    /// Keep a complete layout on first use, edits and accessibility passes. During a size
    /// change the scroll view can reuse its measured offscreen groups and their Tab stops.
    pub fn resizing(&self, ui: &egui::Ui, ports: Option<PortInputs>) -> bool {
        let ctx = ui.ctx();
        if ui.is_sizing_pass() || craft_ui::runtime::measure::active(ctx) || ctx.with_accesskit_parents(|_| ()).is_some() {
            return false;
        }

        let id = ui.make_persistent_id("graph-properties-size");
        let tokens = craft_ui::runtime::env::Env::of(ui).tokens.key();
        let key = craft_ui::contract::MemoKey::of(&(self, ports, tokens, ctx.pixels_per_point().to_bits()));
        let frame = ctx.cumulative_frame_nr();
        let size = ui.available_size();
        let resizing = ctx.data_mut(|data| {
            let previous = data.get_temp_mut_or_insert_with(id, || (key, frame, size, false));
            let (before, seen, old_size, resizing) = *previous;

            // A discard pass belongs to the same resize
            let changed = before == key && frame.saturating_sub(seen) <= 1 && (size != old_size || seen == frame && resizing);
            *previous = (key, frame, size, changed);
            changed
        });

        // Keep a popup owner or a pointer capture alive even if the panel shrinks past it
        resizing && !ctx.input(|input| input.pointer.any_down() || input.pointer.any_released()) && !overlay::any_open(ctx, overlay::OpenFilter::Keys)
    }

    pub fn layout(&self) -> u64 {
        egui::Id::unique((self.target, &self.language)).value()
    }
}
