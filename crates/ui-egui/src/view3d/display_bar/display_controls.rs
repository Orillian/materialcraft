use crate::MaterialCraftApp;
use craft_ui::contract::MemoProps;

#[derive(MemoProps)]
pub(super) struct DisplayControls<'a> {
    choices: [&'static str; 3],
    #[memo_props(covered_by = "choices", reason = "the controls only read the diagnostic, visible channel and color space until a choice is committed")]
    pub app: &'a mut MaterialCraftApp,
}

impl<'a> DisplayControls<'a> {
    pub fn new(app: &'a mut MaterialCraftApp) -> Self {
        let view = &app.session.view3d;
        let channel = if view.alpha_view { "alpha" } else { view.view_channels.id() };
        let choices = [view.diagnostic_mode.id(), channel, view.color_space.id()];
        Self { choices, app }
    }
}
