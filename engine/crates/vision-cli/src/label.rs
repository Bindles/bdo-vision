//! `vision label`: review a recorded corpus without a GUI.
//!
//! The frames stay on disk; the user opens them in any image viewer and records
//! what is new in each frame. `null` is unreviewed, `[]` is reviewed-empty.

use crate::labels::{LabelsFile, parse_expression};
use anyhow::{Context, Result, bail};
use std::path::PathBuf;

pub struct LabelArgs {
    pub recording: PathBuf,
    pub frame: Option<usize>,
    pub events: Option<String>,
    pub empty: bool,
    pub clear: bool,
    pub list: bool,
    pub json: bool,
}

pub fn run(args: LabelArgs) -> Result<()> {
    let path = args.recording.join("labels.json");
    let mut labels = LabelsFile::read(&path)?;
    let changes =
        usize::from(args.events.is_some()) + usize::from(args.empty) + usize::from(args.clear);
    if changes > 1 {
        bail!("choose one of --events, --empty or --clear");
    }
    if args.list || changes == 0 {
        if args.json {
            println!("{}", serde_json::to_string_pretty(&labels)?);
            return Ok(());
        }
        for (index, frame) in labels.frames.iter().enumerate() {
            let review = match &frame.events {
                None => "unreviewed".to_owned(),
                Some(events) if events.is_empty() => "reviewed: no new events".to_owned(),
                Some(events) => format!(
                    "{} event(s): {}",
                    events.len(),
                    events
                        .iter()
                        .map(|event| event.expression())
                        .collect::<Vec<_>>()
                        .join("; ")
                ),
            };
            println!("{:>4}  {review:<40}  {}", index + 1, frame.file);
        }
        return Ok(());
    }

    let number = args
        .frame
        .context("--frame N is required when changing a label (1 is the first frame)")?;
    if number == 0 || number > labels.frames.len() {
        bail!("--frame must be between 1 and {}", labels.frames.len());
    }
    let frame = &mut labels.frames[number - 1];
    let review = if let Some(expression) = &args.events {
        let events = parse_expression(expression)?;
        let summary = format!(
            "{} event(s): {}",
            events.len(),
            events
                .iter()
                .map(|event| event.expression())
                .collect::<Vec<_>>()
                .join("; ")
        );
        frame.events = Some(events);
        summary
    } else if args.empty {
        frame.events = Some(Vec::new());
        "reviewed: no new events".to_owned()
    } else {
        frame.events = None;
        "unreviewed".to_owned()
    };
    labels.write(&path)?;
    println!("frame {number}: {review}");
    println!("labels: {}", path.display());
    Ok(())
}
