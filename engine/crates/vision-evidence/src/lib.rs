//! Exactly-once evidence: the rules that stop a missed read from becoming loot.
//!
//! Ported from `desktop/loot_tracker.py` (`LootSnapshots`, `TextFeedSnapshots`)
//! and `desktop/item_events.py` (`PopupSnapshots`). Keep the Python regression
//! tests alongside every change: `tests/test_text_feed.py` is the contract.

use std::collections::HashMap;
use vision_core::ItemEvent;

/// One screen-row slot. `None` is an unreadable hole, never an empty row.
pub type Slots = Vec<Option<ItemEvent>>;

/// Largest suffix of `old` that equals the prefix of `new`.
fn shared_overlap<T: PartialEq>(old: &[T], new: &[T], minimum: usize) -> Option<usize> {
    let maximum = old.len().min(new.len());
    if maximum < minimum {
        return None;
    }
    (minimum..=maximum)
        .rev()
        .find(|&size| old[old.len() - size..] == new[..size])
}

/// Align the old rows to the new rows, allowing a hole to stand in for one row.
///
/// A suffix/prefix overlap with holes can shift a counted row when a spurious
/// band (a cursor, a tooltip) appears before it: the row is then re-counted as
/// new. A small sequence alignment matches the row itself instead of its index,
/// while still requiring `minimum` readable matches before anything is accepted.
fn align_slots(
    old: &[Option<ItemEvent>],
    new: &[Option<ItemEvent>],
) -> Option<(Vec<(usize, usize)>, usize)> {
    let (rows, columns) = (old.len(), new.len());
    let stride = columns + 1;
    let mut scores = vec![0i32; (rows + 1) * stride];
    let bonus = |old: &Option<ItemEvent>, new: &Option<ItemEvent>| -> Option<i32> {
        match (old, new) {
            (Some(a), Some(b)) if a == b => Some(1_010),
            (None, Some(_)) | (Some(_), None) => Some(10),
            (None, None) => Some(0),
            _ => None,
        }
    };
    for row in 1..=rows {
        for column in 1..=columns {
            let mut best =
                scores[(row - 1) * stride + column].max(scores[row * stride + column - 1]);
            if let Some(value) = bonus(&old[row - 1], &new[column - 1]) {
                best = best.max(scores[(row - 1) * stride + column - 1] + value);
            }
            scores[row * stride + column] = best;
        }
    }
    let mut pairs = Vec::new();
    let mut known = 0usize;
    let (mut row, mut column) = (rows, columns);
    while row > 0 && column > 0 {
        let diagonal = bonus(&old[row - 1], &new[column - 1])
            .filter(|value| *value > 0)
            .map(|value| (value, scores[(row - 1) * stride + column - 1] + value));
        if let Some((value, _)) =
            diagonal.filter(|(_, expected)| scores[row * stride + column] == *expected)
        {
            if value >= 1_010 {
                known += 1;
            }
            pairs.push((row - 1, column - 1));
            row -= 1;
            column -= 1;
            continue;
        }
        if scores[(row - 1) * stride + column] >= scores[row * stride + column - 1] {
            row -= 1;
        } else {
            column -= 1;
        }
    }
    pairs.reverse();
    if pairs.is_empty() {
        return None;
    }
    // The feed scrolls down: new rows enter at the bottom, so every readable
    // row before the first match or after the last old match means the frame is
    // a replacement (or a scroll up), not loot. Holes at those edges are fine.
    let first_new = pairs[0].1;
    if new[..first_new].iter().any(Option::is_some) {
        return None;
    }
    let last_old = pairs[pairs.len() - 1].0;
    if old[last_old + 1..].iter().any(Option::is_some) {
        return None;
    }
    // A new readable row may only enter after the last matched row. A row
    // inserted between matched rows is not a bottom scroll and must abstain.
    let last_new = pairs[pairs.len() - 1].1;
    let mut paired = vec![false; new.len()];
    for (_, index) in &pairs {
        paired[*index] = true;
    }
    if (first_new..last_new).any(|index| new[index].is_some() && !paired[index]) {
        return None;
    }
    Some((pairs, known))
}

fn fill_previous(rows: &[Option<ItemEvent>], old: &[Option<ItemEvent>]) -> Slots {
    rows.iter()
        .enumerate()
        .map(|(index, row)| row.clone().or_else(|| old.get(index).cloned().flatten()))
        .collect()
}

