//! `vision bridge --tool-reader` — the live P5 durability producer.
//!
//! The reader captures the verified BDO client with Windows.Graphics.Capture,
//! finds bounded tool-label lines, and runs the shipped PP-OCRv6 recognizer.
//! A reading exists only when two independently captured frames agree on one
//! tool label and capacity. Every miss updates `/tool-reader` with an explicit
//! unknown/stale stage and never calls `publish_reading`; the legacy
//! `/durability` payload therefore keeps its last verified value.

use crate::assets::{SessionTuning, environment, find_models, session_with};
use crate::live::{LiveSetup, LiveTick};
use anyhow::{Context, Result, bail};
use image::RgbImage;
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use vision_bridge::{Bridge, Reading};
use vision_capture::rect::Rect;
use vision_ocr::Dictionary;
use vision_pipeline::{LINE_WIDTH, detect_bands, recognize_lines, resize_line};
use vision_store::Profile;
use vision_tools::{
    FrameObservation, ScanDecision, ToolCandidate, ToolTracker, VerifiedReading, segment_band,
};

/// A normal BDO HUD has far fewer text runs. Reaching either bound makes the
/// frame explicitly untrustworthy rather than silently dropping candidates.
const MAX_BANDS: usize = 96;
const MAX_SEGMENTS: usize = 128;
const MAX_BAND_HEIGHT: u32 = 120;
/// Recognition is below normal priority, but it must not monopolise a core for
/// a whole scan interval on a pathological frame. Reaching this budget makes
/// the frame explicitly truncated, never partially trusted.
const MAX_FRAME_OCR_SECONDS: f64 = 0.9;
const OCR_CHUNK: usize = 16;

pub struct ToolReaderArgs {
    pub profile: Profile,
    pub region: Option<Rect>,
    pub interval: Duration,
    pub confirm: Duration,
    pub require_foreground: bool,
    pub models_dir: Option<String>,
    pub model: Option<String>,
    pub dict: Option<String>,
    pub runtime: Option<String>,
    /// Drop the ONNX CPU arena. It cuts steady private memory by about 60 %
    /// and costs about 35 % per recognised row; see `vision bench --no-arena`.
    pub low_memory: bool,
}

struct ToolOcr {
    session: ort::session::Session,
    dict: Dictionary,
}

impl ToolOcr {
    fn load(args: &ToolReaderArgs) -> Result<(Self, String)> {
        let files = find_models(
            &args.profile,
            args.models_dir.as_deref(),
            args.model.as_deref(),
            args.dict.as_deref(),
            args.runtime.as_deref(),
        )?;
        let description = files.describe();
        let environment = environment(&files)?;
        let session = session_with(
            &environment,
            &files.model,
            SessionTuning {
                cpu_arena: !args.low_memory,
            },
        )?;
        let dict = Dictionary::from_lines(
            &std::fs::read_to_string(&files.dict)
                .with_context(|| format!("read dictionary {}", files.dict.display()))?,
        );
        Ok((Self { session, dict }, description))
    }

    /// One frame to one bounded observation. The line count and OCR work are
    /// capped before the recognizer runs, and the images are dropped at return.
    fn observe(&mut self, frame: &RgbImage) -> Result<(FrameObservation, usize)> {
        let deadline = Instant::now() + Duration::from_secs_f64(MAX_FRAME_OCR_SECONDS);
        let bands = detect_bands(frame, MAX_BANDS + 1);
        let mut truncated = bands.len() > MAX_BANDS;
        let mut lines = Vec::new();
        for band in bands.iter().take(MAX_BANDS) {
            if Instant::now() >= deadline {
                truncated = true;
                break;
            }
            if band.height() < 8 || band.height() > MAX_BAND_HEIGHT {
                continue;
            }
            let remaining = MAX_SEGMENTS.saturating_sub(lines.len());
            if remaining == 0 {
                truncated = true;
                break;
            }
            let segments = segment_band(band, remaining);
            truncated |= segments.truncated;
            for segment in segments.images {
                lines.push(resize_line(&segment, LINE_WIDTH));
                if lines.len() >= MAX_SEGMENTS {
                    truncated = true;
                    break;
                }
            }
            if lines.len() >= MAX_SEGMENTS {
                break;
            }
        }
        if truncated {
            return Ok((FrameObservation::from_lines_with(Vec::new(), true), 0));
        }
        let mut texts = Vec::with_capacity(lines.len());
        for chunk in lines.chunks(OCR_CHUNK) {
            if Instant::now() >= deadline {
                let calls = texts.len();
                return Ok((FrameObservation::from_lines_with(texts, true), calls));
            }
            texts.extend(recognize_lines(&mut self.session, &self.dict, chunk)?);
        }
        let calls = texts.len();
        Ok((FrameObservation::from_lines_with(texts, false), calls))
    }
}

