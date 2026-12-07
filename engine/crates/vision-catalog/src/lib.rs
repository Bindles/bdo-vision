//! Item identity. Ported from `desktop/item_names.py`, plus the P1 margin rule.
//!
//! Fuzzy resolution exists because outlined game text can lose a character, but
//! it may never guess: a candidate is accepted only when it is within
//! `max_edits` **and** clearly better than the next candidate.

mod bundled;

use std::collections::BTreeMap;

/// Remove decoration an icon or outlined glyph leaves before a name.
pub fn normalize_display(name: &str) -> String {
    let trimmed = name.trim_start_matches(|c: char| {
        matches!(
            c,
            ' ' | '.'
                | ','
                | ':'
                | ';'
                | '~'
                | '—'
                | '–'
                | '<'
                | '>'
                | '\\'
                | '|'
                | '™'
                | '\u{FFFD}'
        )
    });
    trimmed.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Match<'a> {
    pub name: &'a str,
    pub distance: usize,
}

/// P1's pinned operating point. Keep callers on this instead of open parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FuzzyPolicy {
    pub max_edits: usize,
    pub margin: usize,
}

pub const DEFAULT_POLICY: FuzzyPolicy = FuzzyPolicy {
    max_edits: 1,
    margin: 2,
};

/// Exact-name resolver plus a gated fuzzy pass.
///
/// Fuzzy candidates are bucketed by character length, so a scan only visits
/// names that can be within the edit budget.
#[derive(Debug, Default, Clone)]
pub struct Catalog {
    exact: BTreeMap<String, String>,
    by_len: BTreeMap<usize, Vec<String>>,
}

impl Catalog {
    pub fn from_names<I, S>(names: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let exact: BTreeMap<String, String> = names
            .into_iter()
            .map(Into::into)
            .map(|name| (name.to_lowercase(), name))
            .collect();
        let mut by_len: BTreeMap<usize, Vec<String>> = BTreeMap::new();
        for key in exact.keys() {
            by_len
                .entry(key.chars().count())
                .or_default()
                .push(key.clone());
        }
        Self { exact, by_len }
    }

    pub fn resolve(&self, raw: &str) -> Option<&str> {
        let normalized = normalize_display(raw);
        self.exact
            .get(&normalized.to_lowercase())
            .map(String::as_str)
    }

    /// Resolve a possibly damaged name. Exact matches always win.
    ///
    /// A fuzzy match needs `distance <= max_edits` and a second candidate at
    /// least `margin` worse. Anything closer is ambiguous and returns `None`,
    /// which the caller must treat as unknown.
    fn resolve_fuzzy(&self, raw: &str, max_edits: usize, margin: usize) -> Option<Match<'_>> {
        let normalized = normalize_display(raw).to_lowercase();
        if normalized.is_empty() {
            return None;
        }
        if let Some(name) = self.exact.get(&normalized) {
            return Some(Match { name, distance: 0 });
        }

        let limit = max_edits.saturating_add(margin);
        let length = normalized.chars().count();
        let mut best: Option<Match<'_>> = None;
        let mut second = usize::MAX;
        for candidate_len in length.saturating_sub(limit)..=length.saturating_add(limit) {
            let Some(keys) = self.by_len.get(&candidate_len) else {
                continue;
            };
            for key in keys {
                let name = &self.exact[key];
                let Some(distance) = levenshtein_within(&normalized, key, limit) else {
                    continue;
                };
                match best {
                    None => best = Some(Match { name, distance }),
                    Some(current) if distance < current.distance => {
                        second = current.distance;
                        best = Some(Match { name, distance });
                    }
                    Some(current) => {
                        // Not better than the best, so it can only be the
                        // runner-up that decides the margin.
                        debug_assert!(distance >= current.distance);
                        if distance < second {
                            second = distance;
                        }
                    }
                }
            }
        }

        let best = best?;
        // A tie is always ambiguous, including with `margin = 0`.
        if best.distance > max_edits
            || second <= best.distance
            || second < best.distance.saturating_add(margin)
        {
            return None;
        }
        Some(best)
    }

    /// P1 policy: one edit, a clear margin, and never on a short name where a
    /// single substitution is a quarter of the text (`Silk` → `Milk`).
    pub fn resolve_default(&self, raw: &str) -> Option<Match<'_>> {
        let length = normalize_display(raw).chars().count();
        let found = self.resolve_fuzzy(raw, DEFAULT_POLICY.max_edits, DEFAULT_POLICY.margin)?;
        (found.distance == 0 || found.distance * 4 < length).then_some(found)
    }

    /// The public names bundled with the engine. The full market catalog is
    /// generated per profile and loaded with `--catalog`.
    pub fn bundled() -> Self {
        Self::from_names(bundled::NAMES)
    }

    pub fn len(&self) -> usize {
        self.exact.len()
    }

    pub fn is_empty(&self) -> bool {
        self.exact.is_empty()
    }
}

