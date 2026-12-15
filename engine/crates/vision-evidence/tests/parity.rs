use vision_core::{EventKind, ItemEvent};
use vision_evidence::{PendingOutcome, PopupSnapshots, SlotHolds, TextFeedSnapshots};

fn event(quantity: u32) -> ItemEvent {
    ItemEvent::new("Tungrad Ruins Fragment", quantity, EventKind::Drop)
}

fn broadcast(quantities: std::ops::Range<u32>) -> Vec<ItemEvent> {
    quantities.map(event).collect()
}

fn slots(events: &[ItemEvent]) -> Vec<Option<ItemEvent>> {
    events.iter().cloned().map(Some).collect()
}

// Mirrors tests/test_text_feed.py::test_retained_holes_do_not_shift_or_recount_loot
#[test]
fn retained_holes_do_not_shift_or_recount_loot() {
    let mut tracker = TextFeedSnapshots::new();
    let initial = broadcast(1..9);
    assert_eq!(tracker.ingest_slots(slots(&initial)), (vec![], false));

    let mut frame = initial[2..]
        .iter()
        .cloned()
        .map(Some)
        .chain([None, Some(event(10))])
        .collect::<Vec<_>>();
    assert_eq!(
        tracker.ingest_slots(frame.clone()),
        (vec![event(10)], false)
    );

    frame[6] = Some(event(9));
    assert_eq!(tracker.ingest_slots(frame.clone()), (vec![event(9)], false));
    assert_eq!(tracker.ingest_slots(frame.clone()), (vec![], false));

    let mut missing = frame.clone();
    missing[2] = None;
    assert_eq!(tracker.ingest_slots(missing), (vec![], false));
    assert_eq!(tracker.ingest_slots(frame), (vec![], false));
}

// A spurious unreadable band before a new row must not make that row count a
// second time when the band disappears. A suffix comparison shifts the row into
// a new slot; content alignment does not.
#[test]
fn an_inserted_hole_before_a_new_row_does_not_recount_it() {
    let mut tracker = TextFeedSnapshots::new();
    assert_eq!(
        tracker.ingest_slots(slots(&broadcast(1..5))),
        (vec![], false)
    );
    let with_hole = vec![
        Some(event(2)),
        Some(event(3)),
        Some(event(4)),
        None,
        Some(event(10)),
    ];
    assert_eq!(
        tracker.ingest_slots(with_hole),
        (vec![event(10)], false),
        "the new row counts once"
    );
    let stable = vec![
        Some(event(2)),
        Some(event(3)),
        Some(event(4)),
        Some(event(10)),
    ];
    assert_eq!(
        tracker.ingest_slots(stable),
        (vec![], false),
        "the counted row does not count again when the hole closes"
    );
}

// A partially overlapping replacement (for example a channel switch) is not a
// scroll. Three common names must not turn the two new top rows into loot.
#[test]
fn a_partial_replacement_is_ambiguous_not_fresh_loot() {
    let mut tracker = TextFeedSnapshots::new();
    assert_eq!(
        tracker.ingest_slots(slots(&broadcast(1..6))),
        (vec![], false)
    );
    let replacement = vec![
        Some(event(20)),
        Some(event(21)),
        Some(event(1)),
        Some(event(2)),
        Some(event(3)),
    ];
    assert_eq!(tracker.ingest_slots(replacement), (vec![], true));
}

// A new row inserted above the bottom is not a scroll, even when every old row
// is still present. Counting it would invent loot from an overlay or tooltip.
#[test]
fn a_middle_insertion_is_ambiguous_not_fresh_loot() {
    let mut tracker = TextFeedSnapshots::new();
    assert_eq!(
        tracker.ingest_slots(slots(&broadcast(1..6))),
        (vec![], false)
    );
    let inserted = vec![
        Some(event(2)),
        Some(event(3)),
        Some(event(20)),
        Some(event(4)),
        Some(event(5)),
    ];
    assert_eq!(tracker.ingest_slots(inserted), (vec![], true));
}

// New rows enter at the bottom. A new row above retained rows is a different
// feed, so it must abstain rather than count the newcomer.
#[test]
fn a_top_insertion_is_ambiguous_not_fresh_loot() {
    let mut tracker = TextFeedSnapshots::new();
    assert_eq!(
        tracker.ingest_slots(slots(&broadcast(1..6))),
        (vec![], false)
    );
    let top = vec![
        Some(event(20)),
        Some(event(1)),
        Some(event(2)),
        Some(event(3)),
        Some(event(4)),
    ];
    assert_eq!(tracker.ingest_slots(top), (vec![], true));
}

