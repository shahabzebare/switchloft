//! Envelope ids already delivered, for dedupe (spec R10): a 10 000-entry LRU
//! per server that lives across reconnects.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

/// How many ids each server remembers.
pub(crate) const SEEN_CAPACITY: usize = 10_000;

/// The ids of the last [`SEEN_CAPACITY`] envelopes, least recently seen
/// evicted first. Seeing an id again (a duplicate) makes it recent again.
///
/// Each id has a stamp in the map; the queue holds `(id, stamp)` in the
/// order they were touched. An entry whose stamp is older than the map's is
/// stale and skipped when it reaches the front, and the queue is compacted
/// when stale entries pile up, so every operation is amortized O(1) and the
/// queue stays under twice the capacity.
pub(crate) struct SeenIds {
    capacity: usize,
    stamps: HashMap<Arc<str>, u64>,
    order: VecDeque<(Arc<str>, u64)>,
    next_stamp: u64,
}

impl SeenIds {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            stamps: HashMap::new(),
            order: VecDeque::new(),
            next_stamp: 0,
        }
    }

    /// Whether `id` was recorded before. A hit makes it the most recent.
    pub(crate) fn seen(&mut self, id: &str) -> bool {
        let Some((key, _)) = self.stamps.get_key_value(id) else {
            return false;
        };
        let key = Arc::clone(key);
        self.touch(key);
        true
    }

    /// Records a delivered id, evicting the least recently seen one when
    /// full.
    pub(crate) fn record(&mut self, id: &str) {
        if self.seen(id) {
            return;
        }
        self.touch(Arc::from(id));
        while self.stamps.len() > self.capacity {
            let Some((oldest, stamp)) = self.order.pop_front() else {
                break;
            };
            if self.stamps.get(&oldest) == Some(&stamp) {
                self.stamps.remove(&oldest);
            }
        }
    }

    /// Makes `id` the most recent, adding it if new.
    fn touch(&mut self, id: Arc<str>) {
        let stamp = self.next_stamp;
        self.next_stamp = self.next_stamp.wrapping_add(1);
        self.stamps.insert(Arc::clone(&id), stamp);
        self.order.push_back((id, stamp));
        if self.order.len() > 2 * self.capacity {
            let stamps = &self.stamps;
            self.order
                .retain(|(id, stamp)| stamps.get(id) == Some(stamp));
        }
    }

    /// How many ids are remembered.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.stamps.len()
    }

    /// How long the queue is, stale entries included.
    #[cfg(test)]
    fn queue_len(&self) -> usize {
        self.order.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seen_ids_drop_a_repeated_id() {
        let mut seen = SeenIds::new(SEEN_CAPACITY);
        assert!(!seen.seen("evt_1"));
        seen.record("evt_1");
        assert!(seen.seen("evt_1"));
        assert!(!seen.seen("evt_2"));
        assert_eq!(seen.len(), 1);
    }

    #[test]
    fn seen_ids_forget_the_least_recently_seen_after_10000() {
        let mut seen = SeenIds::new(SEEN_CAPACITY);
        for n in 0..SEEN_CAPACITY {
            seen.record(&format!("evt_{n}"));
        }
        assert_eq!(seen.len(), SEEN_CAPACITY);
        seen.record("evt_new");
        assert_eq!(seen.len(), SEEN_CAPACITY);
        assert!(!seen.seen("evt_0"), "the oldest was forgotten");
        assert!(seen.seen("evt_1") && seen.seen("evt_new"));
    }

    #[test]
    fn a_repeat_makes_an_id_recent_again() {
        let mut seen = SeenIds::new(3);
        for id in ["a", "b", "c"] {
            seen.record(id);
        }
        assert!(seen.seen("a"), "a duplicate of a");
        seen.record("d");
        assert!(!seen.seen("b"), "b is now the least recent");
        assert!(seen.seen("a") && seen.seen("c") && seen.seen("d"));
    }

    #[test]
    fn the_queue_stays_bounded_under_repeats() {
        let mut seen = SeenIds::new(4);
        for id in ["a", "b", "c", "d"] {
            seen.record(id);
        }
        for _ in 0..1_000 {
            assert!(seen.seen("a"));
        }
        assert!(seen.queue_len() <= 8, "{}", seen.queue_len());
        seen.record("e");
        assert!(!seen.seen("b"));
        assert!(seen.seen("a"));
    }
}
