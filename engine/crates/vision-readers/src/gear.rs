//! On-demand equipment import: catalog validation, conservative title
//! recognition, and an OCR report that always asks for review.

use crate::parallel::ordered;
use crate::tesseract;
use crate::{Error, Result};
use base64::Engine;
use image::{DynamicImage, GrayImage, imageops};
use regex::Regex;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;

pub const MAIN_CATEGORIES: [i64; 8] = [1, 5, 10, 15, 20, 40, 45, 85];
const ORIGIN_RANKS: [(&str, i64); 5] = [
    ("desperate", 1),
    ("distorted", 2),
    ("silent", 3),
    ("wailing", 4),
    ("obliterating", 5),
];
const ORIGIN_ITEMS: [&str; 4] = [
    "labreska s helmet",
    "fallen god s armor",
    "dahn s gloves",
    "ator s shoes",
];

#[derive(Debug, Clone)]
pub struct GearItem {
    pub id: i64,
    pub name: String,
    pub main_category: i64,
    pub sub_category: Value,
}

pub fn key(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut gap = false;
    for character in text.to_lowercase().chars() {
        if character.is_ascii_alphanumeric() {
            output.push(character);
            gap = false;
        } else if !gap {
            output.push(' ');
            gap = true;
        }
    }
    output.trim().to_owned()
}

fn item_value(item: &GearItem) -> Map<String, Value> {
    let mut value = Map::new();
    value.insert("id".to_owned(), json!(item.id));
    value.insert("name".to_owned(), json!(item.name));
    value.insert("mainCategory".to_owned(), json!(item.main_category));
    if !item.sub_category.is_null() {
        value.insert("subCategory".to_owned(), item.sub_category.clone());
    }
    value
}

/// Validate the browser catalog before spending CPU. An empty list is valid
/// for a single-image import; `/gear/sweep` additionally requires one item.
pub fn validate_catalog(catalog: &[Value]) -> Result<Vec<GearItem>> {
    if catalog.len() > 5000 {
        return Err(Error::invalid("Invalid catalog size"));
    }
    let mut items = Vec::with_capacity(catalog.len());
    for row in catalog {
        let Some(object) = row.as_object() else {
            return Err(Error::invalid("Invalid equipment identity"));
        };
        let Some(id) = object.get("id").and_then(Value::as_i64) else {
            return Err(Error::invalid("Invalid equipment identity"));
        };
        if object.get("id").is_some_and(Value::is_boolean) || !(1..10_000_000).contains(&id) {
            return Err(Error::invalid("Invalid equipment identity"));
        }
        let Some(category) = object.get("mainCategory").and_then(Value::as_i64) else {
            return Err(Error::invalid("Equipment catalog required"));
        };
        if !MAIN_CATEGORIES.contains(&category) {
            return Err(Error::invalid("Equipment catalog required"));
        }
        let Some(name) = object.get("name").and_then(Value::as_str) else {
            return Err(Error::invalid("Equipment catalog required"));
        };
        let length = name.chars().count();
        if !(1..=150).contains(&length) {
            return Err(Error::invalid("Equipment catalog required"));
        }
        items.push(GearItem {
            id,
            name: name.to_owned(),
            main_category: category,
            sub_category: object.get("subCategory").cloned().unwrap_or(Value::Null),
        });
    }
    Ok(items)
}

#[derive(Debug, Clone)]
struct Enhancement {
    kind: &'static str,
    value: i64,
    label: String,
}

fn upper(value: &str) -> String {
    value.to_ascii_uppercase()
}

fn rank(value: &str) -> Option<i64> {
    Some(match value {
        "PRI" => 1,
        "DUO" => 2,
        "TRI" => 3,
        "TET" => 4,
        "PEN" => 5,
        "HEX" => 6,
        "SEP" | "HEP" => 7,
        "OCT" => 8,
        "NOV" => 9,
        "ENE" | "DEC" => 10,
        _ => return None,
    })
}

fn roman(value: &str) -> Option<i64> {
    Some(match value {
        "I" => 1,
        "II" => 2,
        "III" => 3,
        "IV" => 4,
        "V" => 5,
        "VI" => 6,
        "VII" => 7,
        "VIII" => 8,
        "IX" => 9,
        "X" => 10,
        _ => return None,
    })
}

