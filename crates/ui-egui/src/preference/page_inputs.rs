#[cfg(not(target_arch = "wasm32"))]
use crate::i18n::tr;
use egui::Ui;

/// Values the page descriptions and controls share across layout and paint in one pass.
pub(super) struct PageInputs {
    /// Where the autosaved copies go (desktop only).
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) autosave_help: String,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) agents: crate::agents::PageLabels,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) available_threads: u32,
}

impl PageInputs {
    pub(super) fn new(_ui: &Ui) -> Self {
        Self {
            #[cfg(not(target_arch = "wasm32"))]
            agents: crate::agents::PageLabels::new(_ui),
            #[cfg(not(target_arch = "wasm32"))]
            autosave_help: format!("{} {}", tr("The copies are numbered files in"), crate::user_dir("autosave").display()),
            #[cfg(not(target_arch = "wasm32"))]
            available_threads: materialcraft_engine::CookResources::available_threads(),
        }
    }
}
