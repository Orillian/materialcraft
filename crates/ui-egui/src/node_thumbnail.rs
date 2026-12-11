//! Pixel reduction for the small, square graph node faces.

use craft_behavior::PixelSize;
use craft_ui::primitives::thumb_image;
use egui::{Color32, ColorImage};
use materialcraft_engine::image::Image;

use crate::graph_pixels::stored_byte;

/// The card stretches its texture at paint time. A small source needs only its own texels.
pub(super) fn native_size(image: &Image) -> ColorImage {
    let size = [image.width() as usize, image.height() as usize];
    let mut pixels = Vec::with_capacity(size[0] * size[1]);
    for y in 0..image.height() {
        for x in 0..image.width() {
            let [r, g, b, a] = image.get(i64::from(x), i64::from(y), false).map(stored_byte);
            pixels.push(Color32::from_rgba_unmultiplied(r, g, b, a));
        }
    }
    ColorImage::new(size, pixels)
}

/// The graph image in its stored display space, stretched to a square face.
pub fn color_image(image: &Image, side: u32) -> ColorImage {
    let (side, _) = materialcraft_engine::image::clamp_size(side, side);
    let (width, height) = (image.width(), image.height());
    // Magnification uses the same wrapped bilinear samples as the graph preview
    if width.min(height) < side && width.max(height) < side.saturating_mul(2) {
        let scale = 1.0 / side as f32;
        return thumb_image(PixelSize::new(side, side), side, |x, y| image.sample((x as f32 + 0.5) * scale, (y as f32 + 0.5) * scale, true).map(stored_byte));
    }
    reduce(image, [side; 2], &|| false).unwrap_or_default()
}

pub(super) fn render(image: &Image, side: u32, cancelled: &dyn Fn() -> bool) -> Option<ColorImage> {
    reduce(image, [image.width().min(side), image.height().min(side)], cancelled)
}

fn reduce(image: &Image, [cols, rows]: [u32; 2], cancelled: &dyn Fn() -> bool) -> Option<ColorImage> {
    if cancelled() {
        return None;
    }

    let (width, height) = (image.width(), image.height());
    let horizontal: Vec<_> = (0..cols).map(|x| weights(x, width, cols)).collect();
    let floats = materialcraft_engine::eval::resident_floats(image);
    let channels = image.channels();
    let mut columns = vec![0.0; width as usize * channels];
    let mut pixels = Vec::with_capacity(cols as usize * rows as usize);
    for y in 0..rows {
        columns.fill(0.0);
        for (sy, weight) in weights(y, height, rows) {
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
    Some(ColorImage::new([cols as usize, rows as usize], pixels))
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
