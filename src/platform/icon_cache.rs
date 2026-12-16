//! Small bounded cache for the browser's decoded icons and failed reads.

use alloc::vec::Vec;

// Two full widescreen grid pages (4 columns × 5 rows) fit at once.
// At 24 KiB per RGBA8 icon this costs at most 960 KiB of MEM2.
pub(super) const CAPACITY: usize = 40;

/// Only verified malformed data removes an icon from catalog filters.
pub(super) enum IconRead<T> {
    Ready(T),
    Invalid,
    Unavailable,
}

impl<T> IconRead<T> {
    pub(super) fn classify<E>(decoded: Result<T, E>, transient: impl FnOnce(&E) -> bool) -> Self {
        match decoded {
            Ok(texture) => Self::Ready(texture),
            Err(error) if transient(&error) => Self::Unavailable,
            Err(_) => Self::Invalid,
        }
    }

    pub(super) fn take_result(self) -> (Option<T>, bool) {
        match self {
            Self::Ready(texture) => (Some(texture), false),
            Self::Invalid => (None, true),
            Self::Unavailable => (None, false),
        }
    }
}

pub(super) fn current_icon_request(
    generation: u32,
    active_generation: u32,
    cancelled: bool,
) -> bool {
    !cancelled && generation == active_generation
}

pub(crate) struct IconCache<T> {
    entries: Vec<(usize, Option<T>)>,
}

impl<T> Default for IconCache<T> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}

impl<T> IconCache<T> {
    #[cfg(feature = "emulator-acceptance")]
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Prepare a bounded set before publishing the catalog that owns its indices.
    pub(crate) fn preload(
        indices: impl IntoIterator<Item = usize>,
        mut read: impl FnMut(usize) -> Option<T>,
    ) -> Self {
        let mut cache = Self::default();
        for index in indices.into_iter().take(CAPACITY) {
            cache.insert(index, read(index));
        }
        cache
    }

    pub(crate) fn get(&self, index: usize) -> Option<&T> {
        self.entries
            .iter()
            .find(|(key, _)| *key == index)?
            .1
            .as_ref()
    }

    pub(crate) fn needs_load(&self, index: usize) -> bool {
        !self.entries.iter().any(|(key, _)| *key == index)
    }

    pub(crate) fn retain_recent_page(&mut self, visible: impl Fn(usize) -> bool) {
        // Stable partition without allocating: keep currently visible icons
        // at the back, where insertion will not evict them.
        let mut next_hidden = 0;
        for position in 0..self.entries.len() {
            if !visible(self.entries[position].0) {
                self.entries[next_hidden..=position].rotate_right(1);
                next_hidden += 1;
            }
        }
    }

    pub(crate) fn insert(&mut self, index: usize, texture: Option<T>) {
        if !self.needs_load(index) {
            return;
        }
        if self.entries.len() == CAPACITY {
            self.entries.remove(0);
        } else if self.entries.try_reserve(1).is_err() {
            return;
        }
        self.entries.push((index, texture));
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_memory_without_evicting_the_visible_page() {
        let mut cache = IconCache::default();
        for index in 0..CAPACITY {
            cache.insert(index, Some(index));
        }
        cache.retain_recent_page(|index| index < 20);
        for index in CAPACITY..CAPACITY + 20 {
            cache.insert(index, Some(index));
        }
        assert_eq!(cache.entries.len(), CAPACITY);
        assert!((0..20).all(|index| cache.get(index) == Some(&index)));
        assert!((20..40).all(|index| cache.needs_load(index)));
        assert!((40..60).all(|index| cache.get(index) == Some(&index)));
    }

    #[test]
    fn preloading_attempts_only_the_budget_and_keeps_original_catalog_indices() {
        let mut reads = Vec::new();
        let cache = IconCache::preload((0..100).step_by(2), |index| {
            reads.push(index);
            (index != 2).then_some(index)
        });
        assert_eq!(reads, (0..CAPACITY * 2).step_by(2).collect::<Vec<_>>());
        assert_eq!(cache.get(4), Some(&4));
        assert_eq!(cache.get(2), None);
        assert!(!cache.needs_load(2));
        assert!(cache.needs_load(CAPACITY * 2));
    }

    #[test]
    fn icon_worker_invalidates_only_current_definitive_format_failures() {
        assert!(current_icon_request(7, 7, false));
        assert!(!current_icon_request(7, 8, false));
        assert!(!current_icon_request(7, 7, true));
        assert_eq!(
            IconRead::classify(Ok::<_, u8>(12), |_| false).take_result(),
            (Some(12), false)
        );
        assert_eq!(
            IconRead::<u8>::classify(Err(1), |code| *code == 1).take_result(),
            (None, false)
        );
        assert_eq!(
            IconRead::<u8>::classify(Err(2), |code| *code == 1).take_result(),
            (None, true)
        );
    }

    #[test]
    fn remembers_failed_reads_until_catalog_replacement() {
        let mut cache = IconCache::<usize>::default();
        cache.insert(4, None);
        assert!(!cache.needs_load(4));
        assert_eq!(cache.get(4), None);
        cache.clear();
        assert!(cache.needs_load(4));
    }
}