fn enhancement(line: &str) -> Option<(Enhancement, usize)> {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = PATTERN.get_or_init(|| {
        Regex::new(
            r"(?i)^(?:(PRI|DUO|TRI|TET|PEN|HEX|SEP|HEP|OCT|NOV|ENE|DEC)(?:\s*\(([IVX]+)\))?|([IVX]{1,4})|\+(\d{1,2}))(?:\s*[:\-]\s*|\s+|$)",
        )
        .expect("static enhancement pattern")
    });
    let capture = pattern.captures(line)?;
    let raw = capture.get(0).map(|match_| match_.as_str()).unwrap_or("");
    let label = raw
        .trim_matches(|character: char| {
            character == ':' || character == '-' || character.is_whitespace()
        })
        .to_owned();
    let mut value = None;
    let mut kind = "roman";
    if let Some(rank_name) = capture.get(1) {
        let rank_name = upper(rank_name.as_str());
        value = rank(&rank_name);
        if let Some(roman_text) = capture.get(2) {
            let roman_value = roman(&upper(roman_text.as_str()));
            if roman_value.is_some() && value != roman_value {
                return None;
            }
        }
    } else if let Some(roman_text) = capture.get(3) {
        value = roman(&upper(roman_text.as_str()));
    } else if let Some(numeric) = capture.get(4) {
        value = numeric.as_str().parse::<i64>().ok();
        kind = "numeric";
    }
    Some((
        Enhancement {
            kind,
            value: value?,
            label,
        },
        capture.get(0).map(|match_| match_.end()).unwrap_or(0),
    ))
}

fn origin(line: &str) -> Option<(Enhancement, usize)> {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = PATTERN.get_or_init(|| {
        Regex::new(r"(?i)^(Desperate|Distorted|Silent|Wailing|Obliterating)(?:\s*:\s*|\s+|$)")
            .expect("static origin pattern")
    });
    let capture = pattern.captures(line)?;
    let name = capture.get(1)?.as_str().to_ascii_lowercase();
    let value = ORIGIN_RANKS
        .iter()
        .find(|(rank, _)| *rank == name)
        .map(|(_, value)| *value)?;
    let original = capture.get(0)?.as_str();
    Some((
        Enhancement {
            kind: "numeric",
            value,
            label: original
                .trim_matches(|character: char| character == ':' || character.is_whitespace())
                .to_owned(),
        },
        capture.get(0)?.end(),
    ))
}

fn lcs_ratio(first: &str, second: &str) -> f64 {
    let left: Vec<char> = first.chars().collect();
    let right: Vec<char> = second.chars().collect();
    let mut previous = vec![0usize; right.len() + 1];
    let mut current = vec![0usize; right.len() + 1];
    for a in &left {
        for (index, b) in right.iter().enumerate() {
            current[index + 1] = if a == b {
                previous[index] + 1
            } else {
                previous[index + 1].max(current[index])
            };
        }
        std::mem::swap(&mut previous, &mut current);
        current.fill(0);
    }
    let total = left.len() + right.len();
    if total == 0 {
        1.0
    } else {
        (2 * previous[right.len()]) as f64 / total as f64
    }
}

fn skip_line(line: &str) -> bool {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN
        .get_or_init(|| {
            Regex::new(
                r"(?i)(?:description\s*:|when enhancing|cron stones|used when|defeated by|item effect|quest reward)",
            )
            .expect("static description pattern")
        })
        .is_match(line)
}

