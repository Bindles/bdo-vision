//! `vision replay`: recorded feed panels through the real reader.
//!
//! No game window and no capture: this is the development and regression path.
//! It also works on the `frames/` folder that `vision record` writes. The score
//! is the release gate's evidence: exact events, latency and abstentions are
//! reported, never inferred from a friendly subset.

use crate::assets::load_catalog_file;
use crate::capture::kind_label;
use crate::labels::LabelsFile;
use crate::recording::feed_label;
use crate::stats::Latency;
use anyhow::{Context, Result, bail};
use chrono::Local;
use image::RgbImage;
use ort::environment::Environment;
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use vision_catalog::Catalog;
use vision_core::ItemEvent;
use vision_ocr::Dictionary;
use vision_pipeline::{FeedKind, FeedPipeline, timed};
use vision_store::{ProfileLock, Store, verified_backup};

/// The repository gate. A corpus below this size cannot pass, whatever its
/// percentage says: 5/5 is not evidence for a 300-drop claim.
pub const GATE_EVENTS: usize = 300;

/// Exact-event accuracy the gate requires, as a fraction.
pub const GATE_ACCURACY: f64 = 0.997;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bands {
    Equal,
    Ink,
}

pub struct ReplayArgs {
    pub frames: PathBuf,
    pub model: PathBuf,
    pub dict: PathBuf,
    pub runtime: Option<PathBuf>,
    pub rows: usize,
    pub feed: FeedKind,
    pub bands: Bands,
    pub catalog: Option<PathBuf>,
    pub db: Option<PathBuf>,
    pub session: String,
    pub labels: Option<PathBuf>,
    pub gate: bool,
    pub verbose: bool,
    pub json: bool,
}