/// Chat feed: scrolling overlap with retained holes.
///
/// One baseline serves both representations, exactly like Python's `previous`.
/// A flat frame is a slot frame with every row present, so switching between a
/// slot reader and a flat one cannot silently drop an event.
#[derive(Debug, Default)]
pub struct TextFeedSnapshots {
    previous: Option<Slots>,
    pending: Vec<bool>,
}

impl TextFeedSnapshots {
    pub fn new() -> Self {
        Self::default()
    }

    /// Ingest a capture. `slots` is `None` when the reader produced flat rows
    /// without reliable row positions; `empty` means the panel was *visibly*
    /// empty, which may establish an initial baseline.
    pub fn ingest_capture(
        &mut self,
        rows: Vec<ItemEvent>,
        slots: Option<Slots>,
        empty: bool,
    ) -> (Vec<ItemEvent>, bool) {
        if empty && self.previous.is_none() {
            self.previous = Some(Vec::new());
        }
        // Python: `slots is not None or self.previous == []`.
        let use_slots = slots.is_some() || self.previous.as_ref().is_some_and(Vec::is_empty);
        if use_slots {
            let rows = slots.unwrap_or_else(|| rows.into_iter().map(Some).collect());
            self.ingest_slots(rows)
        } else {
            self.ingest_flat(rows)
        }
    }

    /// Legacy flat rows. The first capture only establishes the baseline,
    /// matching `LootSnapshots.ingest`: rows already on screen are not new loot.
    fn ingest_flat(&mut self, rows: Vec<ItemEvent>) -> (Vec<ItemEvent>, bool) {
        if rows.is_empty() {
            return (Vec::new(), false);
        }
        let frame: Slots = rows.iter().cloned().map(Some).collect();
        let Some(old) = self.previous.replace(frame.clone()) else {
            return (Vec::new(), false);
        };
        if old == frame {
            return (Vec::new(), false);
        }
        match shared_overlap(&old, &frame, 1) {
            Some(size) => (rows[size..].to_vec(), false),
            // No safe scrolling overlap: report ambiguity and count nothing.
            // Returning the rows with `ambiguous` would let a caller print them
            // anyway; the conservative contract is no events at all.
            None => (Vec::new(), true),
        }
    }

    pub fn ingest_slots(&mut self, rows: Slots) -> (Vec<ItemEvent>, bool) {
        if !rows.iter().any(Option::is_some) {
            return (Vec::new(), false);
        }
        let Some(old) = self.previous.take() else {
            self.pending = vec![false; rows.len()];
            self.previous = Some(rows);
            return (Vec::new(), false);
        };
        if old.is_empty() {
            self.pending = rows.iter().map(Option::is_none).collect();
            self.previous = Some(rows.clone());
            return (rows.into_iter().flatten().collect(), false);
        }

        let pending = if self.pending.len() == old.len() {
            std::mem::take(&mut self.pending)
        } else {
            vec![false; old.len()]
        };

        let minimum = 3.min(old.len()).min(rows.len());
        let Some((pairs, known)) = align_slots(&old, &rows) else {
            self.pending = vec![false; rows.len()];
            self.previous = Some(fill_previous(&rows, &old));
            return (Vec::new(), true);
        };
        if known < minimum {
            self.pending = vec![false; rows.len()];
            self.previous = Some(fill_previous(&rows, &old));
            return (Vec::new(), true);
        }

        let mut flags = vec![true; rows.len()];
        let mut previous = rows.clone();
        for (old_index, new_index) in &pairs {
            flags[*new_index] = pending.get(*old_index).copied().unwrap_or(false);
            if previous[*new_index].is_none() {
                previous[*new_index] = old.get(*old_index).cloned().flatten();
            }
        }

        let mut fresh = Vec::new();
        for (index, event) in rows.iter().enumerate() {
            if event.is_some() && flags[index] {
                fresh.extend(event.clone());
                flags[index] = false;
            }
        }
        self.previous = Some(previous);
        self.pending = flags;
        (fresh, false)
    }
}

/// Popup stack: a changed panel counts once; a stable panel never counts again.
///
/// Unlike the chat feed, a *visibly empty* popup clears the baseline so the same
/// notification can count again. An unreadable scan never does.
#[derive(Debug)]
pub struct PopupSnapshots {
    previous: Option<Vec<ItemEvent>>,
    record_initial: bool,
    empty_scans: u8,
}

