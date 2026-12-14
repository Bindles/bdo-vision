use std::collections::BTreeSet;

/// The two tool families the reader understands. A generic fraction, HP bar or
/// weight counter is not a tool reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ToolFamily {
    Alchemy,
    Cooking,
}

impl ToolFamily {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Alchemy => "Alchemy Tool",
            Self::Cooking => "Cooking Utensil",
        }
    }
}

/// One complete, in-range counter found on a tool label.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ToolCandidate {
    pub family: ToolFamily,
    /// Normalised title text before the counter. It separates two tools of the
    /// same family and capacity, which would otherwise share a session.
    pub label: String,
    pub current: i64,
    pub maximum: i64,
    /// Bounded OCR evidence. It is diagnostic only and never parsed back into a
    /// number.
    pub evidence: String,
}

/// What one captured frame showed. `labelled_lines` counts lines that contain
/// a tool title even when their counter could not be verified; that distinction
/// drives the explicit `unreadable` state instead of a claim that no tool exists.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FrameObservation {
    pub candidates: Vec<ToolCandidate>,
    pub labelled_lines: usize,
    pub unreadable_labels: usize,
    /// The scan hit its bounded line limit, so it is not evidence either way.
    pub truncated: bool,
}

impl FrameObservation {
    pub fn from_text(text: &str) -> Self {
        Self::from_lines([text.to_owned()])
    }

    /// Build an observation from recognised OCR lines, in frame order.
    ///
    /// Exact duplicate counters (for example the same label found in two
    /// overlapping crops) collapse to one candidate. Distinct counters remain
    /// distinct so the verifier can refuse an ambiguous scene.
    pub fn from_lines(lines: impl IntoIterator<Item = String>) -> Self {
        Self::from_lines_with(lines, false)
    }

    pub fn from_lines_with(lines: impl IntoIterator<Item = String>, truncated: bool) -> Self {
        let mut observation = Self {
            truncated,
            ..Self::default()
        };
        let mut seen: BTreeSet<(ToolFamily, String, i64, i64)> = BTreeSet::new();
        for text in lines {
            let families = families_in(&text);
            if families.is_empty() {
                continue;
            }
            observation.labelled_lines += 1;
            // Two labels joined by OCR cannot safely choose one family or
            // title. Treat the line as damaged rather than selecting the first.
            if families.len() > 1 {
                observation.unreadable_labels += 1;
                continue;
            }
            let family = families[0];
            let counters = scan_counters(&text);
            // One damaged counter is enough to distrust the whole label, even
            // when another pair on the same OCR line happened to read cleanly.
            // Publishing the clean neighbour could pair two different tools.
            if counters.suspicious || counters.pairs.is_empty() {
                observation.unreadable_labels += 1;
                continue;
            }
            let label = label_in(&text);
            for (current, maximum) in counters.pairs {
                if seen.insert((family, label.clone(), current, maximum)) {
                    observation.candidates.push(ToolCandidate {
                        family,
                        label: label.clone(),
                        current,
                        maximum,
                        evidence: text.chars().take(160).collect(),
                    });
                }
            }
        }
        observation
    }

    pub fn with_truncated(mut self, truncated: bool) -> Self {
        self.truncated |= truncated;
        self
    }
}

fn families_in(text: &str) -> Vec<ToolFamily> {
    let words: Vec<String> = text
        .split(|character: char| !character.is_alphabetic())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect();
    let mut families = Vec::new();
    // The title has to be whole words. A recognised prefix is allowed before
    // it, but "NotAlchemyTool" or "Alchemy Toolkit" is not a tool title.
    for pair in words.windows(2) {
        if pair[0] == "alchemy" && pair[1] == "tool" {
            families.push(ToolFamily::Alchemy);
        } else if pair[0] == "cooking" && pair[1] == "utensil" {
            families.push(ToolFamily::Cooking);
        }
    }
    // OCR occasionally drops the space in an otherwise exact base title. Scan
    // every token, not only lines with no spaced title, so a joined
    // "Alchemy Tool CookingUtensil" is still two titles and gets rejected.
    for word in &words {
        if word == "alchemytool" {
            families.push(ToolFamily::Alchemy);
        } else if word == "cookingutensil" {
            families.push(ToolFamily::Cooking);
        }
    }
    families
}

#[derive(Debug, Default)]
struct CounterScan {
    pairs: Vec<(i64, i64)>,
    /// A counter-like token was damaged, out of range or malformed. The caller
    /// must not publish any other pair from the same line.
    suspicious: bool,
}

/// Complete `current / maximum` pairs in a line.
///
/// The grammar is intentionally literal: grouped thousands with exactly three
/// digits per group or an ungrouped integer, an ASCII slash or pipe, and no
/// leading zeros or trailing damage. A damaged separator or digit is never
/// repaired from expectation. `maximum` must be plausible for a tool
/// (100..=100_000) and `current` must not exceed it.
pub fn parse_counters(text: &str) -> Vec<(i64, i64)> {
    let scan = scan_counters(text);
    if scan.suspicious {
        Vec::new()
    } else {
        scan.pairs
    }
}