/// `gear_ocr.parse_equipment`, including conservative suffix matching. No
/// candidate is ever marked accepted: the browser must review every row.
pub fn parse_equipment(text: &str, catalog: &[GearItem]) -> Value {
    let names: HashMap<String, Vec<usize>> = {
        let mut names: HashMap<String, Vec<usize>> = HashMap::new();
        for (index, item) in catalog.iter().enumerate() {
            names.entry(key(&item.name)).or_default().push(index);
        }
        names
    };
    let mut suffixes: HashMap<String, Vec<String>> = HashMap::new();
    for name in names.keys() {
        if let Some(suffix) = name.split_whitespace().last() {
            suffixes
                .entry(suffix.to_owned())
                .or_default()
                .push(name.clone());
        }
    }

    let mut found = Vec::new();
    let mut pending: Option<Enhancement> = None;
    let bounded = text.chars().take(64_000).collect::<String>();
    let source: Vec<&str> = bounded
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    for raw in source.into_iter().take(4000) {
        let length = raw.chars().count();
        if !(3..=220).contains(&length) {
            continue;
        }
        if skip_line(raw) {
            pending = None;
            continue;
        }
        let parsed = enhancement(raw);
        let mut origin_rank = false;
        let (enhancement, raw_name) = if let Some((value, end)) = parsed {
            let name = raw.get(end..).unwrap_or("");
            if name.trim().is_empty() {
                pending = Some(value);
                continue;
            }
            (Some(value), name)
        } else if let Some((value, end)) = origin(raw) {
            origin_rank = true;
            (Some(value), raw.get(end..).unwrap_or(""))
        } else {
            (pending.take(), raw)
        };
        let enhancement = if enhancement.is_none() {
            pending.take()
        } else {
            enhancement
        };
        pending = None;

        let normalized = key(raw_name);
        let mut matches = names.get(&normalized).cloned().unwrap_or_default();
        let mut score = 1.0;
        if matches.is_empty()
            && normalized.chars().count() >= 10
            && normalized.split_whitespace().count() >= 2
        {
            let suffix = normalized.split_whitespace().last().unwrap_or("");
            let mut ranked: Vec<(f64, &String)> = suffixes
                .get(suffix)
                .into_iter()
                .flatten()
                .filter(|candidate| {
                    candidate
                        .chars()
                        .count()
                        .abs_diff(normalized.chars().count())
                        <= 4
                })
                .map(|candidate| (lcs_ratio(&normalized, candidate), candidate))
                .collect();
            ranked.sort_by(|left, right| right.0.total_cmp(&left.0));
            if let Some((best, best_key)) = ranked.first()
                && *best >= 0.9
                && (ranked.len() < 2 || *best - ranked[1].0 >= 0.08)
            {
                score = *best;
                matches = names.get(*best_key).cloned().unwrap_or_default();
            }
        }
        if matches
            .iter()
            .map(|index| catalog[*index].id)
            .collect::<HashSet<_>>()
            .len()
            != 1
        {
            continue;
        }
        let item = &catalog[matches[0]];
        if origin_rank && !ORIGIN_ITEMS.contains(&key(&item.name).as_str()) {
            continue;
        }
        let mut value = item_value(item);
        value.insert(
            "enhancement".to_owned(),
            enhancement.as_ref().map_or(Value::Null, |value| {
                json!({
                    "kind": value.kind,
                    "value": value.value,
                    "label": value.label,
                })
            }),
        );
        value.insert(
            "confidence".to_owned(),
            json!((score * 1000.0).round() / 1000.0),
        );
        value.insert("observed".to_owned(), json!(raw));
        value.insert("review_required".to_owned(), json!(true));
        found.push(Value::Object(value));
        if found.len() >= 24 {
            break;
        }
    }

    let mut stats = Map::new();
    static AP: OnceLock<Regex> = OnceLock::new();
    static DP: OnceLock<Regex> = OnceLock::new();
    let ap = AP.get_or_init(|| {
        Regex::new(r"(?im)^\s*(?:AP|Attack Power)\s*:?\s*(\d{1,4})(?:\s*[~\-]\s*(\d{1,4}))?")
            .expect("static AP pattern")
    });
    let dp = DP.get_or_init(|| {
        Regex::new(r"(?im)^\s*(?:DP|Defense|Defense Power)\s*:?\s*(\d{1,4})")
            .expect("static DP pattern")
    });
    for (label, pattern) in [("ap", ap), ("dp", dp)] {
        if let Some(capture) = pattern.captures(text) {
            let values: Vec<Value> = (1..capture.len())
                .filter_map(|index| capture.get(index))
                .filter_map(|value| value.as_str().parse::<i64>().ok())
                .map(|value| json!(value))
                .collect();
            if !values.is_empty() {
                stats.insert(label.to_owned(), Value::Array(values));
            }
        }
    }

    json!({
        "candidates": found,
        "stats": stats,
        "text": text.chars().take(16_000).collect::<String>(),
        "notice": "Review item, enhancement and slot before applying. Icon-only items and unreadable text remain unresolved.",
    })
}

fn image_mean(gray: &GrayImage) -> f64 {
    let total: u64 = gray.pixels().map(|pixel| u64::from(pixel[0])).sum();
    let count = u64::from(gray.width()) * u64::from(gray.height());
    if count == 0 {
        0.0
    } else {
        total as f64 / count as f64
    }
}

