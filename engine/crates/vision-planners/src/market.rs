//! Conservative item identity, without OCR fuzzy matching.
//!
//! The shipped matcher can fall back to a bounded `SequenceMatcher` candidate.
//! That fallback is deliberately not ported: a fuzzy identity that resolves to
//! a real market quote could attach a price to a different item. Exact names and
//! unique exact catalog keys only, so an uncertain name stays unpriced.

use crate::assets;
use unicode_casefold::UnicodeCaseFold;
use unicode_normalization::UnicodeNormalization;

/// `unicodedata.normalize('NFKC', name).casefold()`.
pub fn casefold(name: &str) -> String {
    name.nfkc().collect::<String>().case_fold().collect()
}

/// `market_name_key`: strip leading punctuation/digits/underscores, collapse
/// word runs. Python's `^[\W\d_]+` strips everything before the first letter.
pub fn market_name_key(name: &str) -> String {
    let folded = casefold(name);
    let rest = folded.trim_start_matches(|ch: char| !ch.is_alphabetic());
    rest.split(|ch: char| !ch.is_alphanumeric() && ch != '_')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// `canonical_item` without the fuzzy fallback: trim OCR punctuation, then use
/// the exact known-name table or a single exact suffix identity.
pub fn canonical_item(name: &str) -> String {
    let trimmed = name.trim_start_matches(|ch: char| {
        matches!(
            ch,
            ' ' | '.' | ',' | ':' | ';' | '~' | '—' | '–' | '<' | '>' | '\\' | '|' | '™' | '�'
        )
    });
    let trimmed = trimmed.trim();
    let folded = casefold(trimmed);
    if let Some(known) = assets::exact_names().get(&folded) {
        return known.clone();
    }
    let suffixes: Vec<&String> = assets::exact_names()
        .iter()
        .filter(|(key, _)| {
            folded.ends_with(&format!(" {key}"))
                && trimmed.chars().count() - key.chars().count() <= 5
        })
        .map(|(_, value)| value)
        .collect();
    if suffixes.len() == 1 {
        return suffixes[0].clone();
    }
    trimmed.to_owned()
}

/// One exact catalog entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub id: i64,
    pub name: String,
}

/// Exact-key index. IDs are unique by construction; a key with two IDs stays
/// ambiguous, exactly like `ItemDatabase.exact` plus a distinct-ID check.
#[derive(Debug, Default, Clone)]
pub struct Catalog {
    items: Vec<Item>,
    exact: std::collections::HashMap<String, Vec<usize>>,
}

impl Catalog {
    pub fn new(items: Vec<Item>) -> Self {
        let mut exact: std::collections::HashMap<String, Vec<usize>> = Default::default();
        for (index, item) in items.iter().enumerate() {
            exact
                .entry(market_name_key(&item.name))
                .or_default()
                .push(index);
        }
        Self { items, exact }
    }

    /// Unique exact key only. The shipped fuzzy fallback is not used.
    pub fn match_name(&self, observed: &str) -> Option<&Item> {
        let key = market_name_key(&canonical_item(observed));
        let entries = self.exact.get(&key)?;
        let mut ids = entries.iter().map(|index| self.items[*index].id);
        let first = ids.next()?;
        ids.all(|id| id == first).then(|| &self.items[entries[0]])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_match_python_examples() {
        assert_eq!(market_name_key("  PEN: Kharazad Belt"), "pen kharazad belt");
        assert_eq!(market_name_key("Cron & Stone"), "cron stone");
        assert_eq!(market_name_key("123 Potato"), "potato");
        assert_eq!(market_name_key("Ｆｕｌｌｗｉｄｔｈ Milk"), "fullwidth milk");
        assert_eq!(canonical_item("  ,:;~—–<>\\|™�Aloe"), "Aloe");
    }

    #[test]
    fn duplicate_exact_ids_stay_ambiguous() {
        let catalog = Catalog::new(vec![
            Item {
                id: 1,
                name: "Kharazad Belt".to_owned(),
            },
            Item {
                id: 2,
                name: "Kharazad Belt".to_owned(),
            },
        ]);
        assert!(catalog.match_name("Kharazad Belt").is_none());
    }
}
