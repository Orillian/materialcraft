use crate::MaterialCraftApp;

/// A driven port reads the preview and its diagnostic after the document edit has settled.
/// Both the inspector and its port section need to wake when those results arrive.
#[derive(Clone, Copy, craft_ui::contract::MemoProps)]
pub(in crate::properties) struct PortInputs {
    published: u64,
    ready: bool,
    menu_request: Option<u64>,
}

impl PortInputs {
    pub fn capture(app: &MaterialCraftApp, ctx: &egui::Context) -> Option<Self> {
        // Keep the empty inspector independent of background preview work
        if app.session.graph().ok()?.nodes.is_empty() {
            return None;
        }

        Some(Self {
            published: app.session.preview_generation(),
            ready: crate::cook::preview_ready(app),
            menu_request: app.hooks.parameter_menu.is_some().then(|| ctx.cumulative_pass_nr()),
        })
    }
}