// Mirrors tests/test_text_feed.py::test_no_overlap_is_reported_without_fabricating_loot
#[test]
fn no_overlap_is_reported_without_fabricating_loot() {
    let mut tracker = TextFeedSnapshots::new();
    assert_eq!(
        tracker.ingest_slots(slots(&broadcast(1..9))),
        (vec![], false)
    );
    assert_eq!(
        tracker.ingest_slots(slots(&broadcast(10..18))),
        (vec![], true)
    );
    assert_eq!(tracker.ingest_slots(vec![None; 8]), (vec![], false));
}

// A flat feed with no safe overlap must return no events, even when the caller
// would otherwise have every current row in hand. Ambiguity is not loot.
#[test]
fn flat_no_overlap_returns_nothing() {
    let mut tracker = TextFeedSnapshots::new();
    assert_eq!(
        tracker.ingest_capture(vec![event(1), event(2)], None, false),
        (vec![], false)
    );
    assert_eq!(
        tracker.ingest_capture(vec![event(10), event(11)], None, false),
        (vec![], true)
    );
}

// Mirrors tests/test_text_feed.py::test_confirmed_empty_baseline_records_first_drop_once
#[test]
fn confirmed_empty_baseline_records_first_drop_once() {
    let mut tracker = TextFeedSnapshots::new();
    assert_eq!(
        tracker.ingest_capture(vec![], Some(vec![]), true),
        (vec![], false)
    );
    assert_eq!(
        tracker.ingest_capture(vec![event(10)], None, false),
        (vec![event(10)], false)
    );
    assert_eq!(
        tracker.ingest_capture(vec![event(10)], None, false),
        (vec![], false)
    );
}

// Flat append: the first capture is a baseline; new rows only count once.
#[test]
fn flat_append_yields_only_the_new_rows() {
    let mut tracker = TextFeedSnapshots::new();
    assert_eq!(
        tracker.ingest_capture(vec![event(1)], None, false),
        (vec![], false)
    );
    assert_eq!(
        tracker.ingest_capture(vec![event(1)], None, false),
        (vec![], false)
    );
    assert_eq!(
        tracker.ingest_capture(vec![event(1), event(2)], None, false),
        (vec![event(2)], false)
    );
}

// Mirrors tests/test_text_feed.py::test_identical_rows_are_conservative
#[test]
fn identical_rows_are_conservative() {
    let mut tracker = TextFeedSnapshots::new();
    let rows = vec![Some(event(7)); 8];
    assert_eq!(tracker.ingest_slots(rows.clone()), (vec![], false));
    assert_eq!(tracker.ingest_slots(rows), (vec![], false));
}

// Chat semantics: a visible empty capture may seed a baseline, but it never
// clears an existing one. An unreadable scan certainly cannot.
#[test]
fn chat_empty_capture_does_not_clear_an_existing_baseline() {
    let mut tracker = TextFeedSnapshots::new();
    // The first flat capture is a baseline, not loot already on screen.
    assert_eq!(
        tracker.ingest_capture(vec![event(10)], None, false),
        (vec![], false)
    );
    assert_eq!(tracker.ingest_capture(vec![], None, true), (vec![], false));
    assert_eq!(
        tracker.ingest_capture(vec![event(10)], None, false),
        (vec![], false),
        "the same chat row must not count twice"
    );
}

// One baseline serves both representations: a flat scan after a slot scan is
// compared, not thrown away, exactly like Python's `previous`.
#[test]
fn flat_scan_after_slots_matches_the_same_baseline() {
    let mut tracker = TextFeedSnapshots::new();
    assert_eq!(
        tracker.ingest_slots(slots(&broadcast(1..9))),
        (vec![], false)
    );
    assert_eq!(
        tracker.ingest_capture(broadcast(1..9), None, false),
        (vec![], false)
    );
    let mut scrolled = broadcast(1..9);
    scrolled.remove(0);
    scrolled.push(event(99));
    assert_eq!(
        tracker.ingest_capture(scrolled, None, false),
        (vec![event(99)], false)
    );
}

// Mirrors tests/test_popup_recovery.py::test_two_identical_physical_rows_remain_two_drops
#[test]
fn popup_identical_rows_stay_two_events() {
    let mut tracker = PopupSnapshots::new(true);
    let rows = vec![event(4), event(4)];
    assert_eq!(tracker.ingest(&rows, false).0, rows);
    assert_eq!(tracker.ingest(&rows, false).0, Vec::<ItemEvent>::new());

    let mut three = rows.clone();
    three.push(event(4));
    assert_eq!(tracker.ingest(&three, false).0, vec![event(4)]);
}

#[test]
fn popup_replacement_counts_each_visible_row_once() {
    let mut tracker = PopupSnapshots::new(false);
    assert_eq!(
        tracker.ingest(&[event(1), event(2)], false).0,
        Vec::<ItemEvent>::new()
    );
    assert_eq!(
        tracker.ingest(&[event(3), event(4)], false).0,
        vec![event(3), event(4)]
    );
}

