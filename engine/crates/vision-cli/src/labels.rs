//! `labels.json`: the reviewed events in a recorded corpus.
//!
//! `null` means unreviewed, `[]` means reviewed with no new events. A labelled
//! event is `{"item": "Black Pearl", "quantity": 5}`. The gate scorer reads
//! exactly this shape; `vision label` writes it.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::path::Path;
use vision_core::notification_quantity;

#[derive(Debug, Serialize, Deserialize)]
pub struct LabelsFile {
    pub version: u32,
    pub feed: String,
    pub frames: Vec<LabelFrame>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct LabelFrame {
    pub file: String,
    pub events: Option<Vec<LabelEvent>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LabelEvent {
    pub item: String,
    pub quantity: u32,
}

impl LabelEvent {
    pub fn expression(&self) -> String {
        format!("{} x{}", self.item, self.quantity)
    }
}

impl LabelsFile {
    pub fn read(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("read labels {}", path.display()))?;
        let labels: Self = serde_json::from_str(&text)
            .with_context(|| format!("parse labels {}", path.display()))?;
        if labels.version != 1 {
            bail!("unsupported labels version {} (expected 1)", labels.version);
        }
        if labels.frames.is_empty() {
            bail!("labels file has no frames");
        }
        Ok(labels)
    }

    pub fn write(&self, path: &Path) -> Result<()> {
        let temporary = path.with_extension("json.tmp");
        std::fs::write(&temporary, serde_json::to_vec_pretty(self)?)
            .with_context(|| format!("write {}", temporary.display()))?;
        std::fs::rename(&temporary, path).with_context(|| format!("replace {}", path.display()))?;
        Ok(())
    }

    /// Every frame must be reviewed and every event must be a valid identity.
    pub fn validate(&self) -> Result<()> {
        for (index, frame) in self.frames.iter().enumerate() {
            let number = index + 1;
            let Some(events) = &frame.events else {
                bail!("frame {number} is unreviewed (null); label it with vision label");
            };
            for event in events {
                if event.item.trim().is_empty() || event.item.chars().count() > 100 {
                    bail!("frame {number} has an empty or overlong item name");
                }
                if !(1..=1_000_000).contains(&event.quantity) {
                    bail!("frame {number} has an invalid quantity");
                }
            }
        }
        Ok(())
    }
}

/// Parse `Black Pearl x5; Cron Stone x 3`. Semicolons separate events because
/// item names may contain commas. A missing or damaged quantity is an error,
/// never a silent `x1`.
pub fn parse_expression(text: &str) -> Result<Vec<LabelEvent>> {
    let mut events = Vec::new();
    for raw in text.split(';') {
        let token = raw.trim();
        if token.is_empty() {
            continue;
        }
        let Some(index) = token.rfind(['x', 'X', '×']) else {
            bail!("{token:?} needs an explicit quantity, for example \"Black Pearl x5\"");
        };
        let quantity_text = token[index + 1..].trim();
        let quantity = notification_quantity(quantity_text).with_context(|| {
            format!("{token:?} has an invalid quantity; use a complete integer, for example x5")
        })?;
        let item = token[..index]
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if item.is_empty() || item.chars().count() > 100 {
            bail!("{token:?} needs an item name of 1–100 characters");
        }
        events.push(LabelEvent { item, quantity });
    }
    if events.is_empty() {
        bail!("no events given; use --empty for a reviewed frame with no new drops");
    }
    Ok(events)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn expressions_keep_commas_and_require_a_quantity() {
        let events = parse_expression("Milk, fresh x2; Black Pearl x 5").unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].item, "Milk, fresh");
        assert_eq!(events[0].quantity, 2);
        assert_eq!(events[1].item, "Black Pearl");
        assert_eq!(events[1].quantity, 5);
        for bad in ["Milk", "Milk x", "Milk x0", "Milk x1B", "x2"] {
            assert!(parse_expression(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn labels_round_trip_and_unreviewed_is_rejected() {
        let folder = tempdir().unwrap();
        let path = folder.path().join("labels.json");
        let mut labels = LabelsFile {
            version: 1,
            feed: "item-log".to_owned(),
            frames: vec![
                LabelFrame {
                    file: "frames/000001.png".to_owned(),
                    events: Some(Vec::new()),
                },
                LabelFrame {
                    file: "frames/000002.png".to_owned(),
                    events: None,
                },
            ],
        };
        labels.write(&path).unwrap();
        let read = LabelsFile::read(&path).unwrap();
        assert!(read.frames[0].events.as_deref() == Some(&[]));
        assert!(read.validate().is_err(), "null is unreviewed");
        labels.frames[1].events = Some(vec![LabelEvent {
            item: "Black Pearl".to_owned(),
            quantity: 5,
        }]);
        labels.write(&path).unwrap();
        LabelsFile::read(&path).unwrap().validate().unwrap();
    }
}
