//! `vision record`: capture changed loot-panel frames without OCR.
//!
//! The result is a small, reviewable corpus: `frames/*.png`, `recording.json`
//! with exact geometry and `labels.json` with `null` for every unreviewed frame.

use crate::baseline::EmptyBaseline;
use crate::live::{LiveSetup, LiveTick};
use crate::recording::Recorder;
use anyhow::{Result, bail};
use std::io::{IsTerminal, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use vision_capture::rect::Rect;
use vision_pipeline::{FeedKind, detect_bands};
use vision_store::{Profile, ProfileLock};

pub struct RecordArgs {
    pub profile: Profile,
    pub feed: FeedKind,
    pub area: Option<Rect>,
    pub out: PathBuf,
    pub interval: Duration,
    pub duration: Duration,
    pub scan: Duration,
    pub require_foreground: bool,
    pub require_empty: bool,
}

pub fn run(args: RecordArgs) -> Result<usize> {
    if args.duration.as_secs_f64() < 1.0 {
        bail!("--seconds must be at least 1");
    }
    if !vision_capture::windows::lower_process_priority() {
        eprintln!("warning: could not set below-normal process priority");
    }
    args.profile.ensure()?;
    let _lock = ProfileLock::acquire(&args.profile.root)?;
    let mut setup = LiveSetup::open(args.feed, args.area, args.require_foreground)?;
    let mut recorder = Recorder::start(
        &args.out,
        args.feed,
        &setup.window,
        setup.region,
        setup.layout.as_ref(),
        args.interval,
    )?;

    println!(
        "BDO Vision engine {} · recording changed frames (no OCR)",
        env!("CARGO_PKG_VERSION")
    );
    println!(
        "reading   {} · {}",
        setup.area.label(),
        setup.area_description()
    );
    println!("window    {}", setup.window.describe());
    println!("output    {}", recorder.folder().display());
    println!(
        "capture   changed frames only · at most one every {} ms",
        args.interval.as_millis()
    );
    if args.require_empty {
        println!(
            "baseline  waiting for two empty loot panels (clear the feed in game, or pass --allow-nonempty)"
        );
    }
    println!(
        "stop      after {:.0} s or Ctrl+C",
        args.duration.as_secs_f64()
    );

    let stop = Arc::new(AtomicBool::new(false));
    {
        let stop = Arc::clone(&stop);
        if let Err(error) = ctrlc::set_handler(move || stop.store(true, Ordering::SeqCst)) {
            eprintln!("warning: Ctrl+C handler unavailable ({error})");
        }
    }

    let started = Instant::now();
    let tty = std::io::stdout().is_terminal();
    let mut frames = 0usize;
    let mut baseline = EmptyBaseline::new(args.require_empty);
    let mut paused: Option<vision_capture::windows::Readiness> = None;
    let mut last_status = Instant::now();

    while !stop.load(Ordering::Relaxed) && started.elapsed() < args.duration {
        let tick_start = Instant::now();
        if let Some(message) = setup.maybe_refresh_region() {
            clear_status(tty);
            println!("{message}");
        }
        match setup.tick() {
            Ok(LiveTick::Closed) => {
                clear_status(tty);
                println!("the BDO window closed; recording stopped");
                break;
            }
            Ok(LiveTick::Paused(state)) => {
                baseline.reset();
                if paused != Some(state) {
                    clear_status(tty);
                    println!("paused: {}", state.message());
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
                paused = None;
                if frame.quality.is_black() || frame.quality.is_flat() {
                    baseline.reset();
                    continue;
                }
                let crop = setup.region.crop(&frame.image)?;
                if !baseline.is_ready() {
                    if baseline.observe(detect_bands(&crop, 24).is_empty()) {
                        if recorder.observe(&crop, frame.captured_at)? {
                            frames += 1;
                        }
                        recorder.confirm_empty_baseline()?;
                        clear_status(tty);
                        println!("baseline  two empty scans confirmed · recording starts");
                    }
                    continue;
                }
                if recorder.observe(&crop, frame.captured_at)? {
                    frames += 1;
                }
            }
            Err(error) => return Err(error),
        }
        if last_status.elapsed() >= Duration::from_millis(500) {
            last_status = Instant::now();
            if tty {
                print!(
                    "\rrecording · {frames} changed frame{} · {:.0}s   ",
                    if frames == 1 { "" } else { "s" },
                    started.elapsed().as_secs_f64()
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
    recorder.finish()?;
    if !baseline.is_ready() {
        println!(
            "recorded: no baseline · two empty panels were not confirmed; clear the loot feed or pass --allow-nonempty"
        );
        return Ok(frames);
    }
    println!(
        "recorded: {} changed frame{} · {:.1} s · {}",
        frames,
        if frames == 1 { "" } else { "s" },
        started.elapsed().as_secs_f64(),
        recorder.folder().display()
    );
    println!(
        "next: review {}/labels.json (null = unreviewed, [] = reviewed with no new events)",
        recorder.folder().display()
    );
    Ok(frames)
}

fn clear_status(tty: bool) {
    if tty {
        print!("\r{}\r", " ".repeat(100));
        let _ = std::io::stdout().flush();
    }
}
