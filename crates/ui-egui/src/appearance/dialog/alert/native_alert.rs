use super::mark_alert;
use egui::Ui;

/// The child publishes its accessibility tree before the dialog returns to the opener.
#[derive(Default)]
pub(super) struct NativeAlert(pub(super) Option<(egui::ViewportId, egui::Id)>);

impl egui::Plugin for NativeAlert {
    fn debug_name(&self) -> &'static str {
        "NativeAlert"
    }

    fn on_end_pass(&mut self, ui: &mut Ui) {
        if let Some((viewport, id)) = self.0
            && viewport == ui.ctx().viewport_id()
        {
            self.0 = None;
            mark_alert(ui, id);
        }
    }
}