#[test]
fn unreadable_popup_scan_keeps_the_baseline() {
    let mut tracker = PopupSnapshots::new(false);
    tracker.ingest(&[event(1)], false);
    assert_eq!(tracker.ingest(&[], false).0, Vec::<ItemEvent>::new());
    assert_eq!(
        tracker.ingest(&[event(1)], false).0,
        Vec::<ItemEvent>::new()
    );
    // One empty scan can be a loading frame; the baseline survives.
    assert_eq!(tracker.ingest(&[], true).0, Vec::<ItemEvent>::new());
    assert_eq!(
        tracker.ingest(&[event(1)], false).0,
        Vec::<ItemEvent>::new()
    );
    // Two consecutive visibly empty scans are the reset.
    assert_eq!(tracker.ingest(&[], true).0, Vec::<ItemEvent>::new());
    assert_eq!(tracker.ingest(&[], true).0, Vec::<ItemEvent>::new());
    assert_eq!(tracker.ingest(&[event(1)], false).0, vec![event(1)]);
}

#[test]
fn one_visible_empty_scan_does_not_clear_a_popup_baseline() {
    let mut tracker = PopupSnapshots::new(false);
    tracker.ingest(&[event(1)], false);
    assert_eq!(tracker.ingest(&[], true).0, Vec::<ItemEvent>::new());
    assert_eq!(
        tracker.ingest(&[event(1)], false).0,
        Vec::<ItemEvent>::new()
    );
}

#[test]
fn repeated_visible_empty_scans_do_not_invent_events() {
    let mut tracker = PopupSnapshots::new(false);
    tracker.ingest(&[event(1)], false);
    assert_eq!(tracker.ingest(&[], true).0, Vec::<ItemEvent>::new());
    assert_eq!(tracker.ingest(&[], true).0, Vec::<ItemEvent>::new());
    assert_eq!(tracker.ingest(&[event(1)], false).0, vec![event(1)]);
}

#[test]
fn slot_holds_keep_the_first_timestamp_and_confirm_once() {
    let mut holds = SlotHolds::new(400);
    assert_eq!(
        holds.observe("Black Stone", 1, 3, 1_000),
        PendingOutcome::Awaiting
    );
    assert_eq!(holds.first_seen_ms(3), Some(1_000));
    assert_eq!(
        holds.observe("Black Stone", 1, 3, 1_250),
        PendingOutcome::Confirmed(1_000)
    );
    assert_eq!(holds.first_seen_ms(3), None);
    assert_eq!(holds.len(), 0);
}

#[test]
fn a_failed_or_resolved_slot_can_drop_its_hold() {
    let mut holds = SlotHolds::new(400);
    assert_eq!(
        holds.observe("Black Stone", 1, 2, 0),
        PendingOutcome::Awaiting
    );
    assert!(holds.contains(2));
    assert!(holds.clear(2));
    assert!(!holds.contains(2));
    assert!(!holds.clear(2));
    holds.observe("Black Stone", 1, 0, 0);
    holds.observe("Cron Stone", 2, 3, 0);
    holds.retain_slots(2);
    assert!(holds.contains(0));
    assert!(!holds.contains(3));
    holds.clear_all();
    assert!(holds.is_empty());
}

#[test]
fn slot_holds_are_independent_per_slot() {
    let mut holds = SlotHolds::new(400);
    assert_eq!(
        holds.observe("Black Stone", 1, 0, 0),
        PendingOutcome::Awaiting
    );
    assert_eq!(
        holds.observe("Cron Stone", 2, 1, 10),
        PendingOutcome::Awaiting
    );
    assert_eq!(
        holds.observe("Black Stone", 1, 0, 100),
        PendingOutcome::Confirmed(0)
    );
    assert_eq!(holds.first_seen_ms(1), Some(10), "slot 1 must be untouched");
    assert_eq!(
        holds.observe("Cron Stone", 2, 1, 200),
        PendingOutcome::Confirmed(10)
    );
}

#[test]
fn slot_holds_discard_a_changed_key_or_quantity() {
    let mut holds = SlotHolds::new(400);
    holds.observe("Black Stone", 1, 3, 0);
    assert_eq!(
        holds.observe("Cron Stone", 1, 3, 100),
        PendingOutcome::Discarded
    );

    holds.observe("Black Stone", 1, 3, 200);
    assert_eq!(
        holds.observe("Black Stone", 2, 3, 300),
        PendingOutcome::Discarded
    );
}

#[test]
fn slot_holds_expire_instead_of_publishing_late() {
    let mut holds = SlotHolds::new(400);
    holds.observe("Black Stone", 1, 3, 0);
    assert_eq!(
        holds.observe("Black Stone", 1, 3, 401),
        PendingOutcome::Expired
    );
    assert_eq!(holds.first_seen_ms(3), None);
    assert_eq!(
        holds.observe("Black Stone", 1, 3, 402),
        PendingOutcome::Awaiting
    );
    assert_eq!(holds.first_seen_ms(3), Some(402));
}
