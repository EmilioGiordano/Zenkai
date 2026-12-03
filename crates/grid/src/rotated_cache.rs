use std::cell::{RefCell, RefMut};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::{Global, SharedString};

// About a screenful of cells at the smallest zoom, so scrolling does not rebuild SVGs.
const MAX_ENTRIES: usize = 2_048;
// GPUI never frees a sprite from its atlas, so what a file can make the atlas hold is
// bounded here: past this many atlas pixels a new text draws flat, upright, instead.
const MAX_ATLAS_PIXELS: u64 = 48_000_000;

#[derive(Clone)]
pub(crate) struct Rendered {
    pub path: SharedString,
    pub data: Arc<[u8]>,
    pub width: u32,
    pub height: u32,
}

// `None` is a text that draws flat for good: over budget, or its sprite could not be
// allocated, so no frame retries the rasterisation.
struct Slot {
    rendered: Option<Rendered>,
    used: u64,
}

#[derive(Default)]
pub(crate) struct Sprites {
    slots: HashMap<u64, Slot>,
    created: HashSet<u64>,
    atlas_pixels: u64,
    tick: u64,
}

impl Sprites {
    pub(crate) fn get(&mut self, key: u64) -> Option<Option<Rendered>> {
        self.tick += 1;
        let tick = self.tick;
        self.slots.get_mut(&key).map(|slot| {
            slot.used = tick;
            slot.rendered.clone()
        })
    }

    // A key that already has its sprite costs nothing again: the atlas finds it by path.
    pub(crate) fn admit(&mut self, key: u64, pixels: u64) -> bool {
        if self.created.contains(&key) {
            return true;
        }
        if self.atlas_pixels.saturating_add(pixels) > MAX_ATLAS_PIXELS {
            return false;
        }
        self.atlas_pixels += pixels;
        self.created.insert(key);
        true
    }

    pub(crate) fn put(&mut self, key: u64, rendered: Option<Rendered>) {
        if !self.slots.contains_key(&key) && self.slots.len() >= MAX_ENTRIES {
            let oldest = self
                .slots
                .iter()
                .min_by_key(|(_, slot)| slot.used)
                .map(|(key, _)| *key);
            if let Some(oldest) = oldest {
                self.slots.remove(&oldest);
            }
        }
        self.tick += 1;
        self.slots.insert(
            key,
            Slot {
                rendered,
                used: self.tick,
            },
        );
    }
}

#[derive(Default)]
pub(crate) struct SpriteCache(RefCell<Sprites>);

impl SpriteCache {
    pub(crate) fn state(&self) -> RefMut<'_, Sprites> {
        self.0.borrow_mut()
    }
}

impl Global for SpriteCache {}

#[cfg(test)]
mod tests {
    use super::{MAX_ATLAS_PIXELS, MAX_ENTRIES, Sprites};

    #[test]
    fn a_new_text_past_the_atlas_budget_is_refused_but_a_known_one_is_not() {
        let mut sprites = Sprites::default();
        assert!(sprites.admit(1, MAX_ATLAS_PIXELS));
        assert!(!sprites.admit(2, 1));
        assert!(sprites.admit(1, MAX_ATLAS_PIXELS));
    }

    #[test]
    fn a_refused_text_stays_flat_without_asking_again() {
        let mut sprites = Sprites::default();
        sprites.put(7, None);
        assert!(matches!(sprites.get(7), Some(None)));
        assert!(sprites.get(8).is_none());
    }

    #[test]
    fn a_full_cache_drops_the_least_recently_used_entry_only() {
        let mut sprites = Sprites::default();
        for key in 0..MAX_ENTRIES as u64 {
            sprites.put(key, None);
        }
        assert!(sprites.get(0).is_some());
        sprites.put(u64::MAX, None);
        assert!(sprites.get(0).is_some(), "recently used stays");
        assert!(sprites.get(1).is_none(), "the oldest goes");
        assert!(sprites.get(2).is_some());
        assert!(sprites.get(u64::MAX).is_some());
    }
}