fn scan_counters(text: &str) -> CounterScan {
    let characters: Vec<char> = text.chars().collect();
    let mut scan = CounterScan::default();
    let mut index = 0usize;
    while index < characters.len() {
        if !characters[index].is_ascii_digit() {
            index += 1;
            continue;
        }
        if index > 0 && is_number_continuation(characters[index - 1]) {
            index += 1;
            continue;
        }
        let Some((current, after_current)) = number_at(&characters, index) else {
            index += 1;
            continue;
        };
        let mut separator = after_current;
        while separator < characters.len() && characters[separator].is_whitespace() {
            separator += 1;
        }
        if separator >= characters.len()
            || (characters[separator] != '/' && characters[separator] != '|')
        {
            index = after_current;
            continue;
        }
        let mut maximum_at = separator + 1;
        while maximum_at < characters.len() && characters[maximum_at].is_whitespace() {
            maximum_at += 1;
        }
        let Some((maximum, after_maximum)) = number_at(&characters, maximum_at) else {
            scan.suspicious = true;
            index = separator + 1;
            continue;
        };
        if after_maximum < characters.len() && is_number_continuation(characters[after_maximum]) {
            scan.suspicious = true;
            index = after_maximum;
            continue;
        }
        if current <= maximum && (100..=100_000).contains(&maximum) {
            scan.pairs.push((current, maximum));
        } else {
            scan.suspicious = true;
        }
        index = after_maximum;
    }
    // A slash with a digit beside it is counter-like even when the numbers on
    // either side were malformed. There must be exactly one clean pair for each
    // such separator; otherwise the label is unreadable.
    if counter_like_separators(&characters) != scan.pairs.len() {
        scan.suspicious = true;
    }
    scan
}

fn is_number_continuation(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == ',' || character == '?'
}

/// Count slashes/pipes with a digit immediately before them. A decorative
/// leading pipe (`| 2491/3000`) has no digit on its left and is ignored; a
/// trailing separator after a parsed number is counted as damage. A slash with
/// digits only on its right is never a counter separator.
fn counter_like_separators(characters: &[char]) -> usize {
    let mut count = 0usize;
    for (index, character) in characters.iter().enumerate() {
        if *character != '/' && *character != '|' {
            continue;
        }
        let left = characters[..index]
            .iter()
            .rev()
            .find(|character| !character.is_whitespace());
        if left.is_some_and(|character| character.is_ascii_digit()) {
            count += 1;
        }
    }
    count
}

/// Parse one decimal integer with strict thousands groups.
fn number_at(characters: &[char], start: usize) -> Option<(i64, usize)> {
    if start >= characters.len() || !characters[start].is_ascii_digit() {
        return None;
    }
    let mut end = start;
    while end < characters.len() && (characters[end].is_ascii_digit() || characters[end] == ',') {
        end += 1;
    }
    let token: String = characters[start..end].iter().collect();
    parse_number_token(&token).map(|value| (value, end))
}

fn parse_number_token(token: &str) -> Option<i64> {
    let groups: Vec<&str> = token.split(',').collect();
    if groups.len() > 1 {
        if groups.len() > 3
            || groups[0].is_empty()
            || groups[0].len() > 3
            || groups[0] == "0"
            || (groups[0].len() > 1 && groups[0].starts_with('0'))
            || groups[1..].iter().any(|group| group.len() != 3)
        {
            return None;
        }
    } else if token.len() > 6 || (token.len() > 1 && token.starts_with('0')) {
        return None;
    }
    let digits: String = groups.concat();
    if digits.is_empty() || digits.len() > 9 {
        return None;
    }
    digits.parse::<i64>().ok()
}

