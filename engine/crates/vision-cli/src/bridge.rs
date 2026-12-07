//! `vision bridge` — the P2 localhost compatibility API.
//!
//! The bridge is transport only: a future Rust app publishes readings through
//! `Bridge::publish_reading`. Until then the planner sees the initial craft
//! values and the bridge reports exactly which routes still need Python's
//! domain code (501 with `python_dependency`).

use anyhow::{Context, Result, bail};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;
use vision_bridge::{Bridge, BridgeConfig, DEFAULT_PORTS, profile_id};

pub struct BridgeArgs {
    pub planner: PathBuf,
    pub profile: PathBuf,
    pub current: i64,
    pub maximum: i64,
    pub seconds: f64,
    pub port: Option<u16>,
}

pub fn run(args: BridgeArgs) -> Result<()> {
    if !args.planner.is_file() {
        bail!(
            "planner HTML not found at {}; pass --planner FILE",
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
    config.app_version = env!("CARGO_PKG_VERSION").to_owned();

    let bridge = Bridge::start(config).context("start the local bridge")?;
    println!("bridge: {}", bridge.base_url());
    println!("bridge: instance {}", bridge.instance_id());
    println!("bridge: profile {fingerprint}");
    println!(
        "bridge: state and static routes are ported; domain routes answer 501 with python_dependency"
    );

    let running = Arc::new(AtomicBool::new(true));
    let stop = Arc::clone(&running);
    ctrlc::set_handler(move || stop.store(false, Ordering::SeqCst))
        .context("install the Ctrl+C handler")?;
    while running.load(Ordering::SeqCst) {
        thread::sleep(Duration::from_millis(100));
    }
    bridge.shutdown();
    println!("bridge: stopped");
    Ok(())
}