pub fn run(args: ReplayArgs) -> Result<()> {
    if !vision_capture::windows::lower_process_priority() {
        eprintln!("warning: could not set below-normal process priority");
    }
    if args.rows == 0 {
        bail!("--rows must be at least 1");
    }
    if args.gate && args.db.is_some() {
        bail!("--gate is read-only; omit --db so a failed gate cannot write to the profile");
    }
    let catalog = match &args.catalog {
        Some(path) => load_catalog_file(path)?,
        None => {
            let beside = args
                .db
                .as_ref()
                .and_then(|db| {
                    db.parent()
                        .map(|parent| parent.join("item-catalog.sqlite3"))
                })
                .filter(|path| path.is_file());
            match beside {
                Some(path) => load_catalog_file(&path)?,
                None => {
                    eprintln!(
                        "catalog: bundled public names; pass --catalog for the profile's generated item catalog"
                    );
                    Catalog::bundled()
                }
            }
        }
    };
    if catalog.is_empty() {
        bail!("the item catalog is empty; pass --catalog");
    }
    let catalog_len = catalog.len();
    let environment = environment(args.runtime.as_deref())?;
    let mut session = crate::assets::session(&environment, &args.model)?;
    let dict = Dictionary::from_lines(
        &std::fs::read_to_string(&args.dict)
            .with_context(|| format!("read dictionary {}", args.dict.display()))?,
    );

    // A replay may append to a real profile. Take the same single-instance lock
    // and make a verified backup before the first write, exactly like capture.
    let mut _lock = None;
    if let Some(path) = &args.db {
        let parent = path.parent().unwrap_or_else(|| Path::new("."));
        _lock = Some(ProfileLock::acquire(parent).context("lock profile")?);
        if path.is_file() {
            let stamp = Local::now().format("%Y%m%d-%H%M%S-%3f").to_string();
            let folder = parent.join("backups").join(format!("{stamp}-replay"));
            verified_backup(path, &folder.join("loot-history.sqlite3"))
                .context("back up the profile before replay writes")?;
            eprintln!("backup: verified copy at {}", folder.display());
        }
    }
    let mut store = match &args.db {
        Some(path) => Some(Store::open(path).context("open profile")?),
        None => None,
    };
    let files = frame_files(&args.frames)?;
    let labels = match &args.labels {
        Some(path) => {
            let labels = LabelsFile::read(path)?;
            labels.validate()?;
            if labels.frames.len() != files.len() {
                bail!(
                    "labels describe {} frame(s) but the folder has {}",
                    labels.frames.len(),
                    files.len()
                );
            }
            let expected_feed = feed_label(args.feed);
            if labels.feed != expected_feed {
                bail!(
                    "labels describe the {} feed, but replay uses {}; pass --feed {}",
                    labels.feed,
                    expected_feed,
                    labels.feed
                );
            }
            for (index, (frame, path)) in labels.frames.iter().zip(&files).enumerate() {
                let expected = Path::new(&frame.file).file_name();
                if expected != path.file_name() {
                    bail!(
                        "labels frame {} is {:?}, but the folder has {:?}",
                        index + 1,
                        frame.file,
                        path.file_name()
                    );
                }
            }
            Some(labels)
        }
        None => None,
    };
    let mut pipeline = FeedPipeline::with_kind(args.rows, args.feed, catalog);
    let mut total_events = 0usize;
    let mut ocr_passes = 0usize;
    let mut timings: Vec<f64> = Vec::new();
    let mut ambiguous_frames = 0usize;
    let mut extra_receipts = 0usize;
    let mut abstained = 0usize;
    let mut black_frames = 0usize;
    let mut emitted: Vec<Vec<ItemEvent>> = Vec::with_capacity(files.len());

    for path in &files {
        let feed: RgbImage = image::open(path)
            .with_context(|| format!("open frame {}", path.display()))?
            .to_rgb8();
        if args.bands == Bands::Equal {
            vision_pipeline::validate_rows(feed.height(), args.rows)
                .with_context(|| format!("frame {}", path.display()))?;
        }
        let quality = vision_capture::inspect(&feed);
        if quality.is_black() || quality.is_flat() {
            eprintln!("{}: black/flat frame skipped", path.display());
            black_frames += 1;
            emitted.push(Vec::new());
            continue;
        }
        let (outcome, ms) = timed(|| match args.bands {
            // Equal rows are read in place: a still panel does not allocate or
            // copy one image per row just to find out that nothing changed.
            Bands::Equal => pipeline.process_frame(&mut session, &dict, &feed),
            Bands::Ink => pipeline.process_ink(&mut session, &dict, &feed, 24),
        });
        let outcome = outcome.with_context(|| format!("read frame {}", path.display()))?;
        timings.push(ms);
        ocr_passes += outcome.recognized;
        extra_receipts += outcome.extra_receipts;
        abstained += outcome.abstained;
        if outcome.extra_receipts > 0 {
            eprintln!(
                "{}: {} extra receipt(s) in one band were not counted",
                path.display(),
                outcome.extra_receipts
            );
        }
        if outcome.ambiguous {
            ambiguous_frames += 1;
            eprintln!("{}: no safe overlap, counted nothing", path.display());
        }
        for event in &outcome.events {
            if !args.json {
                println!("{} x{}", event.item, event.quantity);
            }
            if let Some(store) = store.as_mut() {
                store
                    .add(
                        &event.item,
                        i64::from(event.quantity),
                        "OCR",
                        &args.session,
                        kind_label(event.kind),
                        None,
                    )
                    .context("write event")?;
            }
            total_events += 1;
        }
        emitted.push(outcome.events.clone());
        if args.verbose && !args.json {
            let rows = outcome
                .items
                .iter()
                .map(|item| item.as_deref().unwrap_or("?"))
                .collect::<Vec<_>>()
                .join(" | ");
            println!(
                "frame {} events {} ocr {} resolved {} bands {} extra {} ms {ms:.2} rows [{rows}]",
                path.file_name().unwrap_or_default().to_string_lossy(),
                outcome.events.len(),
                outcome.recognized,
                outcome.resolved,
                outcome.bands,
                outcome.extra_receipts
            );
        }
    }

    let latency = Latency::from(&timings);
    let memory = vision_capture::windows::memory_snapshot();
    let score = labels.as_ref().map(|labels| score(labels, &emitted));
    let gate = score.as_ref().map(|score| score.gate());

    if args.json {
        let report = ReplayReport {
            frames: files.len(),
            events: total_events,
            ocr_passes,
            ambiguous_frames,
            extra_receipts,
            abstained,
            black_frames,
            catalog: catalog_len,
            latency,
            peak_private_bytes: memory.map(|value| value.peak_private_bytes),
            peak_working_set_bytes: memory.map(|value| value.peak_working_set),
            score: score.as_ref().map(ScoreReport::from),
            gate,
        };
        println!("{}", serde_json::to_string(&report)?);
        if let Some(gate) = &report.gate
            && !gate.passed
        {
            bail!("accuracy gate not met: {}", gate.reasons.join("; "));
        }
        return Ok(());
    }

    println!(
        "replay: frames {} events {} ocr_passes {} ambiguous_frames {} extra_receipts {} abstained {} black_frames {} catalog {}",
        files.len(),
        total_events,
        ocr_passes,
        ambiguous_frames,
        extra_receipts,
        abstained,
        black_frames,
        catalog_len
    );
    if let Some(store) = store.as_ref() {
        println!("profile: {} rows", store.count()?);
    }
    println!(
        "latency: mean {:.2} ms · p50 {:.2} ms · p95 {:.2} ms · p99 {:.2} ms · {} frame(s)",
        latency.mean,
        latency.p50,
        latency.p95,
        latency.p99,
        timings.len()
    );
    if let Some(value) = memory {
        println!(
            "memory: peak private {:.1} MB · peak working set {:.1} MB",
            value.peak_private_bytes as f64 / (1024.0 * 1024.0),
            value.peak_working_set as f64 / (1024.0 * 1024.0)
        );
    }
    if let Some(score) = &score {
        println!(
            "score: correct {} · missed {} · extra {} · expected {} · accuracy {:.2}% · precision {:.2}% · recall {:.2}%",
            score.correct,
            score.missed,
            score.extra,
            score.expected(),
            score.accuracy() * 100.0,
            score.precision() * 100.0,
            score.recall() * 100.0,
        );
        if let Some(gate) = &gate {
            if gate.passed {
                println!("gate: PASS (300+ labelled events, accuracy ≥99.7%)");
            } else {
                println!("gate: FAIL ({})", gate.reasons.join("; "));
                bail!("accuracy gate not met");
            }
        }
    }
    Ok(())
}