struct Published {
    session_id: String,
    current: i64,
    maximum: i64,
    at: Instant,
}

pub fn run(
    bridge: &Bridge,
    args: ToolReaderArgs,
    running: &AtomicBool,
    seconds_per_craft: f64,
) -> Result<()> {
    if !seconds_per_craft.is_finite() {
        bail!("seconds_per_craft must be finite");
    }
    if !vision_capture::windows::lower_process_priority() {
        eprintln!("tool reader: warning: could not set below-normal process priority");
    }
    let (mut ocr, models) = ToolOcr::load(&args)?;

    println!("tool reader:  {models}");
    println!(
        "tool reader:  two-frame confirmation {:.1}s · scan interval {:.1}s · {}",
        args.confirm.as_secs_f64(),
        args.interval.as_secs_f64(),
        if args.require_foreground {
            "BDO must stay in front"
        } else {
            "background capture explicitly enabled"
        }
    );
    if let Some(region) = args.region {
        println!("tool reader:  explicit region {region}");
    } else {
        println!("tool reader:  full BDO client · show the active tool label");
    }
    if !args.require_foreground {
        println!(
            "tool reader:  warning: BDO may be covered; only a visible, unobscured client can be read"
        );
    }

    let mut tracker = ToolTracker::new();
    let mut status = ToolStatus::new();
    let mut setup: Option<LiveSetup> = None;
    let mut last_published: Option<Published> = None;
    let mut next_scan = Instant::now();
    let mut printed_stage = String::new();

    while running.load(Ordering::Relaxed) {
        let now = Instant::now();
        if now < next_scan {
            sleep_interruptibly(running, (next_scan - now).min(Duration::from_millis(100)));
            continue;
        }
        let started = Instant::now();
        let outcome = scan_pair(&mut setup, &mut ocr, &args);
        match outcome {
            PairOutcome::Ready {
                before,
                after,
                elapsed,
                captured_at,
                ocr_calls,
            } => {
                let decision = tracker.evaluate(&before, &after, elapsed, args.region.is_some());
                status.record_scan(ocr_calls, started.elapsed().as_secs_f64());
                match decision {
                    ScanDecision::Verified(reading) => {
                        if should_publish(last_published.as_ref(), &reading, now) {
                            match publish(bridge, &reading, captured_at, seconds_per_craft) {
                                Ok(payload) => {
                                    status.verified(&reading, captured_at);
                                    last_published = Some(Published {
                                        session_id: reading.session_id.clone(),
                                        current: reading.candidate.current,
                                        maximum: reading.candidate.maximum,
                                        at: now,
                                    });
                                    println!(
                                        "tool reader:  verified {} {}/{} · signal {}{}",
                                        reading.candidate.family.label(),
                                        reading.candidate.current,
                                        reading.candidate.maximum,
                                        payload.get("signal").and_then(Value::as_u64).unwrap_or(0),
                                        if reading.use_confirmed {
                                            " · use confirmed"
                                        } else {
                                            ""
                                        }
                                    );
                                }
                                Err(error) => {
                                    eprintln!("tool reader: publish failed: {error}");
                                    // Keep the last actually published row; the
                                    // status must not claim a value /durability
                                    // never accepted.
                                    status.unavailable(
                                        "error",
                                        "The verified reading could not be published; retrying.",
                                        None,
                                        None,
                                    );
                                }
                            }
                        } else {
                            status.verified(&reading, captured_at);
                        }
                    }
                    ScanDecision::Unknown { stage, detail } => {
                        status.unknown(
                            stage,
                            detail,
                            before.unreadable_labels.max(after.unreadable_labels),
                            tracker.last_verified(),
                            tracker.last_session(),
                        );
                    }
                }
            }
            PairOutcome::Unavailable { stage, detail } => {
                status.unavailable(
                    stage,
                    detail,
                    tracker.last_verified(),
                    tracker.last_session(),
                );
            }
            PairOutcome::Closed => {
                setup = None;
                status.unavailable(
                    "waiting",
                    "BDO closed; waiting for the verified game window to return.",
                    tracker.last_verified(),
                    tracker.last_session(),
                );
            }
            PairOutcome::Error { detail } => {
                eprintln!("tool reader: {detail}");
                // A capture-session error can leave stale geometry or a dead
                // WGC pool. Reopen on the next attempt rather than repeating
                // the same failure forever.
                setup = None;
                status.unknown(
                    "error",
                    "The tool reader could not complete this scan; retrying.",
                    0,
                    tracker.last_verified(),
                    tracker.last_session(),
                );
            }
        }

        if status.stage != printed_stage {
            printed_stage = status.stage.to_owned();
            println!("tool reader:  {} · {}", status.title(), status.detail);
        }
        if let Err(error) = bridge.update_tool_status(&status.to_map()) {
            eprintln!("tool reader: tool status update failed: {error}");
        }

        // Measure the interval from the end of a scan. A dense frame that took
        // longer than the interval must not immediately start another one.
        next_scan = Instant::now() + args.interval;
    }
    println!("tool reader:  stopped");
    Ok(())
}