type TsvAnchor = (i32, i32, i32, i32);

fn tsv_lines(tsv: &str) -> (Vec<String>, Vec<TsvAnchor>) {
    #[derive(Default)]
    struct Word {
        left: i32,
        top: i32,
        width: i32,
        height: i32,
        text: String,
    }
    let mut groups: BTreeMap<(u32, u32, u32), Vec<Word>> = BTreeMap::new();
    let mut lines = tsv.lines();
    let Some(header) = lines.next() else {
        return (Vec::new(), Vec::new());
    };
    let columns: Vec<&str> = header.split('\t').collect();
    let index = |name: &str| columns.iter().position(|column| *column == name);
    let (
        Some(level),
        Some(block),
        Some(par),
        Some(line),
        Some(left),
        Some(top),
        Some(width),
        Some(height),
        Some(text),
    ) = (
        index("level"),
        index("block_num"),
        index("par_num"),
        index("line_num"),
        index("left"),
        index("top"),
        index("width"),
        index("height"),
        index("text"),
    )
    else {
        return (Vec::new(), Vec::new());
    };
    for row in lines {
        let fields: Vec<&str> = row.split('\t').collect();
        if fields.len()
            <= text
                .max(level)
                .max(block)
                .max(par)
                .max(line)
                .max(left)
                .max(top)
                .max(width)
                .max(height)
        {
            continue;
        }
        if fields[level] != "5" || fields[text].trim().is_empty() {
            continue;
        }
        let key = (
            fields[block].parse::<u32>().unwrap_or(0),
            fields[par].parse::<u32>().unwrap_or(0),
            fields[line].parse::<u32>().unwrap_or(0),
        );
        groups.entry(key).or_default().push(Word {
            left: fields[left].parse().unwrap_or(0),
            top: fields[top].parse().unwrap_or(0),
            width: fields[width].parse().unwrap_or(0),
            height: fields[height].parse().unwrap_or(0),
            text: fields[text].trim().to_owned(),
        });
    }
    let mut output = Vec::new();
    let mut anchors = Vec::new();
    let equipment_header =
        Regex::new(r"(?i)\bequipment\s*[\(\[]").expect("static equipment header pattern");
    let equipment_slot = Regex::new(
        r"\bequipment\s+(?:helmet|armor|gloves|shoes|belt|ring|earring|necklace|weapon)\b",
    )
    .expect("static equipment slot pattern");
    for words in groups.values_mut() {
        words.sort_by_key(|word| word.left);
        let text = words
            .iter()
            .map(|word| word.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let normalized = key(&text);
        let equipment = equipment_header.is_match(&text) || equipment_slot.is_match(&normalized);
        if equipment {
            anchors.push((
                words.iter().map(|word| word.left).min().unwrap_or(0),
                words.iter().map(|word| word.top).min().unwrap_or(0),
                words
                    .iter()
                    .map(|word| word.left + word.width)
                    .max()
                    .unwrap_or(0),
                words
                    .iter()
                    .map(|word| word.top + word.height)
                    .max()
                    .unwrap_or(0),
            ));
        }
        output.push(text);
    }
    (output, anchors)
}

/// `gear_ocr.read_equipment`: validate the data URI and dimensions before OCR.
pub fn read_equipment(body: &Map<String, Value>, executable: &Path) -> Result<Value> {
    let catalog = body
        .get("catalog")
        .and_then(Value::as_array)
        .ok_or_else(|| Error::invalid("Invalid catalog size"))?;
    let items = validate_catalog(catalog)?;
    let encoded = body
        .get("image")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::invalid("Image too large"))?;
    if encoded.len() > 2_800_000 {
        return Err(Error::invalid("Image too large"));
    }
    let Some((prefix, data)) = encoded.split_once(',') else {
        return Err(Error::invalid("PNG or JPEG required"));
    };
    if prefix != "data:image/png;base64" && prefix != "data:image/jpeg;base64" {
        return Err(Error::invalid("PNG or JPEG required"));
    }
    let blob = base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|_| Error::invalid("PNG or JPEG required"))?;
    let source = image::load_from_memory(&blob)?;
    if source.width() * source.height() > 6_000_000 || source.width().min(source.height()) < 10 {
        return Err(Error::invalid(
            "Use a cropped equipment image up to 6 megapixels",
        ));
    }
    recognize_image(&source, &items, executable)
}

