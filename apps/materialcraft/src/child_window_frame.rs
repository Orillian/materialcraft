//! Native framing for undecorated Windows child viewports.

pub(super) struct ChildWindowFrame;

impl eframe::ViewportHooks for ChildWindowFrame {
    fn window_created(&self, viewport: egui::ViewportId, window: &winit::window::Window) {
        use winit::platform::windows::{CornerPreference, WindowExtWindows as _};

        if viewport == egui::ViewportId::ROOT || window.is_decorated() || window.fullscreen().is_some() {
            return;
        }

        // The undecorated shadow reserves a pixel above the title
        window.set_undecorated_shadow(false);
        window.set_border_color(None);
        window.set_corner_preference(CornerPreference::Round);
    }
}
