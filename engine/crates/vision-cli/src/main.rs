//! BDO Vision engine entry point.
//!
//! The shipped interaction is `vision capture`; `doctor` explains the machine,
//! `record` builds the labelled corpus, and `replay` reads without a game.

mod args;
mod assets;
mod baseline;
mod bench;
mod bridge;
mod capture;
mod desktop;
mod doctor;
mod label;
mod labels;
mod live;
mod loot_control;
mod planner;
mod record;
mod recording;
mod replay;
mod session;
mod state_import;
mod stats;
mod tool_reader;

use anyhow::{Context, Result, bail};
use args::{Args, Family};
use chrono::Local;
use std::path::PathBuf;
use std::time::Duration;
use vision_capture::rect::Rect;
use vision_core::{EventKind, ItemEvent};
use vision_evidence::TextFeedSnapshots;
use vision_pipeline::FeedKind;
use vision_store::{Profile, Store};

fn main() {
    if let Err(error) = run() {
        eprintln!("vision: {error:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let mut argv: Vec<String> = std::env::args().skip(1).collect();
    let command = if argv.is_empty() {
        None
    } else {
        Some(argv.remove(0))
    };
    let args = Args::new(argv);
    if args.has("--help") || args.has("-h") {
        usage();
        return Ok(());
    }
    match command.as_deref() {
        Some("doctor") | Some("status") => {
            args.reject_unknown_for(Family::Doctor)?;
            let ready = doctor::run(&doctor::DoctorArgs {
                profile: profile(&args),
                json: args.has("--json"),
                check: args.has("--check"),
            })?;
            if args.has("--check") && !ready {
                std::process::exit(1);
            }
            Ok(())
        }
        Some("capture") => {
            args.reject_unknown_for(Family::Capture)?;
            let feed = feed(&args, FeedKind::ItemLog)?;
            let summary = capture::run(capture::CaptureArgs {
                profile: profile(&args),
                feed,
                area: region(&args)?,
                bands: bands(&args, capture::Bands::Ink)?,
                rows: rows(&args, feed)?,
                duration: args.duration_secs("--seconds")?,
                scan: millis(&args, "--scan-ms", 50, 10, 2_000)?,
                require_foreground: !args.has("--background"),
                record: args.flag("--record").map(PathBuf::from),
                record_interval: millis(&args, "--record-ms", 250, 50, 60_000)?,
                allow_nonempty: args.has("--allow-nonempty"),
                session: args.flag("--session").unwrap_or_else(|| "live".to_owned()),
                dry_run: args.has("--dry-run"),
                models_dir: args.flag("--models"),
                model: args.flag("--model"),
                dict: args.flag("--dict"),
                runtime: args.flag("--runtime"),
                catalog: args.flag("--catalog"),
                verbose: args.has("--verbose"),
                json: args.has("--json"),
                control: None,
                owns_lock: true,
                tier2: args.has("--tier2"),
            })?;
            let _ = summary;
            Ok(())
        }
        Some("record") => {
            args.reject_unknown_for(Family::Record)?;
            let profile = profile(&args);
            let feed = feed(&args, FeedKind::ItemLog)?;
            let out = args.flag("--out").map(PathBuf::from).unwrap_or_else(|| {
                profile
                    .recordings()
                    .join(Local::now().format("%Y%m%d-%H%M%S").to_string())
            });
            let seconds = args
                .duration_secs("--seconds")?
                .unwrap_or(Duration::from_secs(60));
            record::run(record::RecordArgs {
                profile,
                feed,
                area: region(&args)?,
                out,
                interval: millis(&args, "--interval-ms", 250, 50, 60_000)?,
                duration: seconds,
                scan: millis(&args, "--scan-ms", 50, 10, 2_000)?,
                require_foreground: !args.has("--background"),
                require_empty: !args.has("--allow-nonempty"),
            })?;
            Ok(())
        }
        Some("replay") => {
            args.reject_unknown_for(Family::Replay)?;
            let labels = args.flag("--labels").map(PathBuf::from);
            if args.has("--gate") && labels.is_none() {
                bail!("--gate needs --labels FILE (a reviewed labels.json)");
            }
            replay::run(replay::ReplayArgs {
                frames: PathBuf::from(
                    args.required("--frames", "a folder of feed PNG/JPEG frames")?,
                ),
                model: PathBuf::from(args.required("--model", "PP-OCRv6 recognizer ONNX")?),
                dict: PathBuf::from(args.required("--dict", "recognizer dictionary")?),
                runtime: args.flag("--runtime").map(PathBuf::from),
                rows: row_count(&args, 8)?,
                feed: feed(&args, FeedKind::Chat)?,
                bands: bands(&args, replay::Bands::Equal)?,
                catalog: args.flag("--catalog").map(PathBuf::from),
                db: args.flag("--db").map(PathBuf::from),
                session: args.flag("--session").unwrap_or_default(),
                labels,
                gate: args.has("--gate"),
                verbose: args.has("--verbose"),
                json: args.has("--json"),
            })?;
            Ok(())
        }
        Some("bench") => {
            args.reject_unknown_for(Family::Bench)?;
            bench::run(bench::BenchArgs {
                frames: PathBuf::from(
                    args.required("--frames", "a folder of feed PNG/JPEG frames")?,
                ),
                model: PathBuf::from(args.required("--model", "PP-OCRv6 recognizer ONNX")?),
                dict: PathBuf::from(args.required("--dict", "recognizer dictionary")?),
                runtime: args.flag("--runtime").map(PathBuf::from),
                catalog: args.flag("--catalog").map(PathBuf::from),
                rows: row_count(&args, 6)?,
                bands: bands(&args, replay::Bands::Equal)?,
                batch: args.parse("--batch", 3)?,
                runs: args.parse("--runs", 20)?,
                arena: !args.has("--no-arena"),
                uncapped: args.has("--uncapped"),
                text: args.has("--text"),
                json: args.has("--json"),
            })?;
            Ok(())
        }
        Some("label") => {
            args.reject_unknown_for(Family::Label)?;
            label::run(label::LabelArgs {
                recording: PathBuf::from(
                    args.required("--recording", "a folder written by vision record")?,
                ),
                frame: args
                    .flag("--frame")
                    .map(|raw| {
                        raw.parse()
                            .map_err(|_| anyhow::anyhow!("--frame must be a positive integer"))
                    })
                    .transpose()?,
                events: args.flag("--events"),
                empty: args.has("--empty"),
                clear: args.has("--clear"),
                list: args.has("--list"),
                json: args.has("--json"),
            })?;
            Ok(())
        }
        Some("bridge") => {
            args.reject_unknown_for(Family::Bridge)?;
            bridge::run(bridge_args(&args, false, false)?)?;
            Ok(())
        }
        Some("app") => {
            args.reject_unknown_for(Family::App)?;
            bridge::run(bridge_args(&args, true, true)?)?;
            Ok(())
        }
        Some("import-state") => {
            args.reject_unknown_for(Family::ImportState)?;
            state_import::run(state_import::ImportArgs {
                file: PathBuf::from(
                    args.required("--file", "a browser planner-state export (JSON)")?,
                ),
                profile: profile(&args).root,
                dry_run: args.has("--dry-run"),
                json: args.has("--json"),
            })?;
            Ok(())
        }
        Some("planner") => {
            args.reject_unknown_for(Family::Planner)?;
            planner::run(planner::PlannerArgs {
                profile: profile(&args),
                run_for: args
                    .flag("--run-for-ms")
                    .map(|raw| {
                        raw.parse::<u64>()
                            .ok()
                            .filter(|value| (100..=86_400_000).contains(value))
                            .map(Duration::from_millis)
                            .ok_or_else(|| anyhow::anyhow!("--run-for-ms must be 100–86400000"))
                    })
                    .transpose()?,
            })?;
            Ok(())
        }
        Some("desktop") => {
            args.reject_unknown_for(Family::Desktop)?;
            let loot = desktop_loot(&args)?;
            desktop::run(desktop::DesktopArgs {
                bridge: bridge_args(&args, true, false)?,
                loot,
                settings: args
                    .flag("--settings")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| profile(&args).root.join(vision_ui::SETTINGS_FILE)),
                tray: !args.has("--no-tray"),
                hud: !args.has("--no-hud"),
                open_settings: args.has("--open-settings"),
                run_for: args
                    .flag("--run-for-ms")
                    .map(|raw| {
                        raw.parse::<u64>()
                            .ok()
                            .filter(|value| (100..=86_400_000).contains(value))
                            .map(Duration::from_millis)
                            .ok_or_else(|| anyhow::anyhow!("--run-for-ms must be 100–86400000"))
                    })
                    .transpose()?,
            })?;
            Ok(())
        }
        Some("backup") => {
            args.reject_unknown_for(Family::Backup)?;
            let profile = profile(&args);
            match profile.backup_before_write("manual")? {
                Some(folder) => println!("backup: verified copy at {}", folder.display()),
                None => println!(
                    "backup: no ledger yet at {}; nothing to copy",
                    profile.ledger().display()
                ),
            }
            Ok(())
        }
        Some("export") => {
            args.reject_unknown_for(Family::Export)?;
            let profile = profile(&args);
            if !profile.ledger().is_file() {
                bail!(
                    "no loot history yet at {}; run vision capture first",
                    profile.ledger().display()
                );
            }
            let store = Store::open_read_only(profile.ledger())?;
            let out = args
                .flag("--out")
                .map(PathBuf::from)
                .unwrap_or_else(|| profile.root.join("loot.csv"));
            let count = store.export_csv(&out)?;
            println!("export: {count} rows · {}", out.display());
            Ok(())
        }
        Some("selftest") => {
            args.reject_unknown_for(Family::Selftest)?;
            selftest();
            Ok(())
        }
        Some("version") => {
            println!(
                "BDO Vision engine {} (read-only OCR preview)",
                env!("CARGO_PKG_VERSION")
            );
            Ok(())
        }
        Some("help") | Some("--help") | Some("-h") | None => {
            usage();
            Ok(())
        }
        Some(other) => bail!("unknown command: {other}\n\nrun: vision help"),
    }
}

/// Shared option parsing for `vision bridge` and `vision app`. The app starts
/// the tool reader by default, but a missing model set is not fatal: the
/// dashboard and local domain routes still have a coherent offline surface.
fn bridge_args(args: &Args, app: bool, open_app: bool) -> Result<bridge::BridgeArgs> {
    let profile = profile(args);
    let explicit_tool = args.has("--tool-reader");
    let loot_reader = args.has("--loot-reader");
    if app && loot_reader && explicit_tool {
        bail!("--loot-reader and --tool-reader cannot share the capture owner; choose one");
    }
    if app && explicit_tool && args.has("--no-tool-reader") {
        bail!("--tool-reader and --no-tool-reader cannot be combined");
    }
    let tool_enabled = if app {
        !args.has("--no-tool-reader") && !loot_reader
    } else {
        explicit_tool
    };
    // `--tool-reader` is also in this set, but it can only be present when the
    // reader is enabled, so the guard below still rejects the other tool flags.
    // Model paths are shared with the desktop loot producer.
    let tool_options = Family::ToolReader.flags();
    let tool_only = tool_options.iter().any(|flag| {
        !matches!(*flag, "--models" | "--model" | "--dict" | "--runtime") && args.has(flag)
    });
    if !tool_enabled && tool_only {
        bail!("tool-reader options require a live reader");
    }

    let mut tool = if tool_enabled {
        Some(tool_reader::ToolReaderArgs {
            profile: Profile::at(profile.root.clone()),
            region: named_region(args, "--tool-region")?,
            interval: millis(args, "--tool-interval-ms", 10_000, 2_000, 120_000)?,
            confirm: millis(args, "--tool-confirm-ms", 1_500, 1_250, 3_000)?,
            require_foreground: !args.has("--tool-background"),
            models_dir: args.flag("--models"),
            model: args.flag("--model"),
            dict: args.flag("--dict"),
            runtime: args.flag("--runtime"),
            low_memory: args.has("--low-memory"),
        })
    } else {
        None
    };

    if app
        && !explicit_tool
        && let Some(candidate) = tool.as_ref()
        && let Err(error) = assets::find_models(
            &candidate.profile,
            candidate.models_dir.as_deref(),
            candidate.model.as_deref(),
            candidate.dict.as_deref(),
            candidate.runtime.as_deref(),
        )
    {
        eprintln!("app: live tool reader unavailable ({error:#}); starting the dashboard only");
        tool = None;
    }

    let planner = match bridge::find_planner(args.flag("--planner").map(PathBuf::from)) {
        Ok(planner) => planner,
        Err(error) if app => {
            eprintln!("app: {error}; the control center will run without the legacy planner");
            PathBuf::from("bdo-market-intelligence.html")
        }
        Err(error) => return Err(error),
    };

    Ok(bridge::BridgeArgs {
        planner,
        profile: profile.root,
        current: args.parse("--current", 1000)?,
        maximum: args.parse("--maximum", 3000)?,
        seconds: args.parse("--seconds", 1.0)?,
        port: args
            .flag("--port")
            .map(|raw| {
                raw.parse::<u16>()
                    .map_err(|_| anyhow::anyhow!("--port must be between 0 and 65535"))
            })
            .transpose()?,
        tool,
        own_capture: args.has("--loot-reader"),
        open_app: open_app && !args.has("--no-open"),
        allow_missing_planner: app,
    })
}

/// Select and build the desktop loot producer. Options that only configure it
/// are rejected when it is off, so a typo cannot look like a running reader.
fn desktop_loot(args: &Args) -> Result<Option<capture::CaptureArgs>> {
    if !args.has("--loot-reader") {
        if let Some(flag) = args::LOOT_OPTIONS
            .iter()
            .find(|flag| **flag != "--loot-reader" && args.has(flag))
        {
            bail!("{flag} requires --loot-reader");
        }
        return Ok(None);
    }
    Ok(Some(loot_args(args)?))
}

/// Build the desktop loot producer. The bridge owns the profile lock; this
/// path must not take it a second time. Tier 2 is on unless `--no-tier2` says
/// otherwise, and the Windows OCR reader is created on the capture thread.
fn loot_args(args: &Args) -> Result<capture::CaptureArgs> {
    let profile = profile(args);
    let feed = feed(args, FeedKind::ItemLog)?;
    Ok(capture::CaptureArgs {
        profile,
        feed,
        area: region(args)?,
        bands: bands(args, capture::Bands::Ink)?,
        rows: rows(args, feed)?,
        duration: None,
        scan: millis(args, "--scan-ms", 50, 10, 2_000)?,
        require_foreground: !args.has("--background"),
        record: None,
        record_interval: Duration::from_millis(250),
        allow_nonempty: false,
        session: args.flag("--session").unwrap_or_else(|| "live".to_owned()),
        dry_run: false,
        models_dir: args.flag("--models"),
        model: args.flag("--model"),
        dict: args.flag("--dict"),
        runtime: args.flag("--runtime"),
        catalog: args.flag("--catalog"),
        verbose: args.has("--verbose"),
        json: false,
        control: Some(loot_control::LootControl::new(true)),
        owns_lock: false,
        tier2: !args.has("--no-tier2"),
    })
}

fn profile(args: &Args) -> Profile {
    match args.flag("--profile") {
        Some(root) => Profile::at(root),
        None => Profile::discover(),
    }
}

fn feed(args: &Args, default: FeedKind) -> Result<FeedKind> {
    match args.flag("--feed").as_deref() {
        None => Ok(default),
        Some("chat" | "text" | "feed") => Ok(FeedKind::Chat),
        Some("item-log" | "itemlog" | "items" | "item") => Ok(FeedKind::ItemLog),
        Some("rare-log" | "rare") => Ok(FeedKind::RareLog),
        Some(other) => bail!("unknown --feed {other:?}; use item-log, rare-log or chat"),
    }
}

fn region(args: &Args) -> Result<Option<Rect>> {
    named_region(args, "--region")
}

fn named_region(args: &Args, name: &str) -> Result<Option<Rect>> {
    args.flag(name)
        .map(|raw| Rect::parse(&raw).with_context(|| format!("{name} {raw}")))
        .transpose()
}

fn bands<T>(args: &Args, default: T) -> Result<T>
where
    T: BandChoice,
{
    match args.flag("--bands").as_deref() {
        None => Ok(default),
        Some("ink" | "auto" | "text") => {
            T::ink().map_or_else(|| bail!("this command supports --bands equal only"), Ok)
        }
        Some("equal" | "rows") => {
            T::equal().map_or_else(|| bail!("this command supports --bands ink only"), Ok)
        }
        Some(other) => bail!("unknown --bands {other:?}; use ink or equal"),
    }
}

pub trait BandChoice: Sized {
    fn ink() -> Option<Self>;
    fn equal() -> Option<Self>;
}

impl BandChoice for capture::Bands {
    fn ink() -> Option<Self> {
        Some(capture::Bands::Ink)
    }
    fn equal() -> Option<Self> {
        Some(capture::Bands::Equal)
    }
}

impl BandChoice for replay::Bands {
    fn ink() -> Option<Self> {
        Some(replay::Bands::Ink)
    }
    fn equal() -> Option<Self> {
        Some(replay::Bands::Equal)
    }
}

fn rows(args: &Args, feed: FeedKind) -> Result<usize> {
    let default = match feed {
        FeedKind::RareLog => 2,
        FeedKind::Chat => 12,
        FeedKind::ItemLog => 8,
    };
    row_count(args, default)
}

/// A bounded row count. The bound runs before any feed or cache is built, for
/// every band mode: an unbounded `--rows` with ink bands used to allocate the
/// cache and exit successfully without ever reading a row.
fn row_count(args: &Args, default: usize) -> Result<usize> {
    let rows = args.parse("--rows", default)?;
    vision_pipeline::validate_row_count(rows)?;
    Ok(rows)
}

fn millis(args: &Args, name: &str, default: u64, minimum: u64, maximum: u64) -> Result<Duration> {
    let value = args.parse(name, default)?;
    if !(minimum..=maximum).contains(&value) {
        bail!("{name} must be between {minimum} and {maximum} milliseconds");
    }
    Ok(Duration::from_millis(value))
}

fn usage() {
    println!(
        "BDO Vision engine {} — read-only loot OCR",
        env!("CARGO_PKG_VERSION")
    );
    println!();
    println!("usage: vision <command> [options]");
    println!();
    println!("commands");
    println!("  doctor     show profile, model, capture, BDO and layout readiness");
    println!("  capture    read loot from the verified BDO window into the profile");
    println!("  record     save changed loot-panel frames for the labelled corpus");
    println!("  label      review a recording's labels.json (no GUI)");
    println!("  replay     process recorded feed frames (no game needed)");
    println!("  bench      measure row, batch, frame and memory cost on real frames");
    println!("  bridge     serve the legacy planner and /durability on loopback");
    println!("  app        same bridge, plus the compiled control center in your browser");
    println!("  desktop    native tray, HUD, hotkeys and settings around the bridge");
    println!("  planner    native planner host (Home, Big Drops, CP Intelligence)");
    println!("  import-state  validate a browser export and save planner-state.json");
    println!("  backup     verified SQLite copy of the profile ledger");
    println!("  export     write the ledger as a CSV");
    println!("  selftest   check the exactly-once evidence rules");
    println!("  version    print the engine version");
    println!();
    println!("capture options");
    println!("  --feed <kind>       item-log (default), rare-log or chat");
    println!("  --region x,y,w,h    capture area; default comes from BDO's saved UI");
    println!("  --bands <mode>      ink (default: find text lines) or equal rows");
    println!("  --rows <n>          rows for --bands equal (default 8 / 2 / 12)");
    println!("  --seconds <n>       stop after n seconds (default: Ctrl+C)");
    println!("  --scan-ms <n>       frame interval, 10–2000 (default 50)");
    println!("  --background        read while BDO is not in front (explicitly unsafe)");
    println!("  --record <dir>      also save changed crops and labels.json");
    println!("  --record-ms <n>     minimum time between recorded frames (default 250)");
    println!("  --allow-nonempty    skip the two-empty-panel recording baseline");
    println!("  --profile <dir>     profile folder (default %USERPROFILE%\\.bdo-vision)");
    println!("  --session <name>    label written with each event");
    println!("  --dry-run           print events without writing the profile");
    println!("  --models <dir>      folder with paddle_rec.onnx, dict.txt, onnxruntime.dll");
    println!("  --catalog <path>    generated item-catalog.sqlite3 or JSON names");
    println!("  --verbose           one line per non-empty frame");
    println!("  --json              newline-delimited events and a summary object");
    println!();
    println!("record options: --feed --region --out DIR --seconds --interval-ms --background");
    println!("  [--allow-nonempty]  skip the two-empty-panel baseline check");
    println!();
    println!("replay options: --frames DIR --model FILE --dict FILE [--runtime DLL]");
    println!("  [--rows N] [--feed KIND] [--bands equal|ink] [--catalog PATH] [--db PATH]");
    println!("  [--labels FILE [--gate]] [--session NAME] [--verbose] [--json]");
    println!("  --gate is read-only and refuses --db; it exits 1 below the gate");
    println!("  --json prints one report object and suppresses per-event prose");
    println!();
    println!("bench options: --frames DIR --model FILE --dict FILE [--runtime DLL]");
    println!(
        "  [--rows N] [--bands equal|ink] [--batch N (max 3)] [--runs N] [--catalog PATH] [--json]"
    );
    println!(
        "  --uncapped          research only: allow larger batches to reproduce the memory cliff"
    );
    println!("  --no-arena          research only: measure without the ONNX CPU arena");
    println!("  --text              add each row's decoded text (model parity)");
    println!();
    println!("bridge options: [--planner FILE] [--profile DIR] [--current N] [--maximum N]");
    println!("  [--seconds N] [--port N (0 = ephemeral)] · Ctrl+C stops the bridge");
    println!("  --tool-reader       live visible tool durability → /durability (legacy payload)");
    println!("  --low-memory        tool reader only: ~60 % less steady memory, ~39 % slower rows");
    println!("  [--tool-region x,y,w,h] [--tool-interval-ms N] [--tool-confirm-ms N]");
    println!("  [--tool-background]  explicit opt-in; a covered client is not safe to read");
    println!("  [--models DIR | --model FILE --dict FILE --runtime DLL]");
    println!(
        "  The tool reader takes the profile capture lock and only publishes two-frame verified reads."
    );
    println!();
    println!("app options: same as bridge, plus:");
    println!("  --no-tool-reader    dashboard only; live tool capture stays off");
    println!("  --no-open           print the control-center URL without opening a browser");
    println!();
    println!("desktop options: same as app, plus:");
    println!("  --settings FILE     shell settings (default <profile>/shell-settings.json)");
    println!("  --no-tray           no tray icon (useful for the smoke test)");
    println!("  --no-hud            do not create the overlay at startup");
    println!("  --open-settings     open the native settings window at startup");
    println!("  --run-for-ms N      quit after N ms (diagnostic lifecycle test)");
    println!("  --loot-reader       native loot producer; the app owns the profile lock");
    println!("  [--feed chat|item-log|rare-log] [--region x,y,w,h] [--bands ink|equal]");
    println!("  [--rows N] [--scan-ms N] [--session NAME] [--catalog FILE] [--verbose]");
    println!("  [--background]      loot producer may scan a covered client");
    println!("  [--no-tier2]        do not use the Windows OCR second reader");
    println!("  --loot-reader and --tool-reader cannot share the one capture owner.");
    println!();
    println!("planner options: [--profile DIR] [--run-for-ms N]");
    println!("  --run-for-ms N      quit after N ms and print each active view (diagnostic test)");
    println!("  Big Drops reads the profile read-only; a missing ledger is shown as unavailable.");
    println!("  CP Intelligence reads planner-state.json; its target and count edits stay local.");
    println!("  No market price is invented; a missing count or price stays unknown.");
    println!();
    println!("import-state options: --file FILE [--profile DIR] [--dry-run] [--json]");
    println!("  Accepts a combined planner-state export, a localStorage key map, gear builds");
    println!("  or crafting plans. Writes only <profile>/planner-state.json, never the ledger.");
    println!();
    println!("label options: --recording DIR [--list] [--frame N --events \"Item xN; ...\"]");
    println!("  [--frame N --empty] [--frame N --clear] [--json]");
    println!();
    println!("Safety: capture is read-only, requires a verified Black Desert client,");
    println!("never sends input and never invents a missed read. A profile is backed");
    println!("up before the first write, and one instance owns capture at a time.");
}

/// Replay a scrolling eight-row feed and confirm each drop counts exactly once.
fn selftest() {
    let mut tracker = TextFeedSnapshots::new();
    let mut feed: Vec<Option<ItemEvent>> = (1..=8)
        .map(|quantity| {
            Some(ItemEvent::new(
                "Tungrad Ruins Fragment",
                quantity,
                EventKind::Drop,
            ))
        })
        .collect();
    let (first, ambiguous) = tracker.ingest_slots(feed.clone());
    assert!(first.is_empty() && !ambiguous);

    feed.remove(0);
    feed.push(Some(ItemEvent::new("Black Stone", 1, EventKind::Drop)));
    let (fresh, ambiguous) = tracker.ingest_slots(feed.clone());
    assert!(!ambiguous);
    println!("new events: {}", fresh.len());
    for event in &fresh {
        println!("  {} x{}", event.item, event.quantity);
    }

    let (again, _) = tracker.ingest_slots(feed);
    assert!(again.is_empty(), "a retained row must not count twice");
    println!("selftest: exactly-once evidence rules hold");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_can_start_without_a_legacy_planner_or_browser() {
        let temp = tempfile::tempdir().unwrap();
        let args = Args::new(vec![
            "--planner".to_owned(),
            temp.path().join("missing.html").display().to_string(),
            "--profile".to_owned(),
            temp.path().join("profile").display().to_string(),
            "--no-tool-reader".to_owned(),
            "--no-open".to_owned(),
        ]);
        let parsed = bridge_args(&args, true, true).unwrap();
        assert!(parsed.allow_missing_planner);
        assert!(!parsed.open_app);
        assert!(parsed.tool.is_none());
    }

    #[test]
    fn desktop_loot_options_require_the_loot_reader() {
        let temp = tempfile::tempdir().unwrap();
        let args = Args::new(vec![
            "--profile".to_owned(),
            temp.path().display().to_string(),
            "--feed".to_owned(),
            "chat".to_owned(),
        ]);
        let error = desktop_loot(&args)
            .err()
            .expect("--feed without --loot-reader must fail")
            .to_string();
        assert_eq!(error, "--feed requires --loot-reader");

        let args = Args::new(vec![
            "--profile".to_owned(),
            temp.path().display().to_string(),
            "--no-tier2".to_owned(),
        ]);
        assert_eq!(
            desktop_loot(&args)
                .err()
                .expect("--no-tier2 without --loot-reader must fail")
                .to_string(),
            "--no-tier2 requires --loot-reader"
        );
    }

    #[test]
    fn the_app_rejects_contradictory_reader_flags() {
        let temp = tempfile::tempdir().unwrap();
        let args = Args::new(vec![
            "--profile".to_owned(),
            temp.path().display().to_string(),
            "--tool-reader".to_owned(),
            "--no-tool-reader".to_owned(),
        ]);
        assert!(bridge_args(&args, true, true).is_err());
    }
}
