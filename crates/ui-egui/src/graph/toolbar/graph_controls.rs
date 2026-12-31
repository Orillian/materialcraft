use crate::MaterialCraftApp;

/// Craft tracks command availability, input, theme, layout, focus and popup state.
/// On activation the handlers need the live editor, even if its controls look identical.
#[derive(craft_ui::contract::MemoProps)]
pub(super) struct GraphControls<'a, Inputs> {
    pub(super) inputs: Inputs,
    #[memo_props(covered_by = "inputs", reason = "the displayed controls depend on these settings, other editor data is read only on activation")]
    pub(super) app: &'a mut MaterialCraftApp,
}