#[derive(Debug, Default, Clone)]
struct Score {
    correct: usize,
    missed: usize,
    extra: usize,
}

impl Score {
    fn expected(&self) -> usize {
        self.correct + self.missed
    }

    fn total(&self) -> usize {
        self.correct + self.missed + self.extra
    }

    fn accuracy(&self) -> f64 {
        if self.total() == 0 {
            1.0
        } else {
            self.correct as f64 / self.total() as f64
        }
    }

    fn precision(&self) -> f64 {
        if self.correct + self.extra == 0 {
            1.0
        } else {
            self.correct as f64 / (self.correct + self.extra) as f64
        }
    }

    fn recall(&self) -> f64 {
        if self.expected() == 0 {
            1.0
        } else {
            self.correct as f64 / self.expected() as f64
        }
    }

    /// The repository gate: at least 300 labelled events, no false accepts,
    /// and ≥99.7 % exact accuracy over correct + missed + extra.
    fn gate(&self) -> GateReport {
        let mut reasons = Vec::new();
        if self.expected() < GATE_EVENTS {
            reasons.push(format!(
                "{} labelled event(s), need {GATE_EVENTS}",
                self.expected()
            ));
        }
        if self.extra > 0 {
            reasons.push(format!("{} false accept(s); the gate allows 0", self.extra));
        }
        if self.accuracy() + f64::EPSILON < GATE_ACCURACY {
            reasons.push(format!(
                "accuracy {:.2}% below {:.1}%",
                self.accuracy() * 100.0,
                GATE_ACCURACY * 100.0
            ));
        }
        GateReport {
            required_events: GATE_EVENTS,
            minimum_accuracy: GATE_ACCURACY,
            passed: reasons.is_empty(),
            reasons,
        }
    }
}

#[derive(Debug, Serialize)]
struct GateReport {
    required_events: usize,
    minimum_accuracy: f64,
    passed: bool,
    reasons: Vec<String>,
}

