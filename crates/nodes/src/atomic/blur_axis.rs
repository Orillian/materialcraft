use super::box_filter;
use craft_texture::Image;
use materialcraft_core::OutputFormat;
use std::sync::atomic::AtomicBool;

/// One separable pass in source texels, after resolving size, pixel ratio and tiling.
#[derive(Clone, Copy)]
pub struct BlurAxis {
    pub reach: f32,
    pub horizontal: bool,
    pub tile: bool,
}

impl BlurAxis {
    pub fn supports_normalized_window(self, length: u32) -> bool {
        self.reach > 2.0 && length.is_power_of_two() && self.reach + 0.5 <= length as f32
    }

    /// Ordered, paired-window taps for one output coordinate. Indices are already addressed.
    pub fn normalized_taps(self, length: u32, position: u32) -> Vec<super::BlurTap> {
        if position >= length || !self.supports_normalized_window(length) {
            return Vec::new();
        }

        box_filter::normalized_taps(self, length, position)
    }
}

/// A device may decline a job. A successful image must already carry the destination precision and sampler flag.
pub trait BlurExecutor: Send + Sync {
    fn execute(&self, image: &Image, passes: &[BlurAxis], destination: OutputFormat, cancel: Option<&AtomicBool>) -> Option<(Image, super::BlurExecution)>;

    fn directional_warp(
        &self,
        _source: &Image,
        _map: &Image,
        _sampling: super::WarpSampling,
        _cancel: Option<&AtomicBool>,
    ) -> Option<(Image, super::BlurExecution)> {
        None
    }

    /// Run connected same-grid filters with only their last result crossing back to the host
    fn gray_filters(&self, _inputs: &[&Image], _filters: &[super::GrayFilter], _cancel: Option<&AtomicBool>) -> Option<(Image, super::BlurExecution)> {
        None
    }
}

pub type BlurDispatch<'a> = dyn FnMut(&Image, &[BlurAxis], OutputFormat) -> Result<Option<Image>, String> + 'a;