enum PairOutcome {
    Ready {
        before: FrameObservation,
        after: FrameObservation,
        elapsed: f64,
        captured_at: f64,
        ocr_calls: usize,
    },
    Unavailable {
        stage: &'static str,
        detail: String,
    },
    Closed,
    Error {
        detail: String,
    },
}

enum FrameWait {
    Frame(vision_capture::windows::CapturedFrame),
    Paused(vision_capture::windows::Readiness),
    Closed,
    Idle,
    Failed(String),
}

fn scan_pair(
    setup: &mut Option<LiveSetup>,
    ocr: &mut ToolOcr,
    args: &ToolReaderArgs,
) -> PairOutcome {
    if setup.is_none() {
        let opened = match args.region {
            Some(region) => LiveSetup::open(
                vision_pipeline::FeedKind::ItemLog,
                Some(region),
                args.require_foreground,
            ),
            None => LiveSetup::open_viewport(args.require_foreground),
        };
        match opened {
            Ok(live) => *setup = Some(live),
            Err(error) => {
                return PairOutcome::Unavailable {
                    stage: "waiting",
                    detail: error.to_string(),
                };
            }
        }
    }
    let live = setup.as_mut().expect("setup was opened above");

    let first = match wait_for_frame(live, Duration::from_secs(3)) {
        FrameWait::Frame(frame) => frame,
        FrameWait::Paused(state) => {
            return PairOutcome::Unavailable {
                stage: "paused",
                detail: state.message().to_owned(),
            };
        }
        FrameWait::Closed => return PairOutcome::Closed,
        FrameWait::Idle => {
            return PairOutcome::Unavailable {
                stage: "waiting",
                detail: "BDO did not present a frame; no capture was taken.".to_owned(),
            };
        }
        FrameWait::Failed(error) => {
            return PairOutcome::Error {
                detail: format!("capture failed: {error}"),
            };
        }
    };
    if first.quality.is_black() || first.quality.is_flat() {
        return PairOutcome::Unavailable {
            stage: "unreadable",
            detail: "The first captured frame was blank; no durability was accepted.".to_owned(),
        };
    }

    // Capture both frames before OCR. Recognition takes long enough that
    // starting it between the captures would make the pair's timestamps drift
    // outside the confirmation window.
    let Some(target) = first.captured_at.checked_add(args.confirm) else {
        return PairOutcome::Error {
            detail: "capture timestamp overflow".to_owned(),
        };
    };
    let deadline = Instant::now() + args.confirm + Duration::from_secs(2);
    let second = loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return PairOutcome::Unavailable {
                stage: "waiting",
                detail: "BDO did not present a second frame in time; no reading was accepted."
                    .to_owned(),
            };
        }
        match wait_for_frame(live, remaining.min(Duration::from_millis(250))) {
            FrameWait::Frame(frame) if frame.captured_at >= target => break frame,
            FrameWait::Frame(_) => continue,
            FrameWait::Paused(state) => {
                return PairOutcome::Unavailable {
                    stage: "paused",
                    detail: state.message().to_owned(),
                };
            }
            FrameWait::Closed => return PairOutcome::Closed,
            FrameWait::Idle => continue,
            FrameWait::Failed(error) => {
                return PairOutcome::Error {
                    detail: format!("capture failed: {error}"),
                };
            }
        }
    };
    if second.quality.is_black() || second.quality.is_flat() {
        return PairOutcome::Unavailable {
            stage: "unreadable",
            detail: "The second captured frame was blank; no durability was accepted.".to_owned(),
        };
    }

    let before_crop = match live.region.crop(&first.image) {
        Ok(crop) => crop,
        Err(error) => {
            return PairOutcome::Unavailable {
                stage: "waiting",
                detail: format!("the tool capture area no longer fits: {error}"),
            };
        }
    };
    let after_crop = match live.region.crop(&second.image) {
        Ok(crop) => crop,
        Err(error) => {
            return PairOutcome::Unavailable {
                stage: "waiting",
                detail: format!("the tool capture area no longer fits: {error}"),
            };
        }
    };
    let (before, calls_before) = match ocr.observe(&before_crop) {
        Ok(value) => value,
        Err(error) => {
            return PairOutcome::Error {
                detail: format!("first-frame OCR failed: {error:#}"),
            };
        }
    };
    let (after, calls_after) = match ocr.observe(&after_crop) {
        Ok(value) => value,
        Err(error) => {
            return PairOutcome::Error {
                detail: format!("second-frame OCR failed: {error:#}"),
            };
        }
    };
    let elapsed = second
        .captured_at
        .duration_since(first.captured_at)
        .map(|duration| duration.as_secs_f64())
        .unwrap_or(0.0);
    PairOutcome::Ready {
        before,
        after,
        elapsed,
        captured_at: unix_seconds(second.captured_at),
        ocr_calls: calls_before + calls_after,
    }
}