#[derive(Debug, Serialize)]
struct ScoreReport {
    correct: usize,
    missed: usize,
    extra: usize,
    expected: usize,
    accuracy: f64,
    precision: f64,
    recall: f64,
}

impl From<&Score> for ScoreReport {
    fn from(score: &Score) -> Self {
        Self {
            correct: score.correct,
            missed: score.missed,
            extra: score.extra,
            expected: score.expected(),
            accuracy: score.accuracy(),
            precision: score.precision(),
            recall: score.recall(),
        }
    }
}

#[derive(Debug, Serialize)]
struct ReplayReport {
    frames: usize,
    events: usize,
    ocr_passes: usize,
    ambiguous_frames: usize,
    extra_receipts: usize,
    abstained: usize,
    black_frames: usize,
    catalog: usize,
    latency: Latency,
    peak_private_bytes: Option<u64>,
    peak_working_set_bytes: Option<u64>,
    score: Option<ScoreReport>,
    gate: Option<GateReport>,
}

fn score(labels: &LabelsFile, emitted: &[Vec<ItemEvent>]) -> Score {
    let mut score = Score::default();
    let mut pending: HashMap<(String, u32), VecDeque<usize>> = HashMap::new();
    // A frame may be captured just before its event is counted; two frames of
    // lag matches the recorder's contract without excusing a late invention.
    let lag = 2usize;
    for (index, frame) in labels.frames.iter().enumerate() {
        for queue in pending.values_mut() {
            while queue.front().is_some_and(|seen| *seen + lag < index) {
                queue.pop_front();
                score.missed += 1;
            }
        }
        if let Some(events) = &frame.events {
            for event in events {
                pending
                    .entry((event.item.clone(), event.quantity))
                    .or_default()
                    .push_back(index);
            }
        }
        for event in emitted.get(index).into_iter().flatten() {
            let key = (event.item.clone(), event.quantity);
            match pending.get_mut(&key) {
                Some(queue) if !queue.is_empty() => {
                    queue.pop_front();
                    score.correct += 1;
                }
                _ => score.extra += 1,
            }
        }
    }
    score.missed += pending.values().map(VecDeque::len).sum::<usize>();
    score
}

pub fn frame_files(frames: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in
        std::fs::read_dir(frames).with_context(|| format!("read frames {}", frames.display()))?
    {
        let path = entry?.path();
        let supported = path
            .extension()
            .and_then(|value| value.to_str())
            .map(|value| matches!(value.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg"))
            .unwrap_or(false);
        if path.is_file() && supported {
            files.push(path);
        }
    }
    files.sort();
    if files.is_empty() {
        bail!("no PNG/JPEG frames in {}", frames.display());
    }
    Ok(files)
}

fn environment(runtime: Option<&Path>) -> Result<Environment> {
    crate::assets::environment_from(runtime)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_needs_300_events_and_no_false_accepts() {
        let mut score = Score {
            correct: 300,
            missed: 0,
            extra: 0,
        };
        assert!(score.gate().passed);
        score.extra = 1;
        assert!(!score.gate().passed, "one false accept fails the gate");
        score.extra = 0;
        score.correct = 299;
        score.missed = 1;
        assert!(!score.gate().passed, "300 events at 99.67% is below 99.7%");
        score.correct = 997;
        score.missed = 3;
        assert!(score.gate().passed);
    }

    #[test]
    fn a_gate_failure_names_every_reason() {
        let score = Score {
            correct: 10,
            missed: 1,
            extra: 1,
        };
        let gate = score.gate();
        assert!(!gate.passed);
        assert_eq!(gate.reasons.len(), 3, "{:?}", gate.reasons);
        assert!(gate.reasons[0].contains("11 labelled event(s)"));
        assert!(gate.reasons[1].contains("1 false accept(s)"));
        assert!(gate.reasons[2].contains("below 99.7%"));
    }

    #[test]
    fn a_large_clean_corpus_passes_with_no_reasons() {
        let score = Score {
            correct: 300,
            missed: 0,
            extra: 0,
        };
        let gate = score.gate();
        assert!(gate.passed);
        assert!(gate.reasons.is_empty());
    }
}
