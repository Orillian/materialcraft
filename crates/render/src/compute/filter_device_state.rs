use super::blur_device::BlurDevice;
use std::time::Instant;

#[derive(Default)]
pub(super) enum FilterDeviceState {
    #[default]
    Cold,
    WarpSeen,
    Ready(Box<BlurDevice>),
    Unavailable,
}

impl FilterDeviceState {
    pub fn cold(&self) -> bool {
        matches!(self, Self::Cold | Self::WarpSeen)
    }

    pub fn acquire(&mut self, force: bool, warp: bool) -> Option<(&mut BlurDevice, f64)> {
        if warp && !force && matches!(self, Self::Cold) {
            // A single warp costs less on CPU than opening a compute device
            *self = Self::WarpSeen;
            return None;
        }

        let mut setup_ms = 0.0;
        if self.cold() {
            let start = Instant::now();
            *self = BlurDevice::open(force).map_or(Self::Unavailable, |device| Self::Ready(Box::new(device)));
            setup_ms = start.elapsed().as_secs_f64() * 1000.0;
        }

        match self {
            Self::Ready(device) => Some((device, setup_ms)),
            _ => None,
        }
    }
}
