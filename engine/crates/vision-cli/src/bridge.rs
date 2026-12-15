//! `vision bridge` — the P2 localhost compatibility API.
//!
//! The bridge is transport plus the P3 local domain contracts. Without
//! `--tool-reader` it is exactly the cache/API process it was before: a future
//! app publishes readings through `Bridge::publish_reading`, and the planner
//! reads local domain state. With `--tool-reader`, the same process owns the
//! verified visible BDO window, verifies two-frame tool durability, and
//! publishes through that same legacy API. The CP/equipment worker and the
//! OBS/grind-control routes are native; a failed read is rejected, never
//! replaced with an invented value. The native session owner starts with this
//! process, publishes stream/loot snapshots and applies grind commands.

use anyhow::{Context, Result, bail};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;
use vision_bridge::{Bridge, BridgeConfig, DEFAULT_PORTS, profile_id};

use crate::tool_reader::{self, ToolReaderArgs};

pub struct BridgeArgs {
    pub planner: PathBuf,
    pub profile: PathBuf,
    pub current: i64,
    pub maximum: i64,
    pub seconds: f64,
    pub port: Option<u16>,
    pub tool: Option<ToolReaderArgs>,
    /// The desktop loot producer will scan in this process. Take the profile
    /// lock here, before the bridge listens, so a second process cannot win it.
    pub own_capture: bool,
    /// Open the compiled control center in the default browser after the
    /// listener is ready. `vision app` sets this; `vision bridge` does not.
    pub open_app: bool,
    /// The app surface does not depend on the legacy planner; `vision bridge`
    /// still refuses a missing planner because its main job is serving it.
    pub allow_missing_planner: bool,
}

/// A started bridge plus the control-center URL. The desktop shell and the CLI
/// share this path so they cannot drift on validation or capture ownership.
pub struct StartedBridge {
    pub bridge: Bridge,
    pub app_url: String,
}

/// Resolve the legacy planner without making a project-root launch mandatory.
/// An explicit path is returned even when missing so the error names exactly
/// what the user asked for; otherwise search the usual development and
/// installed locations beside the binary.
pub fn find_planner(explicit: Option<PathBuf>) -> Result<PathBuf> {
    if let Some(path) = explicit {
        return Ok(path);
    }
    let mut candidates = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("bdo-market-intelligence.html"));
        if let Some(parent) = cwd.parent() {
            candidates.push(parent.join("bdo-market-intelligence.html"));
        }
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("bdo-market-intelligence.html"));
    }
    candidates.push(PathBuf::from("bdo-market-intelligence.html"));
    candidates
        .into_iter()
        .find(|path| path.is_file())
        .ok_or_else(|| {
            anyhow::anyhow!(
                "planner HTML not found; pass --planner FILE or keep bdo-market-intelligence.html beside vision"
            )
        })
}

pub fn start(args: &BridgeArgs) -> Result<StartedBridge> {
    if !args.planner.is_file() && !args.allow_missing_planner {
        bail!(
            "planner HTML not found at {}; pass --planner FILE",
            args.planner.display()
        );
    }
    if !args.planner.is_file() {
        eprintln!(
            "bridge: legacy planner not found at {}; serving the control center without it",
            args.planner.display()
        );
    }
    if args.current < 0 {
        bail!("--current must be zero or greater");
    }
    if args.maximum <= 0 {
        bail!("--maximum must be positive");
    }
    if !args.seconds.is_finite() || !(0.0..=86_400.0).contains(&args.seconds) || args.seconds == 0.0
    {
        bail!("--seconds must be between 0 and 86400");
    }

    let fingerprint = profile_id(&args.profile);
    let mut config = BridgeConfig::new(&args.planner);
    config.current = args.current;
    config.maximum = args.maximum;
    config.seconds_per_craft = args.seconds;
    config.ports = args
        .port
        .map(|port| vec![port])
        .unwrap_or_else(|| DEFAULT_PORTS.to_vec());
    config.profile_id = fingerprint.clone();
    config.profile = Some(args.profile.clone());
    config.app_version = env!("CARGO_PKG_VERSION").to_owned();

    let capture_profile =
        (args.own_capture || args.tool.is_some()).then_some(args.profile.as_path());
    let bridge = Bridge::start_with_capture(config, capture_profile)
        .context("start the local bridge with capture ownership")?;
    println!("bridge: {}", bridge.base_url());
    println!("bridge: instance {}", bridge.instance_id());
    println!("bridge: profile {fingerprint}");
    if args.tool.is_some() {
        println!(
            "bridge: P3 domain routes use the local profile; tool reader owns capture and /durability"
        );
    } else {
        println!(
            "bridge: P3/P5 price, activity, craft, Workerman, gear, CP and equipment routes use the local profile; explicit readers publish only verified or unknown results"
        );
    }
    let app_url = format!("{}/app", bridge.base_url());
    if args.open_app {
        println!("app:    {app_url}");
        if let Err(error) = open_browser(&app_url) {
            eprintln!("app:    could not open the browser ({error}); open the URL above");
        }
    }
    Ok(StartedBridge { bridge, app_url })
}

pub fn run(args: BridgeArgs) -> Result<()> {
    let started = start(&args)?;
    let bridge = Arc::new(started.bridge);

    let running = Arc::new(AtomicBool::new(true));
    let stop = Arc::clone(&running);
    ctrlc::set_handler(move || stop.store(false, Ordering::SeqCst))
        .context("install the Ctrl+C handler")?;

    // Publish native session state and consume grind commands alongside the
    // bridge. This is the production owner that tests used to fake.
    let session = crate::session::start(Arc::clone(&bridge), Arc::clone(&running))
        .context("start the native session owner")?;

    let outcome = if let Some(tool) = args.tool {
        // The bridge acquired capture ownership before it started listening.
        // Its own domain writes use that ownership; a second process gets the
        // explicit busy error.
        tool_reader::run(&bridge, tool, &running, args.seconds)
    } else {
        while running.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(100));
        }
        Ok(())
    };

    running.store(false, Ordering::SeqCst);
    let session_result = session.join();
    bridge.shutdown();
    if session_result.is_err() {
        eprintln!("bridge: native session thread panicked");
    }
    outcome?;
    println!("bridge: stopped");
    Ok(())
}

fn open_browser(url: &str) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        Command::new("cmd")
            .args(["/C", "start", "", url])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Command::new("xdg-open")
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
    }
    Ok(())
}