/// Levenshtein distance, giving up once every path exceeds `limit`.
fn levenshtein_within(a: &str, b: &str, limit: usize) -> Option<usize> {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.len().abs_diff(b.len()) > limit {
        return None;
    }
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    let mut current = vec![0usize; b.len() + 1];
    for (row, ca) in a.iter().enumerate() {
        current[0] = row + 1;
        for (column, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            current[column + 1] = (previous[column + 1] + 1)
                .min(current[column] + 1)
                .min(previous[column] + cost);
        }
        // No early exit: a later row can lower the minimum ("zabc" vs "abc"),
        // so an intermediate row is not a lower bound on the final distance.
        std::mem::swap(&mut previous, &mut current);
    }
    let distance = previous[b.len()];
    (distance <= limit).then_some(distance)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoration_is_trimmed_but_names_are_not_invented() {
        let catalog = Catalog::from_names(["Milk", "Laila's Petal"]);
        assert_eq!(
            catalog.resolve("~ # [Milk]"),
            None,
            "brackets are parsed earlier"
        );
        assert_eq!(catalog.resolve("~ Milk"), Some("Milk"));
        assert_eq!(catalog.resolve("milk"), Some("Milk"));
        assert_eq!(catalog.resolve("Milkk"), None);
    }

    #[test]
    fn exact_match_ignores_margin() {
        let catalog = Catalog::from_names(["Cron Stone", "Cron Stones"]);
        let found = catalog.resolve_fuzzy("Cron Stone", 1, 2).expect("exact");
        assert_eq!((found.name, found.distance), ("Cron Stone", 0));
    }

    #[test]
    fn fuzzy_match_is_accepted_when_the_second_candidate_is_far() {
        let catalog = Catalog::from_names(["Cron Stone", "Cron Stones"]);
        let found = catalog.resolve_fuzzy("Cron Ston", 1, 1).expect("one edit");
        assert_eq!((found.name, found.distance), ("Cron Stone", 1));
    }

    #[test]
    fn ambiguous_candidates_are_refused() {
        let catalog = Catalog::from_names(["Cron Stone", "Cron Stane"]);
        assert_eq!(catalog.resolve_fuzzy("Cron Stene", 1, 1), None);
        assert_eq!(
            catalog.resolve_fuzzy("Cron Stene", 1, 0),
            None,
            "a tie must not be accepted just because the margin is zero"
        );
    }

    #[test]
    fn damage_beyond_the_budget_is_refused() {
        let catalog = Catalog::from_names(["Elixir of Demihuman Hunt"]);
        assert_eq!(catalog.resolve_fuzzy("Elixi of Demihuman Hunt", 0, 0), None);
        assert_eq!(
            catalog
                .resolve_fuzzy("Elixi of Demihuman Hunt", 1, 0)
                .map(|m| m.name),
            Some("Elixir of Demihuman Hunt")
        );
        assert_eq!(catalog.resolve_fuzzy("Exilir of Dmihuman Hunt", 1, 0), None);
    }

    #[test]
    fn length_buckets_do_not_change_results() {
        let catalog = Catalog::from_names(["Milk", "Silk", "Milky Way"]);
        assert_eq!(
            catalog.resolve_fuzzy("Mlik", 2, 1).map(|m| m.name),
            Some("Milk")
        );
        assert_eq!(
            catalog.resolve_fuzzy("Milky Wya", 2, 1).map(|m| m.name),
            Some("Milky Way")
        );
        assert_eq!(catalog.resolve_fuzzy("Milkky", 1, 0), None);
    }

    #[test]
    fn default_policy_refuses_short_name_confusion() {
        let catalog = Catalog::from_names(["Milk"]);
        assert_eq!(
            catalog.resolve_default("Milk").map(|m| m.name),
            Some("Milk")
        );
        assert_eq!(
            catalog.resolve_default("Silk"),
            None,
            "1 of 4 chars is too much"
        );
        let long = Catalog::from_names(["Elixir of Demihuman Hunt"]);
        assert_eq!(
            long.resolve_default("Elixi of Demihuman Hunt")
                .map(|m| m.name),
            Some("Elixir of Demihuman Hunt")
        );
    }

    #[test]
    fn a_missing_catalog_never_invents() {
        let catalog = Catalog::from_names(Vec::<String>::new());
        assert!(catalog.is_empty());
        assert_eq!(catalog.resolve_fuzzy("Cron Stone", 3, 0), None);
    }
}
