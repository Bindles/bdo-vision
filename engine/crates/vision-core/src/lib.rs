//! Pure loot-event rules. No Windows, image, or OCR dependency.
//!
//! Ported from `desktop/item_events.py`. Item identity lives in
//! `vision-catalog`; the full text parser (`parse_events`) is not ported yet.

use std::hash::{Hash, Hasher};

/// The largest quantity a notification may carry. A count outside this range is
/// rejected rather than truncated.
pub const MAX_QUANTITY: u32 = 1_000_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum EventKind {
    #[default]
    Drop,
    RareDrop,
    Crafted,
}

/// One observed personal receipt.
///
/// Equality and hashing deliberately ignore [`ItemEvent::quantity_explicit`],
/// matching the Python dataclass's `compare=False`: two sightings of the same
/// item and count are the same event whether or not `xN` was legible.
#[derive(Clone, Debug, Default)]
pub struct ItemEvent {
    pub item: String,
    pub quantity: u32,
    pub kind: EventKind,
    pub stamp: Option<String>,
    pub quantity_explicit: bool,
}

impl ItemEvent {
    pub fn new(item: impl Into<String>, quantity: u32, kind: EventKind) -> Self {
        Self {
            item: item.into(),
            quantity,
            kind,
            stamp: None,
            quantity_explicit: true,
        }
    }
}

impl PartialEq for ItemEvent {
    fn eq(&self, other: &Self) -> bool {
        self.item == other.item
            && self.quantity == other.quantity
            && self.kind == other.kind
            && self.stamp == other.stamp
    }
}

impl Eq for ItemEvent {}

impl Hash for ItemEvent {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.item.hash(state);
        self.quantity.hash(state);
        self.kind.hash(state);
        self.stamp.hash(state);
    }
}

/// Parse a complete English integer count. Never repairs or truncates.
///
/// Accepts `18`, `1,000`, `1,000,000`; rejects `0`, `01`, `1,00`, `x1B`, `x?`,
/// anything longer than nine characters, and anything above [`MAX_QUANTITY`].
pub fn notification_quantity(raw: &str) -> Option<u32> {
    if raw.is_empty() || raw.len() > 9 {
        return None;
    }
    // The Python grammar is `[1-9]\d{0,6}`: a leading zero is a damaged read,
    // never a smaller valid number.
    if raw.as_bytes()[0] == b'0' {
        return None;
    }
    let mut digits = 0usize;
    let mut group = 0usize;
    let mut groups = 0usize;
    let mut value: u64 = 0;
    for byte in raw.bytes() {
        if byte == b',' {
            if group == 0 || (groups == 0 && group > 3) || (groups > 0 && group != 3) {
                return None;
            }
            groups += 1;
            group = 0;
            continue;
        }
        if !byte.is_ascii_digit() {
            return None;
        }
        group += 1;
        digits += 1;
        if digits > 7 {
            return None;
        }
        value = value * 10 + u64::from(byte - b'0');
        if value > u64::from(MAX_QUANTITY) {
            return None;
        }
    }
    if group == 0 || (groups > 0 && group != 3) {
        return None;
    }
    u32::try_from(value).ok().filter(|count| *count > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_flag_is_not_identity() {
        let mut implicit = ItemEvent::new("Milk", 1, EventKind::Drop);
        implicit.quantity_explicit = false;
        let explicit = ItemEvent::new("Milk", 1, EventKind::Drop);
        assert_eq!(implicit, explicit);
    }
}