fn wait_for_frame(live: &mut LiveSetup, timeout: Duration) -> FrameWait {
    let deadline = Instant::now() + timeout;
    loop {
        match live.tick() {
            Ok(LiveTick::Frame(frame)) => return FrameWait::Frame(frame),
            Ok(LiveTick::Paused(state)) => return FrameWait::Paused(state),
            Ok(LiveTick::Closed) => return FrameWait::Closed,
            Ok(LiveTick::Idle) => {
                if Instant::now() >= deadline {
                    return FrameWait::Idle;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(error) => return FrameWait::Failed(error.to_string()),
        }
    }
}

fn sleep_interruptibly(running: &AtomicBool, duration: Duration) {
    let deadline = Instant::now() + duration;
    while running.load(Ordering::Relaxed) {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        std::thread::sleep(remaining.min(Duration::from_millis(100)));
    }
}

fn unix_seconds(time: SystemTime) -> f64 {
    time.duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs_f64())
        .unwrap_or(0.0)
}

fn publish(
    bridge: &Bridge,
    reading: &VerifiedReading,
    observed_at: f64,
    seconds_per_craft: f64,
) -> Result<Value, String> {
    bridge
        .publish_reading(Reading {
            current: reading.candidate.current,
            maximum: reading.candidate.maximum,
            seconds_per_craft,
            observed_at: Some(observed_at),
            session_id: Some(reading.session_id.clone()),
            source: Some("ocr".to_owned()),
            crafting_loot: None,
            guild_quest: None,
        })
        .map_err(|error| error.to_string())
}

/// Python's `scan_engine.should_publish`: a real change, a new tool session, or
/// a 60-second heartbeat. A static verified frame must not advance `signal` on
/// every scan.
fn should_publish(last: Option<&Published>, reading: &VerifiedReading, now: Instant) -> bool {
    let Some(last) = last else {
        return true;
    };
    last.session_id != reading.session_id
        || last.maximum != reading.candidate.maximum
        || (last.current - reading.candidate.current).abs() >= 2
        || now.duration_since(last.at) >= Duration::from_secs(60)
}

#[derive(Debug, Clone, Serialize)]
struct StatusRow {
    id: String,
    name: String,
    current: i64,
    maximum: i64,
    percent: f64,
    state: String,
    votes: u8,
}

struct ToolStatus {
    stage: &'static str,
    detail: String,
    row: Option<StatusRow>,
    active_id: Option<String>,
    unreadable: usize,
    last_read_at: Option<f64>,
    scans: u64,
    ocr_calls: u64,
    /// Reserved for the Python `/tool-reader` contract. This producer has no
    /// row cache, so it is always zero.
    cache_hits: u64,
    last_seconds: f64,
    revision: u64,
    recent: Vec<Value>,
}

impl ToolStatus {
    fn new() -> Self {
        Self {
            stage: "waiting",
            detail: "Show the cooking or alchemy tool label in BDO. Reading starts automatically."
                .to_owned(),
            row: None,
            active_id: None,
            unreadable: 0,
            last_read_at: None,
            scans: 0,
            ocr_calls: 0,
            cache_hits: 0,
            last_seconds: 0.0,
            revision: 0,
            recent: Vec::new(),
        }
    }

    fn title(&self) -> &'static str {
        match self.stage {
            "waiting" => "Switch to BDO",
            "confirming" => "Confirming the active tool",
            "found" => "Tools found · waiting for use",
            "tracking" => "Active tool confirmed",
            "ambiguous" => "Several tools are changing",
            "paused" => "Capture paused",
            "error" => "Reader will retry",
            "unreadable" => "Tool labels found · durability unclear",
            "absent" => "No tool labels detected",
            _ => "Tool reader",
        }
    }

    fn set_stage(&mut self, stage: &'static str, detail: impl Into<String>) {
        let mut detail = detail.into();
        if detail.len() > 220 {
            detail.truncate(220);
            while !detail.is_char_boundary(detail.len()) {
                detail.pop();
            }
        }
        if self.stage == stage && self.detail == detail {
            return;
        }
        self.stage = stage;
        self.detail = detail;
        self.revision += 1;
        self.recent.push(json!({
            "at": unix_seconds(SystemTime::now()),
            "stage": self.stage,
            "detail": self.detail,
        }));
        if self.recent.len() > 16 {
            self.recent.remove(0);
        }
    }

    fn record_scan(&mut self, ocr_calls: usize, seconds: f64) {
        self.scans += 1;
        self.ocr_calls += ocr_calls as u64;
        self.last_seconds = (seconds * 1000.0).round() / 1000.0;
    }

    fn verified(&mut self, reading: &VerifiedReading, captured_at: f64) {
        let candidate = &reading.candidate;
        self.row = Some(status_row(
            candidate,
            &reading.session_id,
            "Active · verified",
        ));
        self.active_id = Some(reading.session_id.clone());
        self.unreadable = 0;
        self.last_read_at = Some(captured_at);
        self.set_stage(
            "tracking",
            format!(
                "{} · {} / {}",
                candidate.family.label(),
                candidate.current,
                candidate.maximum
            ),
        );
    }

    fn unknown(
        &mut self,
        stage: &'static str,
        detail: impl Into<String>,
        unreadable: usize,
        last: Option<&ToolCandidate>,
        session: Option<&str>,
    ) {
        self.active_id = None;
        self.unreadable = unreadable;
        if let Some(candidate) = last {
            self.row = Some(status_row(
                candidate,
                session.unwrap_or("last-verified"),
                "Last verified · awaiting refresh",
            ));
        } else if let Some(row) = &mut self.row {
            // A refill clears the tracker's accepted candidate, and a publish
            // failure has no newly accepted row. The retained row is history,
            // not an active tool.
            row.state = "Last verified · awaiting refresh".to_owned();
        }
        self.set_stage(stage, detail);
    }

    fn unavailable(
        &mut self,
        stage: &'static str,
        detail: impl Into<String>,
        last: Option<&ToolCandidate>,
        session: Option<&str>,
    ) {
        self.unknown(stage, detail, 0, last, session);
    }

    fn to_map(&self) -> Map<String, Value> {
        let mut map = Map::new();
        map.insert("stage".to_owned(), Value::String(self.stage.to_owned()));
        map.insert("title".to_owned(), Value::String(self.title().to_owned()));
        map.insert("detail".to_owned(), Value::String(self.detail.clone()));
        map.insert(
            "tools".to_owned(),
            self.row
                .as_ref()
                .map(|row| json!([row]))
                .unwrap_or_else(|| json!([])),
        );
        map.insert(
            "active_id".to_owned(),
            self.active_id
                .clone()
                .map(Value::String)
                .unwrap_or(Value::Null),
        );
        map.insert("unreadable".to_owned(), json!(self.unreadable));
        map.insert("last_read_at".to_owned(), json!(self.last_read_at));
        map.insert("scans".to_owned(), json!(self.scans));
        map.insert("ocr_calls".to_owned(), json!(self.ocr_calls));
        map.insert("cache_hits".to_owned(), json!(self.cache_hits));
        map.insert("last_seconds".to_owned(), json!(self.last_seconds));
        map.insert("revision".to_owned(), json!(self.revision));
        map.insert("recent".to_owned(), Value::Array(self.recent.clone()));
        map
    }
}

