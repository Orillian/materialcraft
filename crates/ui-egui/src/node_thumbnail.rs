//! Pixel reduction for the small, square graph node faces.

use craft_behavior::PixelSize;
use craft_ui::primitives::thumb_image;
use egui::{Color32, ColorImage};
use materialcraft_engine::image::Image;

use crate::graph_pixels::stored_byte;

/// The graph image in its stored display space, stretched to a square face.
pub fn color_image(image: &Image, side: u32) -> ColorImage {
    render(image, side, &|| false).unwrap_or_default()
}

pub(super) fn render(image: &Image, side: u32, cancelled: &dyn Fn() -> bool) -> Option<ColorImage> {
    if cancelled() {
        return None;
    }

    let (side, _) = materialcraft_engine::image::clamp_size(side, side);
    let (width, height) = (image.width(), image.height());

    // Magnification uses the same wrapped bilinear samples as the graph preview
    if width.min(height) < side && width.max(height) < side.saturating_mul(2) {
        let scale = 1.0 / side as f32;
        return Some(thumb_image(PixelSize::new(side, side), side, |x, y| {
            image.sample((x as f32 + 0.5) * scale, (y as f32 + 0.5) * scale, true).map(stored_byte)
        }));
    }

    let horizontal: Vec<_> = (0..side).map(|x| weights(x, width, side)).collect();
    let floats = materialcraft_engine::eval::resident_floats(image);
    let channels = image.channels();
    let mut columns = vec![0.0; width as usize * channels];
    let mut pixels = Vec::with_capacity(side as usize * side as usize);
    for y in 0..side {
        columns.fill(0.0);
        for (sy, weight) in weights(y, height, side) {
            if cancelled() {
                return None;
            }

            if let Some(data) = floats {
                let start = sy * columns.len();
                for (sum, &value) in columns.iter_mut().zip(&data[start..]) {
                    *sum += f64::from(value) * weight;
                }
            } else {
                for (x, sum) in columns.chunks_exact_mut(channels).enumerate() {
                    for (channel, value) in sum.iter_mut().zip(image.get(x as i64, sy as i64, false)) {
                        *channel += f64::from(value) * weight;
                    }
                }
            }
        }

        for span in &horizontal {
            let mut sum = [0.0; 4];
            for &(sx, weight) in span {
                let start = sx * channels;
                for (total, &value) in sum.iter_mut().zip(&columns[start..start + channels]) {
                    *total += value * weight;
                }
            }
            let [r, g, b, a] = sum.map(|v| stored_byte(v as f32));
            pixels.push(if image.is_gray() { Color32::from_gray(r) } else { Color32::from_rgba_unmultiplied(r, g, b, a) });
        }
    }
    Some(ColorImage::new([side as usize; 2], pixels))
}

fn weights(at: u32, length: u32, side: u32) -> Vec<(usize, f64)> {
    if length < side {
        // An enlarged axis uses the two wrapped texel centres, even when the other axis shrinks
        let center = (f64::from(at) + 0.5) * f64::from(length) / f64::from(side) - 0.5;
        let left = center.floor() as i64;
        let fraction = center - center.floor();
        return [(left, 1.0 - fraction), (left + 1, fraction)]
            .into_iter()
            .filter(|(_, weight)| *weight > 0.0)
            .map(|(index, weight)| (index.rem_euclid(i64::from(length)) as usize, weight))
            .collect();
    }

    // Integer bounds partition boundary texels exactly between neighboring destination cells
    let unit = u64::from(side);
    let start = u64::from(at) * u64::from(length);
    let end = (u64::from(at) + 1) * u64::from(length);
    (start / unit..end.div_ceil(unit))
        .map(|index| {
            let overlap = end.min((index + 1) * unit) - start.max(index * unit);
            (index as usize, overlap as f64 / f64::from(length))
        })
        .collect()
}
