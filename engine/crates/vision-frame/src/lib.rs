//! Frame economy: recognise only rows whose pixels are new.
//!
//! The chat feed is mostly static and, when it scrolls, most rows are the same
//! crops in new positions. Hashing a crop costs microseconds; a recognizer pass
//! costs milliseconds. A frame made of already-seen rows must not call OCR.

use std::collections::HashMap;
use std::sync::Arc;

/// Fast, stable 64-bit fingerprint of a row crop.
///
/// Four independent lanes consume 32 bytes per step, so the multiply chains
/// overlap instead of forming one serial dependency chain. The final splitmix64
/// avalanche keeps a one-byte edit visible. Stable across builds (unlike
/// `DefaultHasher`).
pub fn fingerprint(bytes: &[u8]) -> u64 {
    const LANE: [u64; 4] = [
        0x9e37_79b9_7f4a_7c15,
        0xc2b2_ae3d_27d4_eb4f,
        0x1656_67b1_9e37_79f9,
        0x85eb_ca6b_38d0_13dd,
    ];
    let mut hash = [
        0x243f_6a88_85a3_08d3 ^ bytes.len() as u64,
        0x1319_8a2e_0370_7344,
        0xa409_3822_299f_31d0,
        0x082e_fa98_ec4e_6c89,
    ];
    let (chunks, mut rest) = bytes.as_chunks::<32>();
    for chunk in chunks {
        let words = [
            u64::from_le_bytes(chunk[0..8].try_into().expect("8-byte lane")),
            u64::from_le_bytes(chunk[8..16].try_into().expect("8-byte lane")),
            u64::from_le_bytes(chunk[16..24].try_into().expect("8-byte lane")),
            u64::from_le_bytes(chunk[24..32].try_into().expect("8-byte lane")),
        ];
        // Four independent multiply chains; the rotate is deferred to the
        // final fold so it is not on each lane's critical path.
        for index in 0..4 {
            hash[index] = (hash[index] ^ words[index]).wrapping_mul(LANE[index]);
        }
    }
    while rest.len() >= 8 {
        let (word, tail) = rest.split_at(8);
        let word = u64::from_le_bytes(word.try_into().expect("8-byte chunk"));
        hash[0] = (hash[0] ^ word).wrapping_mul(LANE[0]);
        rest = tail;
    }
    let mut tail = 0u64;
    for (index, byte) in rest.iter().enumerate() {
        tail |= u64::from(*byte) << (index * 8);
    }
    hash[1] = (hash[1] ^ tail).wrapping_mul(LANE[1]);
    let mut mixed = hash[0]
        .rotate_left(7)
        .wrapping_add(hash[1].rotate_left(13))
        .wrapping_add(hash[2].rotate_left(29))
        .wrapping_add(hash[3].rotate_left(47));
    mixed ^= mixed >> 30;
    mixed = mixed.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    mixed ^= mixed >> 27;
    mixed = mixed.wrapping_mul(0x94d0_49bb_1331_11eb);
    mixed ^ (mixed >> 31)
}

#[derive(Debug, Clone)]
struct CachedRow {
    fingerprint: u64,
    text: Arc<str>,
}

#[derive(Debug, Clone)]
struct SeenRow {
    text: Arc<str>,
    last_used: u64,
}

/// Per-slot cache plus a bounded fingerprint index.
///
/// The slot cache answers "is this exact position unchanged?". The fingerprint
/// index answers "have I already read these pixels anywhere?", which is what
/// makes a scrolling feed cheap. Text is shared, not copied.
#[derive(Debug)]
pub struct RowCache {
    slots: Vec<Option<CachedRow>>,
    seen: HashMap<u64, SeenRow>,
    capacity: usize,
    clock: u64,
}

impl Default for RowCache {
    fn default() -> Self {
        Self::new(0)
    }
}

impl RowCache {
    pub fn new(slots: usize) -> Self {
        Self::with_capacity(slots, 256)
    }

    pub fn with_capacity(slots: usize, capacity: usize) -> Self {
        Self {
            slots: vec![None; slots],
            seen: HashMap::new(),
            capacity,
            clock: 0,
        }
    }

