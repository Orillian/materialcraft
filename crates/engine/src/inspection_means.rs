use craft_texture::Image;
use std::{
    collections::HashMap,
    sync::{Arc, Weak},
};

type PlaneIdentity = (usize, u32, u32, usize);
type SavedMean = (Weak<Vec<f32>>, [f32; 4]);

/// Only the last inspection's planes. A weak owner protects against address recycling
/// and lets an edited or closed document release its pixels immediately.
#[derive(Default)]
pub(crate) struct InspectionMeans {
    planes: HashMap<PlaneIdentity, SavedMean>,
}

impl InspectionMeans {
    pub fn mean(&mut self, previous: &Self, image: &Image) -> [f32; 4] {
        let data = image.shared_data();
        let key = (Arc::as_ptr(data) as usize, image.width(), image.height(), image.channels());
        self.planes.entry(key).or_insert_with(|| previous.planes.get(&key).cloned().unwrap_or_else(|| (Arc::downgrade(data), image.mean()))).1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use craft_texture::{Kind, Limits};

    #[test]
    fn aliased_gray_and_rgba_views_keep_their_own_means_and_release_their_pixels() {
        let data = Arc::new(vec![0.125, 0.25, 0.5, 1.0]);
        let witness = Arc::downgrade(&data);
        let gray = Image::from_data(2, 2, Kind::Gray, data.clone(), &Limits::default()).unwrap();
        let color = Image::from_data(1, 1, Kind::Color, data, &Limits::default()).unwrap();
        let mut previous = InspectionMeans::default();
        let mut current = InspectionMeans::default();
        assert_ne!(color.mean(), gray.mean());
        for _ in 0..2 {
            assert_eq!(current.mean(&previous, &gray), gray.mean());
            assert_eq!(current.mean(&previous, &color), color.mean());
            previous = std::mem::take(&mut current);
        }

        drop((gray, color));
        assert!(witness.upgrade().is_none());
    }
}
