//! `vision capture`: the live reader.
//!
//! One process, one verified window, one lock. The first frame is a baseline,
//! unchanged rows skip OCR, and the profile is backed up before the first write.

use crate::assets::{environment, find_models, load_catalog};
use crate::baseline::EmptyBaseline;
use crate::live::{LiveSetup, LiveTick};
use crate::loot_control::LootControl;
use crate::recording::Recorder;
use anyhow::{Context, Result, bail};
use chrono::{DateTime, Local, SecondsFormat, Utc};
use serde::Serialize;
use std::io::{IsTerminal, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use vision_core::EventKind;
use vision_ocr::{Dictionary, WindowsOcr};
use vision_pipeline::{FeedKind, FeedPipeline, detect_bands, timed};
use vision_store::{Profile, ProfileLock, Store};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bands {
    /// Find text rows by their ink, independent of font size.
    Ink,
    /// Cut the area into equal rows.
    Equal,
}

pub struct CaptureArgs {
    pub profile: Profile,
    pub feed: FeedKind,
    pub area: Option<vision_capture::rect::Rect>,
    pub bands: Bands,
    pub rows: usize,
    pub duration: Option<Duration>,
    pub scan: Duration,
    pub require_foreground: bool,
    pub record: Option<PathBuf>,
    pub record_interval: Duration,
    pub allow_nonempty: bool,
    pub session: String,
    pub dry_run: bool,
    pub models_dir: Option<String>,
    pub model: Option<String>,
    pub dict: Option<String>,
    pub runtime: Option<String>,
    pub catalog: Option<String>,
    pub verbose: bool,
    pub json: bool,
    /// Desktop scheduling controls. The CLI leaves this empty.
    pub control: Option<Arc<LootControl>>,
    /// The bridge already owns the profile lock when this is false.
    pub owns_lock: bool,
    /// Give unresolved receipt rows one bounded Windows OCR second read.
    pub tier2: bool,
}

#[derive(Debug, Serialize)]
pub struct Summary {
    pub seconds: f64,
    pub frames: usize,
    pub events: usize,
    pub ocr_passes: usize,
    pub ambiguous_frames: usize,
    pub extra_receipts: usize,
    pub black_frames: usize,
    pub mean_ms: f64,
    pub p95_ms: f64,
    pub events_per_minute: f64,
    pub tier2_escalated: usize,
    pub tier2_held: usize,
    pub dry_run: bool,
    pub ledger_rows: Option<i64>,
    pub recording: Option<PathBuf>,
}

pub fn run(args: CaptureArgs) -> Result<Summary> {
    if args
        .duration
        .is_some_and(|duration| duration.as_secs_f64() < 1.0)
    {
        bail!("--seconds must be at least 1");
    }
    // A dry run must not create or lock a profile it is only reading. A real
    // run owns the profile before it loads models or opens the window.
    if !vision_capture::windows::lower_process_priority() {
        eprintln!("warning: could not set below-normal process priority");
    }
    let _lock = if args.dry_run || !args.owns_lock {
        None
    } else {
        args.profile.ensure()?;
        Some(ProfileLock::acquire(&args.profile.root)?)
    };

    let model_files = find_models(
        &args.profile,
        args.models_dir.as_deref(),
        args.model.as_deref(),
        args.dict.as_deref(),
        args.runtime.as_deref(),
    )?;
    let loaded_catalog = load_catalog(&args.profile, args.catalog.as_deref())?;
    let environment = environment(&model_files)?;
    let mut session = crate::assets::session(&environment, &model_files.model)?;
    let dict = Dictionary::from_lines(
        &std::fs::read_to_string(&model_files.dict)
            .with_context(|| format!("read dictionary {}", model_files.dict.display()))?,
    );

    let mut setup = LiveSetup::open(args.feed, args.area, args.require_foreground)?;
    if args.bands == Bands::Equal {
        vision_pipeline::validate_rows(setup.region.height, args.rows.max(1))?;
    }
    let backup = if args.dry_run {
        None
    } else {
        args.profile.backup_before_write("capture")?
    };
    let mut store = if args.dry_run {
        None
    } else {
        Some(Store::open(args.profile.ledger()).context("open profile ledger")?)
    };
    let starting_rows = store.as_ref().map(Store::count).transpose()?;

    let mut recorder = match &args.record {
        Some(folder) => Some(Recorder::start(
            folder,
            args.feed,
            &setup.window,
            setup.region,
            setup.layout.as_ref(),
            args.record_interval,
        )?),
        None => None,
    };

    let mut baseline = EmptyBaseline::new(recorder.is_some() && !args.allow_nonempty);

    if !args.json {
        println!(
            "BDO Vision engine {} · read-only live capture",
            env!("CARGO_PKG_VERSION")
        );
        println!(
            "reading   {} · {}",
            setup.area.label(),
            setup.area_description()
        );
        println!("window    {}", setup.window.describe());
        println!("models    {}", model_files.describe());
        println!(
            "catalog   {} names · {}",
            loaded_catalog.catalog.len(),
            loaded_catalog.source
        );
        println!(
            "profile   {}{}",
            args.profile.ledger().display(),
            starting_rows
                .map(|rows| format!(" · {rows} rows"))
                .unwrap_or_default()
        );
        if let Some(folder) = &backup {
            println!("backup    {}", folder.display());
        }
        if let Some(recorder) = &recorder {
            println!("recording {}", recorder.folder().display());
        }
        if args.dry_run {
            println!("mode      dry run · events are printed, never written");
        }
        println!(
            "stop      {}",
            if args.duration.is_some() {
                "when --seconds elapses or Ctrl+C"
            } else {
                "Ctrl+C"
            }
        );
    }

    let stop = Arc::new(AtomicBool::new(false));
    {
        let stop = Arc::clone(&stop);
        if let Err(error) = ctrlc::set_handler(move || stop.store(true, Ordering::SeqCst)) {
            eprintln!(
                "warning: Ctrl+C handler unavailable ({error}); use the console close button"
            );
        }
    }

    let mut pipeline = FeedPipeline::with_kind(args.rows.max(1), args.feed, loaded_catalog.catalog);
    let mut tier2 = args.tier2.then(WindowsOcr::new);
    let control = args.control.clone();
    let mut last_control = control.as_ref().map(|control| control.state());
    // Reset evidence once when scheduling turns capture off. A stop must not
    // leave a stale baseline that counts rows added while capture was stopped.
    let mut control_was_scanning = true;
    let started = Instant::now();
    let mut frames = 0usize;
    let mut events = 0usize;
    let mut ocr_passes = 0usize;
    let mut ambiguous_frames = 0usize;
    let mut extra_receipts = 0usize;
    let mut tier2_escalated = 0usize;
    let mut tier2_held = 0usize;
    let mut black_frames = 0usize;
    let mut timings: Vec<f64> = Vec::new();
    let mut paused: Option<vision_capture::windows::Readiness> = None;
    let mut last_status = Instant::now();
    // Machine-readable output owns stdout. Even in a terminal, status and
    // progress must not write carriage returns or prose into the JSON stream.
    let tty = !args.json && std::io::stdout().is_terminal();
    let mut closed = false;

    while !stop.load(Ordering::Relaxed) {
        if control
            .as_ref()
            .is_some_and(|control| control.is_shutdown())
        {
            break;
        }
        if args
            .duration
            .is_some_and(|limit| started.elapsed() >= limit)
        {
            break;
        }
        if let Some(control) = control.as_ref() {
            let state = control.state();
            if last_control != Some(state) {
                last_control = Some(state);
                clear_status(tty);
                status(
                    args.json,
                    &format!(
                        "loot capture {} · the profile lock stays owned",
                        state.label()
                    ),
                );
            }
            if !control.should_scan() {
                if control_was_scanning {
                    pipeline.reset();
                    baseline.reset();
                    control_was_scanning = false;
                }
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            control_was_scanning = true;
        }
        let tick_start = Instant::now();
        if let Some(message) = setup.maybe_refresh_region() {
            clear_status(tty);
            status(args.json, &message);
        }
        match setup.tick() {
            Ok(LiveTick::Closed) => {
                closed = true;
                clear_status(tty);
                status(args.json, "the BDO window closed; capture stopped");
                break;
            }
            Ok(LiveTick::Paused(state)) => {
                baseline.reset();
                if paused != Some(state) {
                    clear_status(tty);
                    status(args.json, &format!("paused: {}", state.message()));
                    paused = Some(state);
                }
                std::thread::sleep(Duration::from_millis(120));
                continue;
            }
            Ok(LiveTick::Idle) => {
                // No new frame is not a failed scan; an idle tick must not break
                // two consecutive clean frames.
                paused = None;
            }
            Ok(LiveTick::Frame(frame)) => {
                if paused.take().is_some() {
                    clear_status(tty);
                    status(args.json, "resumed");
                }
                frames += 1;
                if frame.quality.is_black() || frame.quality.is_flat() {
                    black_frames += 1;
                    baseline.reset();
                    continue;
                }
                let crop = setup.region.crop(&frame.image).with_context(|| {
                    format!(
                        "capture area {} no longer fits the {}×{} frame",
                        setup.region,
                        frame.image.width(),
                        frame.image.height()
                    )
                })?;
                // A saved-layout refresh can move the panel and shrink it after
                // the one-time check; revalidate against the region actually used.
                if args.bands == Bands::Equal {
                    vision_pipeline::validate_rows(crop.height(), args.rows.max(1))?;
                }
                if let Some(recorder) = recorder.as_mut() {
                    if baseline.is_ready() {
                        recorder.observe(&crop, frame.captured_at)?;
                    } else if baseline.observe(detect_bands(&crop, 24).is_empty()) {
                        recorder.observe(&crop, frame.captured_at)?;
                        recorder.confirm_empty_baseline()?;
                        clear_status(tty);
                        status(
                            args.json,
                            "baseline  two empty scans confirmed · recording starts",
                        );
                    }
                }
                let now_ms = frame
                    .captured_at
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as u64;
                let (outcome, ms) = timed(|| match args.bands {
                    // Equal rows are fingerprinted in place; only dirty rows are
                    // cropped for the recognizer. Ink bands are already crops.
                    Bands::Equal => match tier2.as_mut() {
                        Some(reader) => pipeline.process_frame_with(
                            &mut session,
                            &dict,
                            &crop,
                            now_ms,
                            Some(reader),
                        ),
                        None => pipeline.process_frame(&mut session, &dict, &crop),
                    },
                    Bands::Ink => match tier2.as_mut() {
                        Some(reader) => pipeline.process_ink_with(
                            &mut session,
                            &dict,
                            &crop,
                            24,
                            now_ms,
                            Some(reader),
                        ),
                        None => pipeline.process_ink(&mut session, &dict, &crop, 24),
                    },
                });
                let outcome = outcome.context("read the loot panel")?;
                timings.push(ms);
                ocr_passes += outcome.recognized;
                ambiguous_frames += usize::from(outcome.ambiguous);
                extra_receipts += outcome.extra_receipts;
                tier2_escalated += outcome.escalated;
                tier2_held += outcome.held;
                if outcome.ambiguous {
                    clear_status(tty);
                    status(
                        args.json,
                        "no safe scrolling overlap; this frame counted nothing",
                    );
                }
                if outcome.extra_receipts > 0 {
                    clear_status(tty);
                    status(
                        args.json,
                        &format!(
                            "{} extra receipt(s) in one band were not counted",
                            outcome.extra_receipts
                        ),
                    );
                }
                let captured: DateTime<Local> = frame.captured_at.into();
                for (index, event) in outcome.events.iter().enumerate() {
                    // A tier-2 confirmation carries the first sighting, not the
                    // second frame that corroborated it.
                    let at = outcome
                        .event_at_ms
                        .get(index)
                        .copied()
                        .flatten()
                        .and_then(|ms| DateTime::<Utc>::from_timestamp_millis(ms as i64))
                        .map(|value| value.with_timezone(&Local))
                        .unwrap_or(captured);
                    let stamp = at.to_rfc3339_opts(SecondsFormat::Millis, false);
                    if let Some(store) = store.as_mut() {
                        store
                            .add(
                                &event.item,
                                i64::from(event.quantity),
                                "OCR",
                                &args.session,
                                kind_label(event.kind),
                                Some(&stamp),
                            )
                            .context("write the event to the profile")?;
                    }
                    events += 1;
                    clear_status(tty);
                    if args.json {
                        println!(
                            "{}",
                            serde_json::json!({
                                "event": "drop", "at": stamp, "item": event.item,
                                "quantity": event.quantity, "kind": kind_label(event.kind)
                            })
                        );
                    } else {
                        println!(
                            "{}  {} x{}",
                            at.format("%H:%M:%S"),
                            event.item,
                            event.quantity
                        );
                    }
                }
                if args.verbose && !args.json {
                    let rows = outcome
                        .items
                        .iter()
                        .map(|item| item.as_deref().unwrap_or("·"))
                        .collect::<Vec<_>>()
                        .join(" | ");
                    clear_status(tty);
                    println!(
                        "frame {frames} bands {} ocr {} events {} {ms:.1} ms [{rows}]",
                        outcome.bands,
                        outcome.recognized,
                        outcome.events.len()
                    );
                }
            }
            Err(error) => return Err(error),
        }

        if last_status.elapsed() >= Duration::from_millis(500) {
            last_status = Instant::now();
            if tty {
                let elapsed = started.elapsed().as_secs_f64().max(0.001);
                let mean = timings.iter().sum::<f64>() / timings.len().max(1) as f64;
                print!(
                    "\rreading · {events} events · {ocr_passes} OCR · {mean:.1} ms · {:.1} fps   ",
                    frames as f64 / elapsed
                );
                let _ = std::io::stdout().flush();
            }
        }
        let elapsed = tick_start.elapsed();
        if elapsed < args.scan {
            std::thread::sleep(args.scan - elapsed);
        }
    }
    clear_status(tty);
    if closed && let Some(control) = &control {
        // The capture thread is gone. Do not leave the native control showing
        // Running and offering a Pause that can never scan again.
        control.fail();
    }

    let elapsed = started.elapsed();
    let mean_ms = if timings.is_empty() {
        0.0
    } else {
        timings.iter().sum::<f64>() / timings.len() as f64
    };
    let p95_ms = crate::stats::percentile(&timings, 0.95);
    let summary = Summary {
        seconds: elapsed.as_secs_f64(),
        frames,
        events,
        ocr_passes,
        ambiguous_frames,
        extra_receipts,
        black_frames,
        mean_ms,
        p95_ms,
        events_per_minute: if elapsed.as_secs_f64() > 0.0 {
            events as f64 / elapsed.as_secs_f64() * 60.0
        } else {
            0.0
        },
        tier2_escalated,
        tier2_held,
        dry_run: args.dry_run,
        ledger_rows: store.as_ref().map(Store::count).transpose()?,
        recording: recorder
            .as_ref()
            .map(|recorder| recorder.folder().to_path_buf()),
    };
    if let Some(recorder) = &recorder {
        recorder.finish()?;
        if !baseline.is_ready() {
            status(
                args.json,
                "recording: no baseline · two empty panels were not confirmed; clear the loot feed or pass --allow-nonempty",
            );
        }
    }
    if args.json {
        println!("{}", serde_json::json!({ "summary": summary }));
    } else {
        println!(
            "capture: {:.1} s · {} frames · {} new drop{} · {} OCR · {:.1} ms mean / {:.1} ms p95{}",
            summary.seconds,
            summary.frames,
            summary.events,
            if summary.events == 1 { "" } else { "s" },
            summary.ocr_passes,
            summary.mean_ms,
            summary.p95_ms,
            if closed { " · window closed" } else { "" }
        );
        if summary.ambiguous_frames > 0 || summary.black_frames > 0 {
            println!(
                "warnings: {} ambiguous frame(s) counted nothing · {} black frame(s) skipped",
                summary.ambiguous_frames, summary.black_frames
            );
        }
        if summary.tier2_escalated > 0 || summary.tier2_held > 0 {
            println!(
                "tier 2: {} confirmed second read(s) · {} row(s) waiting for a second frame",
                summary.tier2_escalated, summary.tier2_held
            );
        }
        if let Some(rows) = summary.ledger_rows {
            println!("profile: {rows} rows · {}", args.profile.ledger().display());
        }
        if let Some(folder) = &summary.recording {
            println!(
                "recording: {} · {} frame(s) · review labels.json",
                folder.display(),
                recorder.as_ref().map(Recorder::frame_count).unwrap_or(0)
            );
        }
    }
    Ok(summary)
}

/// Diagnostics go to stderr when stdout is a JSON stream.
fn status(json: bool, message: &str) {
    if json {
        eprintln!("{message}");
    } else {
        println!("{message}");
    }
}

fn clear_status(tty: bool) {
    if tty {
        print!("\r{}\r", " ".repeat(110));
        let _ = std::io::stdout().flush();
    }
}

pub fn kind_label(kind: EventKind) -> &'static str {
    match kind {
        EventKind::Drop => "Drop",
        EventKind::RareDrop => "Rare drop",
        EventKind::Crafted => "Crafted",
    }
}
