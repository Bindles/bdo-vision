//! Receipt text into item events.
//!
//! Ported from `desktop/item_events.py` (`joined_messages` and `parse_events`).
//! OCR does not guarantee the space after `x` (`x5` is observed) and may render
//! the separator as `×`. Everything doubtful is skipped: a bad parse must never
//! become loot.

use regex::Regex;
use std::sync::OnceLock;
use vision_catalog::normalize_display;
use vision_core::{EventKind, ItemEvent, notification_quantity};

macro_rules! pattern {
    ($pattern:expr) => {{
        static CELL: OnceLock<Regex> = OnceLock::new();
        CELL.get_or_init(|| Regex::new($pattern).expect("static pattern"))
    }};
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ParseOptions {
    pub crafting: bool,
    pub rare_feed: bool,
    /// The Item Drop Log omits the receipt sentence and prints `Item xN`.
    pub bare_items: bool,
}

/// True when the text is only a quantity continuation (`x 2`, `×3.`).
/// A reader that splits one notification across two bands uses this to join it.
pub fn is_quantity_line(text: &str) -> bool {
    quantity_line().is_match(collapse(text).trim())
}

/// Read full receipt lines. A line is accepted only when it names a receipt
/// verb, a receipt tag, or a bare `Item xN` form when allowed.
pub fn parse_events(text: &str, options: ParseOptions) -> Vec<ItemEvent> {
    let mut events = Vec::new();
    for raw in joined_messages(text) {
        let mut line = collapse(&raw.replace('×', "x").replace(['’', '‘'], "'"));
        line = leading_noise().replace(&line, "$1").into_owned();
        line = stroke_one().replace_all(&line, "$1 1$2").into_owned();
        if options.bare_items {
            line = spaced_bare().replace_all(&line, "$1 x$2").into_owned();
            line = line
                .trim_start_matches(['—', '–', ':', '|', ' ', '\t'])
                .to_owned();
        }

        let stamp = match timestamp().captures(&line) {
            Some(found) => {
                let stamp = found[1].to_owned();
                line = line[found.get(0).unwrap().end()..].to_owned();
                Some(stamp)
            }
            None => None,
        };

        let mut kind = EventKind::Drop;
        let mut tagged = false;
        if let Some(found) = crafting_success().captures(&line) {
            kind = EventKind::Crafted;
            tagged = true;
            line = line[found.get(0).unwrap().end()..].to_owned();
        } else if let Some(tag) = tag().captures(&line) {
            let label = tag[1].to_ascii_lowercase();
            line = line[tag.get(0).unwrap().end()..]
                .trim_start_matches([' ', '’', '‘', '"', '™', ':'])
                .to_owned();
            tagged = matches!(
                label.as_str(),
                "rare item drop" | "item drop" | "crafting" | "production"
            );
            if label == "rare item drop" {
                kind = EventKind::RareDrop;
            } else if matches!(label.as_str(), "crafting" | "production") {
                kind = EventKind::Crafted;
            }
        }

        if let Some(found) = verb().captures(&line) {
            let text = found.get(0).unwrap().as_str().to_ascii_lowercase();
            if text.contains("produc") || text.contains("craft") || text.contains("creat") {
                kind = EventKind::Crafted;
            }
            line = line[found.get(0).unwrap().end()..].to_owned();
        } else if !tagged && !(options.bare_items && bare_suffix().is_match(&line)) {
            continue;
        }
        if line.trim().is_empty() {
            continue;
        }

        line = line.trim_end_matches(['.', '!', ' ']).to_owned();
        line = stroke_one().replace_all(&line, "$1 1$2").into_owned();
        let bracket = line
            .find('[')
            .filter(|&bracket| line[..bracket].trim().chars().count() <= 3);
        if let Some(bracket) = bracket {
            line = line[bracket..].to_owned();
        }

        let mut explicit = false;
        let mut quantity = 1;
        if let Some(before) = before_quantity().captures(&line) {
            explicit = true;
            match notification_quantity(&before[1]) {
                Some(value) => quantity = value,
                None => continue,
            }
            line = before[2].to_owned();
        } else if let Some(after) = after_quantity().captures(&line) {
            explicit = true;
            let found = after.get(0).unwrap();
            let mut cut = found.start();
            if line[cut..].starts_with(']') {
                cut += 1;
            }
            let raw = after.name("quantity").unwrap().as_str();
            let raw = raw
                .trim_start_matches(['x', 'X'])
                .trim_matches(['(', ')', '[', ']'])
                .trim();
            match notification_quantity(raw) {
                Some(value) => quantity = value,
                None => continue,
            }
            line.truncate(cut);
        } else if dangling_quantity().is_match(&line) {
            continue;
        }

        if line.starts_with('[') && line.contains(']') {
            let end = line.rfind(']').unwrap();
            if line[end + 1..]
                .trim_matches([' ', '.', '!', ',', ':', ';', '—', '–', '-'])
                .is_empty()
            {
                line.truncate(end + 1);
            }
        }
        if line.starts_with('[') && line.ends_with(']') && line.len() >= 2 {
            line = line[1..line.len() - 1].trim().to_owned();
        }
        line = canonical_item(&line);
        if line.is_empty()
            || line.chars().count() > 100
            || !line.chars().any(char::is_alphabetic)
            || line.eq_ignore_ascii_case("x1")
            || line.matches('[').count() != line.matches(']').count()
        {
            continue;
        }
        if dangerous_outside().is_match(&outside_brackets(&line)) {
            continue;
        }
        if kind == EventKind::Drop {
            kind = if options.rare_feed {
                EventKind::RareDrop
            } else if options.crafting {
                EventKind::Crafted
            } else {
                EventKind::Drop
            };
        }
        events.push(ItemEvent {
            item: line,
            quantity,
            kind,
            stamp,
            quantity_explicit: explicit,
        });
    }
    events
}

fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn canonical_item(name: &str) -> String {
    normalize_display(name.trim_end_matches([' ', '.', '!', ',', ':', ';', '—', '–', '-']))
}

fn outside_brackets(line: &str) -> String {
    let mut depth = 0usize;
    let mut outside = String::new();
    for ch in line.chars() {
        match ch {
            '[' => depth += 1,
            ']' if depth > 0 => depth -= 1,
            _ if depth == 0 => outside.push(ch),
            _ => {}
        }
    }
    outside
}

/// One receipt may be split over two OCR rows. A quantity-only row continues
/// the previous message; an unclosed bracket may too.
fn joined_messages(text: &str) -> Vec<String> {
    let mut output = Vec::new();
    let mut current: Option<String> = None;
    for raw in text.lines() {
        let mut line = collapse(&raw.replace('\u{FFFD}', " "));
        if line.is_empty() || system_only().is_match(&line) {
            continue;
        }
        line = system_badge().replace(&line, "").into_owned();
        if receipt_start().is_match(&line) {
            if let Some(previous) = current.take() {
                output.push(previous);
            }
            current = Some(line);
        } else if let Some(previous) = current.as_mut() {
            let wraps = quantity_line().is_match(&line)
                || (previous.matches('[').count() > previous.matches(']').count()
                    && previous.chars().count() < 180);
            if wraps {
                previous.push(' ');
                previous.push_str(&line);
            }
        } else {
            output.push(line);
        }
    }
    if let Some(current) = current {
        output.push(current);
    }
    output
}

fn system_only() -> &'static Regex {
    pattern!(r"(?i)^\[?system\]?\W*$")
}
fn system_badge() -> &'static Regex {
    pattern!(r"(?i)^\W{0,5}system\W{0,6}")
}
fn receipt_start() -> &'static Regex {
    pattern!(
        r"(?i)you\s*(?:have\s*)?(?:successfully\s*)?(?:obtained|received|acquired|produced|crafted|created)|^(?:(?:successfully\s+)?(?:obtained|received|produced|crafted)\b|(?:crafting|production)\s+(?:succeeded|complete)\b|\[?(?:rare item drop|item drop|crafting|production)\]?)"
    )
}
fn quantity_line() -> &'static Regex {
    pattern!(r"(?i)^[x×]\s*\d[\d,]*\s*[.!]?\s*$")
}
fn leading_noise() -> &'static Regex {
    pattern!(r"(?i)^\W{1,3}(you\s*(?:have|obtained|received))")
}
fn stroke_one() -> &'static Regex {
    pattern!(r"([xX])\s*[|Il]([.!:\s]*)$")
}
fn spaced_bare() -> &'static Regex {
    pattern!(r"([A-Za-z\]])[xX](\s*\d)")
}
fn timestamp() -> &'static Regex {
    pattern!(r"^\[?(\d{1,2}:\d{2}(?::\d{2})?)\]?\s*")
}
fn tag() -> &'static Regex {
    pattern!(
        r"(?i)^\[?(Rare Item Drop|Item Drop|Private Item|Personal Item|System|Crafting|Production)\]?\s*:?\s*"
    )
}
fn crafting_success() -> &'static Regex {
    pattern!(r"(?i)^(?:crafting|production)\s+(?:succeeded|complete)\s*:?\s*")
}
fn verb() -> &'static Regex {
    pattern!(
        r"(?i)^(?:you\s*(?:have\s*)?(?:successfully\s+)?(obtained|received|acquired|produced|crafted|created)|(?:successfully\s+)?(obtained|received|produced|crafted))\s*:?\s*"
    )
}
fn bare_suffix() -> &'static Regex {
    pattern!(r"\s[xX]\s*[\d,]+\b")
}
fn before_quantity() -> &'static Regex {
    pattern!(r"^\[([\d,]+)\]\s+(.+)$")
}
fn after_quantity() -> &'static Regex {
    pattern!(r"(?:^|(?P<boundary>[\s\]]))(?P<quantity>[xX]\s*[\d,]+|\([\d,]+\)|\[[\d,]+\])\s*$")
}
fn dangling_quantity() -> &'static Regex {
    pattern!(r"(?:\]|\s)[xX]\s*\S*|\([-,\d]+\)$")
}
fn dangerous_outside() -> &'static Regex {
    pattern!(r"\b(?:has obtained|says|selling|failed|failure)\b")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bare() -> ParseOptions {
        ParseOptions {
            bare_items: true,
            ..Default::default()
        }
    }

    #[test]
    fn bare_rows_survive_ocr_separators() {
        for (line, quantity) in [
            ("Cron Stone x5", 5),
            ("Cron Stone x 5", 5),
            ("Milk ×3", 3),
            ("Milk × 3", 3),
            ("Milk x5.", 5),
            ("Milk x 10!", 10),
        ] {
            let events = parse_events(line, bare());
            assert_eq!(events.len(), 1, "{line}");
            assert_eq!(events[0].quantity, quantity, "{line}");
            assert!(events[0].quantity_explicit, "{line}");
        }
        assert_eq!(parse_events("Box x x 2", bare())[0].item, "Box x");
    }

    #[test]
    fn damaged_bare_quantities_are_refused() {
        for line in [
            "Milk x", "Milk x0", "Milk x01", "Milk x1B", "Milk x?", "Milk x-4", "x 5",
        ] {
            assert!(parse_events(line, bare()).is_empty(), "{line:?}");
        }
    }

    #[test]
    fn chat_requires_a_receipt_sentence() {
        assert!(parse_events("WTS [Black Stone] x 5", ParseOptions::default()).is_empty());
        assert!(parse_events("WTS [Black Stone] x 5", bare()).len() == 1);
    }

    #[test]
    fn reads_a_full_chat_receipt() {
        let events = parse_events(
            "You have obtained [Black Stone] x 10",
            ParseOptions::default(),
        );
        assert_eq!(events.len(), 1);
        assert_eq!(
            (events[0].item.as_str(), events[0].quantity),
            ("Black Stone", 10)
        );
        assert!(events[0].quantity_explicit);
        assert_eq!(events[0].kind, EventKind::Drop);
    }

    #[test]
    fn reads_a_receipt_without_brackets() {
        let events = parse_events("You have obtained Black Stone x10", ParseOptions::default());
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].item, "Black Stone");
        assert_eq!(events[0].quantity, 10);
    }

    #[test]
    fn reads_a_system_badge_and_timestamp() {
        let events = parse_events(
            "System: [12:34] You have obtained [Cron Stone] x 5.",
            ParseOptions::default(),
        );
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].stamp.as_deref(), Some("12:34"));
        assert_eq!(events[0].item, "Cron Stone");
    }

    #[test]
    fn a_single_drop_is_one_and_not_explicit() {
        let events = parse_events("You have obtained [Milk]", ParseOptions::default());
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].quantity, 1);
        assert!(!events[0].quantity_explicit);
    }

    #[test]
    fn reads_parenthesised_and_bracketed_counts() {
        for line in [
            "You have obtained [Milk] (2)",
            "You have obtained [Milk] [2]",
        ] {
            let events = parse_events(line, ParseOptions::default());
            assert_eq!(events.len(), 1, "{line}");
            assert_eq!(events[0].quantity, 2, "{line}");
        }
    }

    #[test]
    fn reads_a_bare_item_log_row() {
        let events = parse_events("Sharp Black Crystal Shard x 3", bare());
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].item, "Sharp Black Crystal Shard");
        assert_eq!(events[0].quantity, 3);
        assert!(parse_events("Sharp Black Crystal Shard x 3", ParseOptions::default()).is_empty());
    }

    #[test]
    fn a_quantity_wrap_continues_the_previous_line() {
        let events = parse_events("You have obtained [Milk]\nx 2", ParseOptions::default());
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].quantity, 2);
        assert_eq!(events[0].item, "Milk");
    }

    #[test]
    fn crafting_and_rare_tags_set_the_kind() {
        let crafted = parse_events(
            "You have successfully crafted [Aloe Cookie] x 3",
            ParseOptions::default(),
        );
        assert_eq!(crafted[0].kind, EventKind::Crafted);
        let rare = parse_events(
            "Rare Item Drop: [Tungrad Ruins Fragment] x 1",
            ParseOptions::default(),
        );
        assert_eq!(rare[0].kind, EventKind::RareDrop);
        let production = parse_events(
            "Production succeeded: [Ash Sap] x 2",
            ParseOptions::default(),
        );
        assert_eq!(production[0].kind, EventKind::Crafted);
    }

    #[test]
    fn a_rare_feed_promotes_untagged_receipts() {
        let events = parse_events(
            "You have obtained [Milk] x 1",
            ParseOptions {
                rare_feed: true,
                ..Default::default()
            },
        );
        assert_eq!(events[0].kind, EventKind::RareDrop);
    }

    #[test]
    fn another_player_cannot_become_our_loot() {
        for line in [
            "Blue Whale has obtained [Black Stone] x 2",
            "Player says: selling [Black Stone] x 2",
            "Enhancement failed [Black Stone] x 2",
        ] {
            assert!(parse_events(line, bare()).is_empty(), "{line}");
        }
    }

    #[test]
    fn damaged_counts_never_become_loot() {
        for line in [
            "You have obtained [Milk] x",
            "You have obtained [Milk] x0",
            "You have obtained [Milk] x01",
            "You have obtained [Milk] x1B",
            "You have obtained [Milk] x?",
        ] {
            assert!(
                parse_events(line, ParseOptions::default()).is_empty(),
                "{line}"
            );
        }
    }

    #[test]
    fn one_line_with_two_receipts_is_two_events() {
        let events = parse_events(
            "You have obtained [Milk] x 1\nYou have obtained [Cron Stone] x 2",
            ParseOptions::default(),
        );
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].item, "Milk");
        assert_eq!(events[1].item, "Cron Stone");
    }

    #[test]
    fn a_stroke_for_one_is_read_as_one() {
        let events = parse_events("You have obtained [Milk] x |", ParseOptions::default());
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].quantity, 1);
    }
}
