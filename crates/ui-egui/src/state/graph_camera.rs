use craft_behavior::canvas::{CanvasView, ZoomFloor, ZoomScheme};
use craft_behavior::kurbo::Point;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

/// The graph point at the view's top left and its zoom in points per graph unit.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GraphCamera {
    pub pan: [f64; 2],
    pub zoom: f32,
    /// The exact live center and viewport half-size when a top-left round trip would lose precision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub center_anchor: Option<([f64; 2], [f32; 2])>,
}

const MAX_ZOOM: f32 = 4.0;
fn minimum_scale(rect: egui::Rect) -> f32 {
    // Row layout inverts the transform in f32, including viewport corners and translation.
    let extent = half_size(rect).max_elem().max(1.0) * 2.0;
    (extent / f32::MAX).next_up()
}

// The shared canvas steps along a ladder for keyboard zoom. Extend it down to the
// last positive scale its f32 drawing transform can represent.
static RUNGS: LazyLock<Vec<f64>> = LazyLock::new(|| {
    let mut scales = vec![];
    let mut scale = MAX_ZOOM;
    while scale > 0.0 {
        scales.push(f64::from(scale));
        scale *= 0.5;
    }
    scales.reverse();
    scales
});

pub fn graph_zoom(pixels_per_point: f32, rect: egui::Rect) -> ZoomScheme {
    ZoomScheme::new(&RUNGS, ZoomFloor::Fixed(f64::from(minimum_scale(rect))), f64::from(MAX_ZOOM)).with_hundred(f64::from(pixels_per_point))
}

/// Project the origin before converting to screen precision so that very distant
/// graph coordinates stay finite at small scales. Graph canvases are upright.
pub(crate) fn graph_transform(view: &CanvasView) -> craft_behavior::CanvasTransform {
    let zoom = (view.zoom as f32).max(minimum_scale(view.rect));
    let half = half_size(view.rect);
    let scale = f64::from(zoom);
    // Inverse hit testing translates the viewport into row coordinates. Leave space for both
    // corners and one rounding step when a pan reaches the numerical limit.
    let bound = ((f64::from(f32::MAX) * scale - 2.0 * f64::from(half.max_elem())).min(f64::from(f32::MAX)) as f32).next_down().max(0.0);
    let component = |half: f32, center: f64| (f64::from(half) - center * scale).clamp(-f64::from(bound), f64::from(bound)) as f32;
    let offset = egui::vec2(component(half.x, view.center.x), component(half.y, view.center.y));
    craft_behavior::CanvasTransform::new(zoom, offset)
}

impl GraphCamera {
    pub fn sanitized(self) -> GraphCamera {
        let default = GraphCamera::default();
        let pan = std::array::from_fn(|axis| if self.pan[axis].is_finite() { self.pan[axis] } else { default.pan[axis] });
        let zoom = if self.zoom.is_finite() && self.zoom > 0.0 { self.zoom.min(MAX_ZOOM) } else { default.zoom };
        let mut camera = GraphCamera { pan, zoom, center_anchor: self.center_anchor };
        if !camera.projects() {
            camera.pan = default.pan;
            camera.center_anchor = None;
        }
        camera
    }

    pub(crate) fn projects(&self) -> bool {
        self.pan.iter().all(|&v| (v as f32).is_finite() && ((v * f64::from(self.zoom)) as f32).is_finite())
    }

    /// Translate the saved top-left anchor into the live canvas's center in document coordinates.
    pub fn view(self, rect: egui::Rect) -> CanvasView {
        let camera = self.sanitized();
        let half = half_size(rect);
        let zoom = f64::from(camera.zoom.max(minimum_scale(rect)));
        let at = |axis: usize, extent: f32| {
            if let Some((center, old_half)) = camera.center_anchor
                && center[axis].is_finite()
                && center[axis] - f64::from(old_half[axis]) / zoom == camera.pan[axis]
            {
                center[axis] + f64::from(extent - old_half[axis]) / zoom
            } else {
                camera.pan[axis] + f64::from(extent) / zoom
            }
        };
        let center = Point::new(at(0, half.x), at(1, half.y));
        CanvasView::new(rect, center, zoom)
    }

    pub fn from_view(view: &CanvasView) -> GraphCamera {
        let zoom = view.zoom as f32;
        if !(zoom.is_finite() && zoom > 0.0) {
            return GraphCamera::default();
        }
        let half = half_size(view.rect);
        let center = [view.center.x, view.center.y];
        let halves = [half.x, half.y];
        let pan = std::array::from_fn(|i| center[i] - f64::from(halves[i]) / f64::from(zoom));
        let lost = (0..2).any(|i| pan[i] + f64::from(halves[i]) / f64::from(zoom) != center[i]);
        GraphCamera { pan, zoom, center_anchor: lost.then_some((center, halves)) }.sanitized()
    }
}

fn half_size(rect: egui::Rect) -> egui::Vec2 {
    if rect.is_positive() && rect.is_finite() { rect.size() * 0.5 } else { egui::Vec2::ZERO }
}

impl Default for GraphCamera {
    fn default() -> Self {
        GraphCamera { pan: [-60.0, -60.0], zoom: 0.8, center_anchor: None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tiny_zoom_preserves_live_center_and_keeps_viewport_inverse_finite() {
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 1024.0));
        let center = Point::new(1.0, -3.0);
        let view = CanvasView::new(rect, center, 2.0f64.powi(-53));
        let restored = GraphCamera::from_view(&view).view(rect);
        assert_eq!(restored.center, center);
        let camera = GraphCamera { pan: [0.0; 2], zoom: f32::from_bits(1), center_anchor: None };
        let transform = graph_transform(&camera.view(rect));
        assert!((rect.width() / transform.scale).is_finite());
        assert!(!GraphCamera { pan: [1e40, 0.0], zoom: 1.0, center_anchor: None }.projects());
    }
}
