use vision_core::notification_quantity;

#[test]
fn broken_quantities_never_become_one() {
    // Mirrors tests/test_text_feed.py::test_broken_quantity_never_becomes_one
    for raw in ["xT", "x?", "x1B", "x-4"] {
        assert_eq!(notification_quantity(raw), None, "{raw:?}");
    }
}

#[test]
fn complete_counts_are_accepted() {
    for (raw, expected) in [
        ("1", 1),
        ("18", 18),
        ("999999", 999_999),
        ("1000000", 1_000_000),
        ("1,000", 1_000),
        ("12,345", 12_345),
        ("1,000,000", 1_000_000),
    ] {
        assert_eq!(notification_quantity(raw), Some(expected), "{raw:?}");
    }
}

#[test]
fn damaged_or_out_of_range_counts_are_rejected() {
    for raw in [
        "",
        "0",
        "00",
        "01",
        "1,00",
        "1,0000",
        "1,,000",
        "1, 000",
        "12,34",
        "1,234,56",
        "1000001",
        "1234567",
        "9,999,999",
        "12,000,000",
        "1 000",
        "1.0",
    ] {
        assert_eq!(notification_quantity(raw), None, "{raw:?}");
    }
}
