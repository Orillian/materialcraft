use craft_behavior::canvas::{CanvasView, ZoomFloor, ZoomScheme};
use craft_behavior::kurbo::Point;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

/// The graph point at the view's top left and its zoom in points per graph unit.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GraphCamera {
    pub pan: [f64; 2],
    pub zoom: f32,
}

const MAX_ZOOM: f32 = 4.0;
const SMALLEST_SCALE: f64 = f32::from_bits(1) as f64;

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

pub fn graph_zoom(pixels_per_point: f32) -> ZoomScheme {
    ZoomScheme::new(&RUNGS, ZoomFloor::Fixed(SMALLEST_SCALE), f64::from(MAX_ZOOM)).with_hundred(f64::from(pixels_per_point))
}

/// Project the origin before converting to screen precision so that very distant
/// graph coordinates stay finite at small scales. Graph canvases are upright.
pub(crate) fn graph_transform(view: &CanvasView) -> craft_behavior::CanvasTransform {
    craft_behavior::CanvasTransform::new(view.zoom as f32, view.to_screen(Point::ORIGIN) - view.rect.min)
}

impl GraphCamera {
    pub fn sanitized(self) -> GraphCamera {
        let default = GraphCamera::default();
        let pan = std::array::from_fn(|axis| if self.pan[axis].is_finite() { self.pan[axis] } else { default.pan[axis] });
        let zoom = if self.zoom.is_finite() && self.zoom > 0.0 { self.zoom.min(MAX_ZOOM) } else { default.zoom };
        GraphCamera { pan, zoom }
    }

    /// Translate the saved top-left anchor into the live canvas's center in document coordinates.
    pub fn view(self, rect: egui::Rect) -> CanvasView {
        let camera = self.sanitized();
        let half = half_size(rect);
        let zoom = f64::from(camera.zoom);
        let center = Point::new(camera.pan[0] + f64::from(half.x) / zoom, camera.pan[1] + f64::from(half.y) / zoom);
        CanvasView::new(rect, center, zoom)
    }

    pub fn from_view(view: &CanvasView) -> GraphCamera {
        let zoom = view.zoom as f32;
        if !(zoom.is_finite() && zoom > 0.0) {
            return GraphCamera::default();
        }
        let half = half_size(view.rect);
        GraphCamera { pan: [view.center.x - f64::from(half.x) / view.zoom, view.center.y - f64::from(half.y) / view.zoom], zoom }.sanitized()
    }
}

fn half_size(rect: egui::Rect) -> egui::Vec2 {
    if rect.is_positive() && rect.is_finite() { rect.size() * 0.5 } else { egui::Vec2::ZERO }
}

impl Default for GraphCamera {
    fn default() -> Self {
        GraphCamera { pan: [-60.0, -60.0], zoom: 0.8 }
    }
}