impl PopupSnapshots {
    pub fn new(record_initial: bool) -> Self {
        Self {
            previous: None,
            record_initial,
            empty_scans: 0,
        }
    }

    pub fn ingest(&mut self, rows: &[ItemEvent], empty: bool) -> (Vec<ItemEvent>, bool) {
        if rows.is_empty() {
            if empty {
                // One empty scan can be a loading frame or a failed read. Only
                // two consecutive verified-empty scans clear the baseline.
                self.empty_scans = self.empty_scans.saturating_add(1);
                if self.empty_scans >= 2 {
                    self.previous = Some(Vec::new());
                }
            } else {
                self.empty_scans = 0;
            }
            return (Vec::new(), false);
        }
        self.empty_scans = 0;
        let old = self.previous.replace(rows.to_vec());
        let Some(old) = old else {
            return (
                if self.record_initial {
                    rows.to_vec()
                } else {
                    Vec::new()
                },
                false,
            );
        };
        if old == rows {
            return (Vec::new(), false);
        }
        if let Some(size) = shared_overlap(&old, rows, 1) {
            return (rows[size..].to_vec(), false);
        }
        // A popup can fully replace itself. Compare visible multiplicity so two
        // identical rows remain two events.
        let mut counts: HashMap<&ItemEvent, usize> = HashMap::new();
        for event in &old {
            *counts.entry(event).or_default() += 1;
        }
        let mut fresh = Vec::new();
        for event in rows {
            match counts.get_mut(event) {
                Some(count) if *count > 0 => *count -= 1,
                _ => fresh.push(event.clone()),
            }
        }
        (fresh, false)
    }
}

/// Tier-2 acceptance hold for one row slot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingRow {
    pub key: String,
    pub quantity: u32,
    pub slot: usize,
    pub first_seen_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PendingOutcome {
    /// First sighting: hold it, publish nothing.
    Awaiting,
    /// Corroborated. Publish at the first sighting's timestamp.
    Confirmed(u64),
    /// The slot resolved to a different key or quantity. Never merged.
    Discarded,
    /// The window elapsed. Explicitly unknown; no late write.
    Expired,
}

/// Holds are keyed by slot, so one row cannot confirm another row's identity.
#[derive(Debug)]
pub struct SlotHolds {
    holds: HashMap<usize, PendingRow>,
    window_ms: u64,
}

impl SlotHolds {
    pub fn new(window_ms: u64) -> Self {
        Self {
            holds: HashMap::new(),
            window_ms,
        }
    }

    pub fn observe(
        &mut self,
        key: &str,
        quantity: u32,
        slot: usize,
        now_ms: u64,
    ) -> PendingOutcome {
        match self.holds.remove(&slot) {
            None => {
                self.holds.insert(
                    slot,
                    PendingRow {
                        key: key.to_owned(),
                        quantity,
                        slot,
                        first_seen_ms: now_ms,
                    },
                );
                PendingOutcome::Awaiting
            }
            Some(held) => {
                if now_ms.saturating_sub(held.first_seen_ms) > self.window_ms {
                    PendingOutcome::Expired
                } else if held.key == key && held.quantity == quantity {
                    PendingOutcome::Confirmed(held.first_seen_ms)
                } else {
                    PendingOutcome::Discarded
                }
            }
        }
    }

    pub fn first_seen_ms(&self, slot: usize) -> Option<u64> {
        self.holds.get(&slot).map(|row| row.first_seen_ms)
    }

    /// Drop a hold when the slot resolved normally or the second read failed.
    /// A dropped hold never publishes; the row stays unknown.
    pub fn clear(&mut self, slot: usize) -> bool {
        self.holds.remove(&slot).is_some()
    }

    /// Drop holds for slots that no longer exist in a shorter panel.
    pub fn retain_slots(&mut self, slots: usize) {
        self.holds.retain(|slot, _| *slot < slots);
    }

    pub fn contains(&self, slot: usize) -> bool {
        self.holds.contains_key(&slot)
    }

    pub fn clear_all(&mut self) {
        self.holds.clear();
    }

    pub fn len(&self) -> usize {
        self.holds.len()
    }

    pub fn is_empty(&self) -> bool {
        self.holds.is_empty()
    }
}
