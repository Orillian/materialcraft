use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use craft_texture::Image;
use materialcraft_nodes::BitmapColorSpace;

const DEFAULT_LIMIT_BYTES: usize = 128 << 20;
const MAX_ENTRIES: usize = 128;

type ImageKey = (u64, BitmapColorSpace);

/// Decoded bitmaps are expendable: resources and active cooks own their source and output data.
pub(crate) struct DecodedImages {
    images: HashMap<ImageKey, (Image, u64)>,
    resources: HashSet<u64>,
    pending: HashMap<ImageKey, Arc<OnceLock<Option<Image>>>>,
    bytes: usize,
    limit: usize,
    tick: u64,
}

impl Default for DecodedImages {
    fn default() -> Self {
        Self::new(DEFAULT_LIMIT_BYTES)
    }
}

impl DecodedImages {
    pub fn new(limit: usize) -> Self {
        Self { images: HashMap::new(), resources: HashSet::new(), pending: HashMap::new(), bytes: 0, limit, tick: 0 }
    }

    /// Workers share a decode for each live resource and color space. Other keys can decode concurrently.
    pub fn decode(cache: &Mutex<Self>, key: ImageKey, read: impl FnOnce() -> Option<Image>) -> Option<Image> {
        let pending = {
            let mut state = cache.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(image) = state.get(&key) {
                return Some(image);
            }
            state.resources.contains(&key.0).then(|| state.pending.entry(key).or_default().clone())
        };
        let Some(pending) = pending else { return read() };
        let image = pending.get_or_init(read).clone();
        let mut state = cache.lock().unwrap_or_else(PoisonError::into_inner);
        // Replacement can retire this request and start another one before the decoder returns
        if state.pending.get(&key).is_some_and(|active| Arc::ptr_eq(active, &pending)) {
            state.pending.remove(&key);
            if let Some(image) = &image {
                state.insert(key, image.clone());
            }
        }
        image
    }

    fn get(&mut self, key: &ImageKey) -> Option<Image> {
        self.tick = self.tick.saturating_add(1);
        self.images.get_mut(key).map(|(image, used)| {
            *used = self.tick;
            image.clone()
        })
    }

    fn insert(&mut self, key: ImageKey, image: Image) {
        if let Some((old, _)) = self.images.remove(&key) {
            self.bytes = self.bytes.saturating_sub(bytes(&old));
        }

        let size = bytes(&image);

        // A large decode can serve its current cook without occupying the persistent cache
        if size == 0 || size > self.limit {
            return;
        }

        while self.bytes > self.limit - size || self.images.len() >= MAX_ENTRIES {
            let Some(key) = self.images.iter().min_by_key(|(_, (_, used))| *used).map(|(key, _)| *key) else { break };
            if let Some((old, _)) = self.images.remove(&key) {
                self.bytes = self.bytes.saturating_sub(bytes(&old));
            }
        }

        self.tick = self.tick.saturating_add(1);
        self.images.insert(key, (image, self.tick));
        self.bytes += size;
    }

    pub fn retain_resources(&mut self, hashes: HashSet<u64>) {
        self.images.retain(|(hash, _), _| hashes.contains(hash));
        self.pending.retain(|(hash, _), _| hashes.contains(hash));
        self.resources = hashes;
        self.bytes = self.images.values().map(|(image, _)| bytes(image)).sum();
    }

    pub fn clear(&mut self) {
        self.images.clear();
        self.pending.clear();
        self.resources.clear();
        self.bytes = 0;
    }
}

fn bytes(image: &Image) -> usize {
    image.data().len().saturating_mul(size_of::<f32>())
}

#[cfg(test)]
mod tests {
    use super::*;
    use craft_texture::Kind;
    use std::sync::Arc;

    #[test]
    fn a_failed_decode_can_retry_and_retired_in_flight_results_stay_with_the_worker() {
        let cache = Mutex::new(DecodedImages::new(128));
        let key = (17, BitmapColorSpace::Linear);
        cache.lock().unwrap().retain_resources(HashSet::from([key.0]));
        assert!(DecodedImages::decode(&cache, key, || None).is_none());
        let older = DecodedImages::decode(&cache, key, || {
            // The user removes the resource after decoding starts
            cache.lock().unwrap().retain_resources(HashSet::new());
            Some(Image::filled(4, 4, Kind::Gray, [0.5; 4]))
        })
        .unwrap();
        let plane = Arc::downgrade(older.shared_data());
        drop(older);
        assert!(plane.upgrade().is_none());
        assert!(cache.lock().unwrap().get(&key).is_none());
    }

    #[test]
    fn repeated_decodes_are_bounded_and_evicted_images_are_released() {
        let mut cache = DecodedImages::new(128);
        let image = Image::filled(4, 4, Kind::Gray, [0.5; 4]);
        let weak = Arc::downgrade(image.shared_data());
        cache.insert((0, BitmapColorSpace::Srgb), image);
        for key in 1..1_000 {
            let space = if key % 2 == 0 { BitmapColorSpace::Linear } else { BitmapColorSpace::Srgb };
            cache.insert((key, space), Image::filled(4, 4, Kind::Gray, [0.5; 4]));

            assert!(cache.bytes <= 128);
            assert!(cache.images.len() <= 2);
        }

        assert!(weak.upgrade().is_none());
        assert!(cache.get(&(999, BitmapColorSpace::Srgb)).is_some());

        cache.retain_resources(HashSet::new());

        assert_eq!(cache.bytes, 0);
        assert!(cache.images.is_empty());
    }

    #[test]
    fn large_images_bypass_the_cache_and_recent_reads_survive_eviction() {
        let mut cache = DecodedImages::new(128);
        for key in 0..2 {
            cache.insert((key, BitmapColorSpace::Srgb), Image::filled(4, 4, Kind::Gray, [0.5; 4]));
        }

        assert!(cache.get(&(0, BitmapColorSpace::Srgb)).is_some());

        cache.insert((2, BitmapColorSpace::Srgb), Image::filled(4, 4, Kind::Gray, [0.5; 4]));

        assert!(cache.get(&(1, BitmapColorSpace::Srgb)).is_none());

        let large = Image::filled(16, 16, Kind::Gray, [0.5; 4]);
        let weak = Arc::downgrade(large.shared_data());
        cache.insert((3, BitmapColorSpace::Srgb), large);

        assert!(weak.upgrade().is_none());
        assert!(cache.get(&(0, BitmapColorSpace::Srgb)).is_some());

        cache.clear();

        assert_eq!(cache.bytes, 0);
    }
}
