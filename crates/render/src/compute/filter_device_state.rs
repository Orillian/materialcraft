use super::blur_device::BlurDevice;
use std::{thread::JoinHandle, time::Instant};

#[derive(Default)]
pub(super) enum FilterDeviceState {
    #[default]
    Cold,
    WarpSeen,
    Opening(JoinHandle<Option<BlurDevice>>),
    Ready(Box<BlurDevice>),
    Unavailable,
}

impl FilterDeviceState {
    pub fn cold(&self) -> bool {
        matches!(self, Self::Cold | Self::WarpSeen)
    }

    fn from_probe(device: Option<BlurDevice>) -> Self {
        device.map_or(Self::Unavailable, |device| Self::Ready(Box::new(device)))
    }

    pub fn acquire(&mut self, force: bool, warp: bool) -> Option<(&mut BlurDevice, f64)> {
        if let Self::Opening(thread) = self {
            if !thread.is_finished() {
                return None;
            }
            let Self::Opening(thread) = std::mem::replace(self, Self::Unavailable) else { return None };
            *self = Self::from_probe(thread.join().ok().flatten());
        }

        let mut setup_ms = 0.0;
        if self.cold() {
            if warp && !force {
                // One uncached warp costs less on CPU than opening Vulkan. Repeated demand
                // starts one background probe; ready branches can use the CPU while it opens.
                *self = if matches!(self, Self::Cold) {
                    Self::WarpSeen
                } else {
                    std::thread::Builder::new()
                        .name("materialcraft-filter-device".into())
                        .spawn(|| BlurDevice::open(false))
                        .map_or(Self::Unavailable, Self::Opening)
                };
                return None;
            }
            let start = Instant::now();
            *self = Self::from_probe(BlurDevice::open(force));
            setup_ms = start.elapsed().as_secs_f64() * 1000.0;
        }

        match self {
            Self::Ready(device) => Some((device, setup_ms)),
            _ => None,
        }
    }
}