fn status_row(candidate: &ToolCandidate, id: &str, state: &str) -> StatusRow {
    StatusRow {
        id: id.to_owned(),
        name: candidate.family.label().to_owned(),
        current: candidate.current,
        maximum: candidate.maximum,
        percent: if candidate.maximum > 0 {
            (candidate.current as f64 * 1_000.0 / candidate.maximum as f64).round() / 10.0
        } else {
            0.0
        },
        state: state.to_owned(),
        votes: 2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vision_tools::{ToolCandidate, ToolFamily};

    fn candidate(current: i64, maximum: i64) -> ToolCandidate {
        ToolCandidate {
            family: ToolFamily::Alchemy,
            label: "alchemytool".to_owned(),
            current,
            maximum,
            evidence: String::new(),
        }
    }

    #[test]
    fn a_static_verified_reading_publishes_once_then_on_a_real_change() {
        let reading = VerifiedReading {
            candidate: candidate(2_500, 3_000),
            session_id: "tool-a".to_owned(),
            use_confirmed: true,
            new_session: true,
        };
        let now = Instant::now();
        let published = Published {
            session_id: "tool-a".to_owned(),
            current: 2_500,
            maximum: 3_000,
            at: now,
        };
        assert!(should_publish(None, &reading, now));
        assert!(!should_publish(Some(&published), &reading, now));
        let mut changed = reading.clone();
        changed.candidate.current = 2_498;
        assert!(should_publish(Some(&published), &changed, now));
        let mut one_use = reading.clone();
        one_use.candidate.current = 2_499;
        assert!(
            !should_publish(Some(&published), &one_use, now),
            "the legacy planner uses a two-point change threshold"
        );
        let mut new_tool = reading.clone();
        new_tool.session_id = "tool-b".to_owned();
        assert!(should_publish(Some(&published), &new_tool, now));
    }

    #[test]
    fn the_heartbeat_is_bounded_to_sixty_seconds() {
        let reading = VerifiedReading {
            candidate: candidate(2_500, 3_000),
            session_id: "tool-a".to_owned(),
            use_confirmed: true,
            new_session: true,
        };
        let now = Instant::now();
        let published = Published {
            session_id: "tool-a".to_owned(),
            current: 2_500,
            maximum: 3_000,
            at: now,
        };
        assert!(!should_publish(
            Some(&published),
            &reading,
            now + Duration::from_secs(59)
        ));
        assert!(should_publish(
            Some(&published),
            &reading,
            now + Duration::from_secs(60)
        ));
    }

    #[test]
    fn unknown_status_keeps_the_last_value_but_clears_the_active_identity() {
        let mut status = ToolStatus::new();
        let reading = VerifiedReading {
            candidate: candidate(2_500, 3_000),
            session_id: "tool-a".to_owned(),
            use_confirmed: true,
            new_session: true,
        };
        status.verified(&reading, 100.0);
        assert_eq!(status.active_id.as_deref(), Some("tool-a"));
        status.unknown(
            "unreadable",
            "A visible label was incomplete.",
            1,
            Some(&candidate(2_500, 3_000)),
            Some("tool-a"),
        );
        assert!(status.active_id.is_none());
        assert_eq!(status.stage, "unreadable");
        assert_eq!(status.last_read_at, Some(100.0));
        assert_eq!(status.row.as_ref().unwrap().current, 2_500);
        assert_eq!(
            status.row.as_ref().unwrap().state,
            "Last verified · awaiting refresh"
        );

        // A refill or a failed publish clears the tracker's accepted row. The
        // retained history must not keep claiming the old value is active.
        status.verified(&reading, 200.0);
        status.unknown("confirming", "Durability increased.", 0, None, None);
        assert_eq!(
            status.row.as_ref().unwrap().state,
            "Last verified · awaiting refresh"
        );
        assert_eq!(status.row.as_ref().unwrap().current, 2_500);
        assert!(status.active_id.is_none());
    }

    #[test]
    #[ignore = "requires the gitignored PP-OCRv6 assets in engine/spike/models"]
    fn the_shipped_recognizer_reads_a_verified_tool_pair() {
        use crate::assets::environment;
        use std::path::Path;

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let models = root.join("spike/models");
        for path in [
            models.join("paddle_rec.onnx"),
            models.join("dict.txt"),
            models.join("onnxruntime.dll"),
            root.join("crates/vision-cli/tests/fixtures/tool-label-a.png"),
            root.join("crates/vision-cli/tests/fixtures/tool-label-b.png"),
        ] {
            assert!(path.is_file(), "missing test asset: {}", path.display());
        }
        let environment = environment(&crate::assets::ModelFiles {
            model: models.join("paddle_rec.onnx"),
            dict: models.join("dict.txt"),
            runtime: models.join("onnxruntime.dll"),
        })
        .unwrap();
        let session =
            crate::assets::session(&environment, &models.join("paddle_rec.onnx")).unwrap();
        let dict =
            Dictionary::from_lines(&std::fs::read_to_string(models.join("dict.txt")).unwrap());
        let mut ocr = ToolOcr { session, dict };
        let before = image::open(root.join("crates/vision-cli/tests/fixtures/tool-label-a.png"))
            .unwrap()
            .to_rgb8();
        let after = image::open(root.join("crates/vision-cli/tests/fixtures/tool-label-b.png"))
            .unwrap()
            .to_rgb8();
        let (before, calls_before) = ocr.observe(&before).unwrap();
        let (after, calls_after) = ocr.observe(&after).unwrap();
        assert!(calls_before > 0 && calls_after > 0);
        assert_eq!(before.candidates.len(), 1, "{before:?}");
        assert_eq!(after.candidates.len(), 1, "{after:?}");
        assert_eq!(before.candidates[0].current, 2_491, "{before:?}");
        assert_eq!(after.candidates[0].current, 2_490, "{after:?}");

        let mut tracker = ToolTracker::new();
        let reading = match tracker.evaluate(&before, &after, 1.5, false) {
            ScanDecision::Verified(reading) => reading,
            other => panic!("expected a verified reading, got {other:?}"),
        };
        assert_eq!(reading.candidate.current, 2_490);
        assert!(reading.use_confirmed);
    }

    #[test]
    fn the_status_map_has_only_the_bridge_contract_keys() {
        let mut status = ToolStatus::new();
        status.record_scan(12, 0.345);
        let map = status.to_map();
        for key in [
            "stage",
            "title",
            "detail",
            "tools",
            "active_id",
            "unreadable",
            "last_read_at",
            "scans",
            "ocr_calls",
            "cache_hits",
            "last_seconds",
            "revision",
            "recent",
        ] {
            assert!(map.contains_key(key), "missing status key {key}");
        }
        assert!(map.get("screenshot").is_none());
        assert_eq!(map["scans"], json!(1));
        assert_eq!(map["ocr_calls"], json!(12));
        assert_eq!(map["last_seconds"], json!(0.345));
    }

    #[test]
    fn a_verified_producer_reading_publishes_the_legacy_payload_once() {
        use vision_bridge::BridgeConfig;

        let mut config = BridgeConfig::new("planner.html");
        config.ports = vec![0];
        let bridge = Bridge::start(config).unwrap();
        assert_eq!(bridge.health()["signal"], json!(0));

        let mut tracker = ToolTracker::new();
        let miss = tracker.evaluate(
            &FrameObservation::default(),
            &FrameObservation::default(),
            1.5,
            false,
        );
        assert!(matches!(miss, ScanDecision::Unknown { .. }));
        assert_eq!(
            bridge.health()["signal"],
            json!(0),
            "a missed scan must not publish or advance the legacy signal"
        );

        let before = FrameObservation::from_text("Alchemy Tool 2500/3000");
        let after = FrameObservation::from_text("Alchemy Tool 2499/3000");
        let reading = match tracker.evaluate(&before, &after, 1.5, false) {
            ScanDecision::Verified(reading) => reading,
            other => panic!("expected a verified reading, got {other:?}"),
        };
        let payload = publish(&bridge, &reading, 1_234.0, 1.0).unwrap();
        assert_eq!(payload["current"], json!(2_499));
        assert_eq!(payload["maximum"], json!(3_000));
        assert_eq!(payload["source"], json!("ocr"));
        assert_eq!(
            payload["bridge_version"],
            json!(vision_bridge::SEND_BRIDGE_VERSION)
        );
        assert_eq!(payload["observed_at"], json!(1_234.0));
        assert!(payload.get("crafting_loot").is_none());
        assert!(payload.get("guild_quest").is_none());
        assert_eq!(bridge.health()["signal"], json!(1));
    }
}