pub fn recognize_image(
    source: &DynamicImage,
    catalog: &[GearItem],
    executable: &Path,
) -> Result<Value> {
    let image = source.thumbnail(1800, 1800);
    let gray = imageops::grayscale(&image);
    let low = gray.pixels().map(|pixel| pixel[0]).min().unwrap_or(0);
    let high = gray.pixels().map(|pixel| pixel[0]).max().unwrap_or(255);
    let gray = if high > low {
        GrayImage::from_fn(gray.width(), gray.height(), |x, y| {
            let value = f32::from(gray.get_pixel(x, y)[0]);
            let span = f32::from(high - low);
            image::Luma([(((value - f32::from(low)) / span) * 255.0).clamp(0.0, 255.0) as u8])
        })
    } else {
        gray
    };
    let gray = imageops::resize(
        &gray,
        gray.width().saturating_mul(2),
        gray.height().saturating_mul(2),
        imageops::FilterType::Lanczos3,
    );
    let tsv = tesseract::run_with_limit(
        executable,
        &DynamicImage::ImageLuma8(gray.clone()),
        11,
        true,
        Duration::from_secs(10),
        4_000_000,
    )?;
    let (lines, anchors) = tsv_lines(&tsv);
    let mut report = parse_equipment(&lines.join("\n"), catalog);
    let mut focused_passes = 0;
    let needs_focus = report["candidates"].as_array().is_none_or(|candidates| {
        candidates.is_empty()
            || candidates
                .iter()
                .any(|candidate| candidate.get("enhancement").is_none_or(Value::is_null))
    });
    if needs_focus {
        let mut crops = Vec::new();
        for (left, top, right, bottom) in anchors.into_iter().take(2) {
            let x = left.saturating_sub(1050).max(0) as u32;
            let y = top.saturating_sub(8).max(0) as u32;
            let width = (right + 100).max(0) as u32;
            let height = (bottom + 190).max(0) as u32;
            let width = width.min(gray.width()).saturating_sub(x);
            let height = height.min(gray.height()).saturating_sub(y);
            if width < 8 || height < 8 {
                continue;
            }
            let mut crop = imageops::crop_imm(&gray, x, y, width, height).to_image();
            if image_mean(&crop) < 128.0 {
                imageops::invert(&mut crop);
            }
            crops.push(DynamicImage::ImageLuma8(crop));
        }
        let mut focused = Vec::new();
        for raw in ordered(crops, |crop| {
            tesseract::run(executable, &crop, 6, false, Duration::from_secs(10))
        })? {
            let extra = parse_equipment(&raw, catalog);
            if let Some(extra_candidates) = extra.get("candidates").and_then(Value::as_array) {
                let current = report
                    .get_mut("candidates")
                    .and_then(Value::as_array_mut)
                    .expect("candidate array");
                for candidate in extra_candidates {
                    let id = candidate.get("id").and_then(Value::as_i64);
                    if let Some(existing) = current
                        .iter_mut()
                        .find(|old| old.get("id").and_then(Value::as_i64) == id)
                    {
                        if existing.get("enhancement").is_none_or(Value::is_null)
                            && candidate
                                .get("enhancement")
                                .is_some_and(|value| !value.is_null())
                        {
                            existing["enhancement"] = candidate["enhancement"].clone();
                        }
                    } else {
                        current.push(candidate.clone());
                    }
                }
            }
            focused.push(raw);
            focused_passes += 1;
        }
        if !focused.is_empty() {
            report["text"] = json!(
                format!(
                    "FOCUSED TOOLTIP HEADER\n{}\n\nSCENE OCR\n{}",
                    focused.join("\n"),
                    report["text"].as_str().unwrap_or("")
                )
                .chars()
                .take(16_000)
                .collect::<String>()
            );
        }
    }
    report["focused_passes"] = json!(focused_passes);
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> Vec<GearItem> {
        validate_catalog(&[json!({
            "id": 12294,
            "name": "Kharazad Belt",
            "mainCategory": 20,
            "subCategory": 4
        })])
        .unwrap()
    }

    #[test]
    fn catalog_validation_is_exact_and_bounded() {
        assert_eq!(catalog()[0].id, 12294);
        assert!(validate_catalog(&[json!({"id": true, "name": "x", "mainCategory": 20})]).is_err());
        assert!(validate_catalog(&[json!({"id": 1, "name": "x", "mainCategory": 2})]).is_err());
        assert!(validate_catalog(&[json!({"id": 1, "name": "", "mainCategory": 20})]).is_err());
    }

    #[test]
    fn equipment_parser_keeps_uncertain_enhancement_explicit() {
        let report = parse_equipment("TRI: Kharazad Belt\nAP: 301 ~ 309\nDP: 402\n", &catalog());
        let candidate = &report["candidates"][0];
        assert_eq!(candidate["id"], json!(12294));
        assert_eq!(candidate["name"], json!("Kharazad Belt"));
        assert_eq!(candidate["mainCategory"], json!(20));
        assert_eq!(candidate["enhancement"]["kind"], json!("roman"));
        assert_eq!(candidate["enhancement"]["value"], json!(3));
        assert_eq!(candidate["enhancement"]["label"], json!("TRI"));
        assert_eq!(candidate["confidence"], json!(1.0));
        assert_eq!(candidate["observed"], json!("TRI: Kharazad Belt"));
        assert_eq!(candidate["review_required"], json!(true));
        assert_eq!(report["stats"]["ap"], json!([301, 309]));
        assert_eq!(report["stats"]["dp"], json!([402]));
        assert!(report["text"].as_str().unwrap().contains("Kharazad Belt"));
        assert!(report["notice"].as_str().unwrap().contains("Review item"));
    }

    #[test]
    fn ambiguous_titles_are_not_invented() {
        let report = parse_equipment("Kharazad Belts\n", &catalog());
        assert_eq!(report["candidates"], json!([]));
    }

    #[test]
    fn key_normalizes_punctuation_and_case() {
        assert_eq!(key("Kharazad's  Belt"), "kharazad s belt");
    }

    #[test]
    fn level_separation_and_name_prefixes_match_python() {
        let items = validate_catalog(&[
            json!({"id": 11013, "name": "Giath's Helmet", "mainCategory": 15}),
            json!({"id": 10101, "name": "Vangertz Shield", "mainCategory": 5}),
        ])
        .unwrap();
        let separate = parse_equipment("PEN (V):\nGiath's Helmet", &items);
        assert_eq!(separate["candidates"][0]["enhancement"]["value"], json!(5));
        let shield = parse_equipment("Vangertz Shield", &items);
        assert_eq!(shield["candidates"][0]["id"], json!(10101));
        assert_eq!(shield["candidates"][0]["enhancement"], json!(null));
        let mismatch = parse_equipment("PEN (IV): Giath's Helmet", &items);
        assert_eq!(mismatch["candidates"], json!([]));
    }

    #[test]
    fn description_lines_and_ambiguous_ids_are_never_candidates() {
        let items = validate_catalog(&[json!({
            "id": 12294,
            "name": "Kharazad Belt",
            "mainCategory": 20
        })])
        .unwrap();
        let description = parse_equipment(
            "Cron Stones can be used when enhancing Kharazad Belt.\n- Description: Kharazad Belt",
            &items,
        );
        assert_eq!(description["candidates"], json!([]));
        let ambiguous = validate_catalog(&[
            json!({"id": 12294, "name": "Kharazad Belt", "mainCategory": 20}),
            json!({"id": 99001, "name": "Kharazad Belt", "mainCategory": 20}),
        ])
        .unwrap();
        assert_eq!(
            parse_equipment("Kharazad Belt", &ambiguous)["candidates"],
            json!([])
        );
    }

    #[test]
    fn exact_duplicate_identity_is_one_candidate_and_repeats_stay_independent() {
        let items = validate_catalog(&[
            json!({"id": 12294, "name": "Kharazad Belt", "mainCategory": 20}),
            json!({"id": 12294, "name": "Kharazad Belt", "mainCategory": 20}),
        ])
        .unwrap();
        assert_eq!(
            parse_equipment("PEN: Kharazad Belt", &items)["candidates"][0]["id"],
            json!(12294)
        );
        let ring = validate_catalog(&[json!({
            "id": 12001,
            "name": "Yuria Ring",
            "mainCategory": 20
        })])
        .unwrap();
        let repeated = parse_equipment("TET (IV): Yuria Ring\nPEN (V): Yuria Ring", &ring);
        let levels: Vec<Value> = repeated["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .map(|candidate| candidate["enhancement"]["value"].clone())
            .collect();
        assert_eq!(levels, vec![json!(4), json!(5)]);
    }
}