fn label_in(text: &str) -> String {
    let prefix = text
        .split(|character: char| character.is_ascii_digit())
        .next()
        .unwrap_or_default();
    prefix
        .chars()
        .filter(|character| character.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(text: &str) -> FrameObservation {
        FrameObservation::from_text(text)
    }

    #[test]
    fn a_complete_labelled_counter_is_read() {
        let observation = one("Morning Light Alchemy Tool (2,491 / 3,000)");
        assert_eq!(observation.labelled_lines, 1);
        assert_eq!(observation.unreadable_labels, 0);
        assert_eq!(observation.candidates.len(), 1);
        let candidate = &observation.candidates[0];
        assert_eq!(candidate.family, ToolFamily::Alchemy);
        assert_eq!(candidate.label, "morninglightalchemytool");
        assert_eq!((candidate.current, candidate.maximum), (2_491, 3_000));
    }

    #[test]
    fn pipe_and_zero_are_legal_separators_and_values() {
        let observation = one("Cooking Utensil 0|3000");
        assert_eq!(observation.candidates.len(), 1);
        assert_eq!(observation.candidates[0].family, ToolFamily::Cooking);
        assert_eq!(
            (
                observation.candidates[0].current,
                observation.candidates[0].maximum
            ),
            (0, 3_000)
        );
    }

    #[test]
    fn unrelated_hud_fractions_are_not_tool_readings() {
        let observation = one("Weight 1200/1500");
        assert_eq!(observation.candidates.len(), 0);
        assert_eq!(observation.labelled_lines, 0);
    }

    #[test]
    fn a_damaged_counter_stays_unreadable() {
        for line in [
            "Alchemy Tool 2491 3000",
            "Alchemy Tool 2491/30O0",
            "Alchemy Tool 2491/",
            "Alchemy Tool 2,491/3000x",
            "Alchemy Tool 2,491/3000/",
            "Alchemy Tool 2,49 / 3,000",
            "Alchemy Tool 24,91 / 3,000",
            "Alchemy Tool 0002491 / 3,000",
        ] {
            let observation = one(line);
            assert_eq!(observation.candidates.len(), 0, "{line}");
            assert_eq!(observation.labelled_lines, 1, "{line}");
            assert_eq!(observation.unreadable_labels, 1, "{line}");
        }
    }

    #[test]
    fn an_implausible_capacity_is_not_a_tool_reading() {
        let observation = one("Alchemy Tool 1/20");
        assert!(observation.candidates.is_empty());
        assert_eq!(observation.unreadable_labels, 1);
        let observation = one("Alchemy Tool 1/100001");
        assert!(observation.candidates.is_empty());
    }

    #[test]
    fn the_current_value_cannot_exceed_the_capacity() {
        assert!(parse_counters("3001/3000").is_empty());
        assert_eq!(parse_counters("3000/3000"), vec![(3_000, 3_000)]);
    }

    #[test]
    fn distinct_counters_stay_distinct_and_duplicates_collapse() {
        let observation = FrameObservation::from_lines([
            "Alchemy Tool 2491/3000".to_owned(),
            "Alchemy Tool 2491/3000".to_owned(),
            "Cooking Utensil 95/3000".to_owned(),
        ]);
        assert_eq!(observation.candidates.len(), 2);
        assert_eq!(observation.labelled_lines, 3);
    }

    #[test]
    fn a_long_title_does_not_prevent_the_literal_counter() {
        let observation = one("Traditional Alchemy Tool of the Balenos Region (12,345 / 100,000)");
        assert_eq!(observation.candidates.len(), 1);
        assert_eq!(
            (
                observation.candidates[0].current,
                observation.candidates[0].maximum
            ),
            (12_345, 100_000)
        );
    }

    #[test]
    fn a_counter_embedded_in_letters_is_rejected() {
        assert!(parse_counters("x2491/3000").is_empty());
        assert_eq!(parse_counters("(2491/3000)"), vec![(2_491, 3_000)]);
    }

    #[test]
    fn a_title_without_spaces_is_still_recognized() {
        assert_eq!(
            FrameObservation::from_text("AlchemyTool(2491/3000)")
                .candidates
                .len(),
            1
        );
    }

    #[test]
    fn a_damaged_neighbour_taints_the_whole_label() {
        for line in [
            "Alchemy Tool 2491/3000 2490/30O0",
            "Alchemy Tool 2491/3000 2,49/3,000",
            "Alchemy Tool 2491/3000 2490/",
        ] {
            let observation = one(line);
            assert_eq!(observation.candidates.len(), 0, "{line}");
            assert_eq!(observation.unreadable_labels, 1, "{line}");
        }
    }

    #[test]
    fn two_titles_on_one_line_are_unreadable() {
        for line in [
            "Alchemy Tool Cooking Utensil 95/3000",
            "Alchemy Tool CookingUtensil 95/3000",
            "AlchemyTool Cooking Utensil 95/3000",
        ] {
            let observation = one(line);
            assert!(observation.candidates.is_empty(), "{line}");
            assert_eq!(observation.labelled_lines, 1, "{line}");
            assert_eq!(observation.unreadable_labels, 1, "{line}");
        }
    }

    #[test]
    fn a_decorative_pipe_does_not_taint_a_valid_pair() {
        let observation = one("Alchemy Tool | 2491|3000");
        assert_eq!(observation.unreadable_labels, 0);
        assert_eq!(observation.candidates.len(), 1);
        assert_eq!(
            (
                observation.candidates[0].current,
                observation.candidates[0].maximum
            ),
            (2_491, 3_000)
        );
    }

    #[test]
    fn a_title_must_be_whole_words() {
        for line in ["NotAlchemyTool 2491/3000", "Alchemy Toolkit 2491/3000"] {
            let observation = one(line);
            assert!(observation.candidates.is_empty(), "{line}");
            assert_eq!(observation.labelled_lines, 0, "{line}");
        }
    }

    #[test]
    fn a_different_title_is_a_distinct_candidate() {
        let observation = FrameObservation::from_lines([
            "Morning Light Alchemy Tool 2491/3000".to_owned(),
            "Traditional Alchemy Tool 2491/3000".to_owned(),
        ]);
        assert_eq!(observation.candidates.len(), 2);
        assert_ne!(
            observation.candidates[0].label,
            observation.candidates[1].label
        );
    }
}
