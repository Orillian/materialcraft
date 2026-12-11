use craft_texture::Image;
use std::sync::{Arc, Weak};

pub(crate) type Allocation = (Weak<dyn Send + Sync>, usize, bool);

pub(crate) fn allocation(image: &Image) -> Allocation {
    image.pixel_allocation()
}

/// Borrow already-resident float samples without expanding a compact plane.
pub fn resident_floats(image: &Image) -> Option<&[f32]> {
    (!allocation(image).2).then(|| image.data())
}

// The released texture revision stores only float planes. Packed-capable revisions provide
// Image::pixel_allocation directly, with the same weak identity and byte-accounting contract
trait PixelAllocation {
    fn pixel_allocation(&self) -> Allocation;
}

impl PixelAllocation for Image {
    fn pixel_allocation(&self) -> Allocation {
        let data = self.shared_data();
        (Arc::downgrade(data) as Weak<dyn Send + Sync>, data.capacity() * size_of::<f32>(), false)
    }
}

pub(crate) struct ExpandablePlane {
    pub image: Image,
    pub charged: usize,
}

impl PixelAllocation for ExpandablePlane {
    fn pixel_allocation(&self) -> Allocation {
        self.image.pixel_allocation()
    }
}

impl ExpandablePlane {
    pub fn growth(&self) -> (usize, bool) {
        let (_, bytes, can_grow) = self.pixel_allocation();
        (bytes.saturating_sub(self.charged), can_grow)
    }
}
