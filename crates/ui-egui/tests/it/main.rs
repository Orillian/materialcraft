//! One integration-test executable avoids linking the same dependencies for every feature.

mod agent_requests;
mod canvas_focus;
mod clipboard_shortcuts;
mod color_pickers;
mod dialog_chrome;
mod export_window;
mod graph_performance;
mod graph_properties;
mod graph_toolbar;
mod interface_scale;
mod library_layout;
mod menu_bar;
mod new_graph_dialog;
mod numeric_input;
mod preferences_window;
mod preview_resolution;
mod resolution;
mod slider_round_values;
mod view2d;
mod view3d;

/// Keep the Library visible while testing input without rendering unrelated material previews.
fn input_test_ui() -> materialcraft_ui_egui::UiState {
    let mut ui = materialcraft_ui_egui::UiState::default();
    ui.library_category = "Graph items".into();
    ui
}

/// Inspect the frontmost matching rectangle in both fresh and retained paint records.
fn painted_rect(
    h: &egui_kittest::Harness<'_, materialcraft_ui_egui::MaterialCraftApp>,
    matches: impl Fn(&egui::epaint::RectShape) -> bool,
) -> Option<egui::epaint::RectShape> {
    fn find(shape: &egui::Shape, matches: &impl Fn(&egui::epaint::RectShape) -> bool) -> Option<egui::epaint::RectShape> {
        match shape {
            egui::Shape::Vec(items) => items.iter().rev().find_map(|part| find(part, matches)),
            egui::Shape::PaintChunk(items) => items.iter().rev().find_map(|part| find(&part.shape, matches)),
            egui::Shape::Rect(r) if matches(r) => Some(r.clone()),
            _ => None,
        }
    }
    h.output().shapes.iter().rev().find_map(|part| find(&part.shape, &matches))
}