    pub fn resize(&mut self, slots: usize) {
        self.slots.resize(slots, None);
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// True when these pixels have not been read in this position or any other.
    pub fn needs_work(&mut self, slot: usize, fingerprint: u64) -> bool {
        self.lookup(slot, fingerprint).is_none()
    }

    /// Text for this slot, falling back to the same pixels seen elsewhere.
    /// Access refreshes the index entry's age.
    pub fn lookup(&mut self, slot: usize, fingerprint: u64) -> Option<&str> {
        self.clock += 1;
        let now = self.clock;
        let slot_hit = self
            .slots
            .get(slot)
            .and_then(Option::as_ref)
            .is_some_and(|row| row.fingerprint == fingerprint);
        // A slot hit must also refresh the index, or a hot row can age out and
        // be re-read after a scroll.
        if let Some(seen) = self.seen.get_mut(&fingerprint) {
            seen.last_used = now;
        }
        if slot_hit {
            return self.slots[slot].as_ref().map(|row| row.text.as_ref());
        }
        self.seen.get(&fingerprint).map(|row| row.text.as_ref())
    }

    /// Store a result, including an empty read, so blank rows are not re-run.
    pub fn store(&mut self, slot: usize, fingerprint: u64, text: impl Into<String>) {
        if slot >= self.slots.len() {
            return;
        }
        let text: Arc<str> = Arc::from(text.into());
        self.slots[slot] = Some(CachedRow {
            fingerprint,
            text: Arc::clone(&text),
        });
        if let Some(row) = self.seen.get_mut(&fingerprint) {
            self.clock += 1;
            row.last_used = self.clock;
            row.text = text;
            return;
        }
        let oldest = if self.seen.len() >= self.capacity {
            self.seen
                .iter()
                .min_by_key(|(_, row)| row.last_used)
                .map(|(key, _)| *key)
        } else {
            None
        };
        if let Some(oldest) = oldest {
            self.seen.remove(&oldest);
        }
        self.clock += 1;
        self.seen.insert(
            fingerprint,
            SeenRow {
                text,
                last_used: self.clock,
            },
        );
    }

    pub fn clear(&mut self) {
        self.slots.fill(None);
        self.seen.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slot_needs_work_until_it_is_read() {
        let mut cache = RowCache::new(3);
        assert!(cache.needs_work(1, 42));
        assert_eq!(cache.lookup(1, 42), None);
    }

    #[test]
    fn unchanged_pixels_reuse_the_text() {
        let mut cache = RowCache::new(1);
        cache.store(0, 7, "Black Stone x 10");
        assert!(!cache.needs_work(0, 7));
        assert_eq!(cache.lookup(0, 7), Some("Black Stone x 10"));
    }

    #[test]
    fn changed_pixels_require_a_new_read() {
        let mut cache = RowCache::new(1);
        cache.store(0, 7, "Black Stone x 10");
        assert!(cache.needs_work(0, 8));
        assert_eq!(cache.lookup(0, 8), None, "stale text must not leak");
    }

    #[test]
    fn a_scrolled_row_is_free_in_a_new_slot() {
        let mut cache = RowCache::new(2);
        cache.store(0, 11, "Cron Stone x 5");
        assert!(!cache.needs_work(1, 11));
        assert_eq!(cache.lookup(1, 11), Some("Cron Stone x 5"));
    }

    #[test]
    fn an_empty_read_is_cached_too() {
        let mut cache = RowCache::new(1);
        cache.store(0, 1, "");
        assert!(!cache.needs_work(0, 1));
        assert_eq!(cache.lookup(0, 1), Some(""));
    }

    #[test]
    fn out_of_range_slots_are_ignored() {
        let mut cache = RowCache::new(2);
        assert!(cache.needs_work(9, 1));
        cache.store(9, 1, "nope");
        assert_eq!(cache.lookup(9, 1), None);
    }

    #[test]
    fn resize_keeps_existing_rows_and_adds_blanks() {
        let mut cache = RowCache::new(1);
        cache.store(0, 1, "Cron Stone x 5");
        cache.resize(3);
        assert_eq!(cache.lookup(0, 1), Some("Cron Stone x 5"));
        assert!(cache.needs_work(2, 2), "new pixels still need a read");
    }

    #[test]
    fn fingerprint_is_stable_and_sensitive() {
        let a = [1u8, 2, 3, 4, 5, 6, 7, 8, 9];
        assert_eq!(fingerprint(&a), fingerprint(&a));
        let mut b = a;
        b[8] ^= 1;
        assert_ne!(fingerprint(&a), fingerprint(&b));
    }

    #[test]
    fn one_changed_row_costs_one_read() {
        let mut cache = RowCache::new(3);
        let rows = [[1u8; 8], [2u8; 8], [3u8; 8]];
        for (slot, row) in rows.iter().enumerate() {
            cache.store(slot, fingerprint(&row[..]), format!("row {slot}"));
        }
        let mut changed = rows;
        changed[1] = [9u8; 8];
        let work = changed
            .iter()
            .enumerate()
            .filter(|(slot, row)| cache.needs_work(*slot, fingerprint(&row[..])))
            .count();
        assert_eq!(work, 1);
    }

    #[test]
    fn eviction_is_by_least_recent_use() {
        let mut cache = RowCache::with_capacity(1, 2);
        cache.store(0, 1, "one");
        cache.store(0, 2, "two");
        assert_eq!(cache.lookup(0, 1), Some("one"), "refresh entry 1");
        cache.store(0, 3, "three");
        assert!(!cache.needs_work(0, 1), "recently used stays");
        assert!(cache.needs_work(0, 2), "least recently used goes");
    }

    #[test]
    fn a_slot_hit_keeps_the_entry_hot_after_a_scroll() {
        let mut cache = RowCache::with_capacity(2, 2);
        cache.store(0, 1, "one");
        cache.store(1, 2, "two");
        assert_eq!(
            cache.lookup(0, 1),
            Some("one"),
            "slot hit refreshes the index"
        );
        cache.store(1, 3, "three");
        assert_eq!(
            cache.lookup(1, 1),
            Some("one"),
            "the refreshed entry survives eviction"
        );
        assert!(cache.needs_work(1, 2), "the colder entry is evicted");
    }

    #[test]
    fn the_index_is_bounded() {
        let mut cache = RowCache::new(1);
        for key in 0..300u64 {
            cache.store(0, key, "x");
        }
        assert!(cache.seen.len() <= 256);
        assert!(cache.needs_work(0, 0), "oldest entries are evicted");
    }
}
