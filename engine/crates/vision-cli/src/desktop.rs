//! `vision desktop` — the native P4 shell around the bridge and tool reader.
//!
//! The bridge is started through the same `bridge::start` path as `vision app`.
//! A native session thread publishes stream/loot snapshots and applies grind
//! commands. The tool reader borrows the bridge from another background thread. The Win32 message loop
//! owns the tray, HUD, hotkeys and settings; it reads a lightweight snapshot
//! through `vision_ui::Host` and never captures or recognizes on the UI thread.

use crate::bridge::{self, BridgeArgs};
use crate::capture::{self, CaptureArgs};
use crate::loot_control::LootControl;
use crate::tool_reader;
use anyhow::{Context, Result};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use vision_bridge::Bridge;
use vision_capture::windows::find_game_windows;
use vision_ui::{Anchor, Host, LootCommand, LootState, ShellSnapshot, ToolSnapshot};

pub struct DesktopArgs {
    pub bridge: BridgeArgs,
    /// Present only when `--loot-reader` explicitly enabled the producer.
    pub loot: Option<CaptureArgs>,
    pub settings: PathBuf,
    pub tray: bool,
    pub hud: bool,
    pub open_settings: bool,
    pub run_for: Option<Duration>,
}

struct BridgeHost {
    bridge: Arc<Bridge>,
    dashboard_url: String,
    planner_url: Option<String>,
    anchor: Mutex<Option<(Instant, Option<Anchor>)>>,
    loot: Option<Arc<LootControl>>,
}

impl Host for BridgeHost {
    fn snapshot(&self) -> ShellSnapshot {
        let health = self.bridge.health();
        let status = self.bridge.tool_status();
        let stage = status
            .get("stage")
            .and_then(Value::as_str)
            .unwrap_or("waiting")
            .to_owned();
        let detail = status
            .get("detail")
            .and_then(Value::as_str)
            .unwrap_or("Show the cooking or alchemy tool label in BDO.")
            .to_owned();
        let tool = status
            .get("tools")
            .and_then(Value::as_array)
            .and_then(|rows| rows.first())
            .and_then(tool_snapshot);
        ShellSnapshot {
            bridge_url: self.bridge.base_url().to_owned(),
            port: health
                .get("port")
                .and_then(Value::as_u64)
                .and_then(|value| u16::try_from(value).ok())
                .unwrap_or(0),
            signal: health.get("signal").and_then(Value::as_u64).unwrap_or(0),
            stage,
            detail,
            tool,
            anchor: self.anchor(),
        }
    }

    fn dashboard_url(&self) -> String {
        self.dashboard_url.clone()
    }

    fn planner_url(&self) -> Option<String> {
        self.planner_url.clone()
    }

    fn take_show_request(&self) -> bool {
        self.bridge.take_show_request()
    }

    fn loot_state(&self) -> LootState {
        self.loot
            .as_ref()
            .map(|control| control.state())
            .unwrap_or(LootState::Disabled)
    }

    fn loot_command(&self, command: LootCommand) {
        if let Some(control) = &self.loot {
            control.command(command);
        }
    }
}

impl BridgeHost {
    /// Window discovery walks the desktop, so refresh the anchor at a much
    /// slower cadence than the HUD timer. This keeps idle CPU bounded while the
    /// overlay still follows the game after a move or resolution change.
    fn anchor(&self) -> Option<Anchor> {
        let mut cache = self
            .anchor
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some((at, anchor)) = *cache
            && at.elapsed() < Duration::from_secs(2)
        {
            return anchor;
        }
        let anchor = find_game_windows().first().map(|window| Anchor {
            x: window.client.x,
            y: window.client.y,
            width: i32::try_from(window.client.width).unwrap_or(0),
            height: i32::try_from(window.client.height).unwrap_or(0),
        });
        *cache = Some((Instant::now(), anchor));
        anchor
    }
}

fn tool_snapshot(row: &Value) -> Option<ToolSnapshot> {
    let name = row.get("name")?.as_str()?.trim();
    if name.is_empty() {
        return None;
    }
    let current = row.get("current")?.as_i64()?;
    let maximum = row.get("maximum")?.as_i64()?;
    let percent = row
        .get("percent")
        .and_then(Value::as_f64)
        .unwrap_or_else(|| {
            if maximum > 0 {
                current as f64 * 100.0 / maximum as f64
            } else {
                0.0
            }
        });
    Some(ToolSnapshot {
        name: name.to_owned(),
        current,
        maximum,
        percent: (percent * 10.0).round() / 10.0,
        state: row
            .get("state")
            .and_then(Value::as_str)
            .unwrap_or("Unknown")
            .to_owned(),
    })
}

pub fn run(mut args: DesktopArgs) -> Result<()> {
    let started = bridge::start(&args.bridge)?;
    let dashboard_url = started.app_url.clone();
    let planner_url = args
        .bridge
        .planner
        .is_file()
        .then(|| format!("{}/planner", started.bridge.base_url()));
    let bridge = Arc::new(started.bridge);
    let running = Arc::new(AtomicBool::new(true));
    // Context for the P4 shell: the native session publishes local stream and
    // loot snapshots and applies grind commands without a Python app.
    let session = crate::session::start(Arc::clone(&bridge), Arc::clone(&running))
        .context("start the native session owner")?;
    let stop = Arc::clone(&running);
    ctrlc::set_handler(move || stop.store(false, Ordering::SeqCst))
        .context("install the Ctrl+C handler")?;

    let settings = match vision_ui::load(&args.settings) {
        Ok(settings) => settings,
        Err(error) => {
            eprintln!("desktop: {error}; using default shell settings without rewriting the file");
            vision_ui::Settings::default()
        }
    };
    println!(
        "desktop: tray {} · HUD {} · settings {}",
        if args.tray { "on" } else { "off" },
        if args.hud && settings.hud {
            "on"
        } else {
            "off"
        },
        args.settings.display()
    );
    println!("desktop: dashboard {dashboard_url}");

    let loot_control = args.loot.as_ref().and_then(|loot| loot.control.clone());
    if let Some(control) = &loot_control {
        println!(
            "desktop: loot producer {} · profile lock held by this process",
            control.state().label()
        );
    }
    let loot: Option<thread::JoinHandle<Result<()>>> = if let Some(loot) = args.loot.take() {
        let control = loot_control
            .clone()
            .context("the loot producer has no control handle")?;
        let profile = loot.profile.ledger();
        println!("desktop: reading loot into {}", profile.display());
        Some(
            thread::Builder::new()
                .name("vision-loot-reader".to_owned())
                .spawn(move || {
                    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        capture::run(loot)
                    }));
                    match outcome {
                        Ok(Ok(summary)) => {
                            println!(
                                "desktop: loot producer stopped · {} events · {} frames",
                                summary.events, summary.frames
                            );
                            Ok(())
                        }
                        Ok(Err(error)) => {
                            control.fail();
                            Err(error.context("native loot producer"))
                        }
                        Err(_) => {
                            control.fail();
                            Err(anyhow::anyhow!("native loot producer panicked"))
                        }
                    }
                })
                .context("start the native loot producer")?,
        )
    } else {
        None
    };

    let host = Arc::new(BridgeHost {
        bridge: Arc::clone(&bridge),
        dashboard_url,
        planner_url,
        anchor: Mutex::new(None),
        loot: loot_control.clone(),
    });
    let reader = match args.bridge.tool {
        Some(tool) => {
            let bridge = Arc::clone(&bridge);
            let running = Arc::clone(&running);
            let seconds = args.bridge.seconds;
            Some(
                thread::Builder::new()
                    .name("vision-tool-reader".to_owned())
                    .spawn(move || {
                        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(
                            || tool_reader::run(&bridge, tool, &running, seconds),
                        ));
                        match outcome {
                            Ok(result) => result,
                            Err(_) => {
                                // A panic must not leave the last active reading
                                // looking current after the reader disappeared.
                                let status = serde_json::json!({
                                    "stage": "error",
                                    "title": "Tool reader stopped",
                                    "detail": "The native tool reader stopped unexpectedly; durability is stale.",
                                    "tools": [],
                                    "active_id": null,
                                });
                                if let Some(status) = status.as_object() {
                                    let _ = bridge.update_tool_status(status);
                                }
                                running.store(false, Ordering::SeqCst);
                                Err(anyhow::anyhow!(
                                    "native tool reader panicked; stopping the shell"
                                ))
                            }
                        }
                    })
                    .context("start the native shell's tool reader")?,
            )
        }
        None => None,
    };

    let ui = vision_ui::run(
        host,
        settings,
        args.settings.clone(),
        Arc::clone(&running),
        vision_ui::Options {
            tray: args.tray,
            hud: args.hud,
            open_settings: args.open_settings,
            run_for: args.run_for,
        },
    );
    running.store(false, Ordering::SeqCst);
    if let Some(control) = &loot_control {
        control.shutdown();
    }
    let loot_result = loot.map(|handle| handle.join());
    let reader_result = reader.map(|handle| handle.join());
    let session_result = session.join();
    bridge.shutdown();
    if session_result.is_err() {
        eprintln!("desktop: native session thread panicked");
    }
    if let Some(result) = loot_result {
        match result {
            Ok(Ok(())) => {}
            Ok(Err(error)) => eprintln!("desktop: loot producer stopped with an error: {error:#}"),
            Err(_) => eprintln!("desktop: loot producer thread panicked"),
        }
    }

    if let Some(result) = reader_result {
        match result {
            Ok(Ok(())) => {}
            Ok(Err(error)) => eprintln!("desktop: tool reader stopped with an error: {error:#}"),
            Err(_) => eprintln!("desktop: tool reader thread panicked"),
        }
    }
    if let Err(error) = ui {
        return Err(anyhow::anyhow!(error));
    }
    println!("desktop: stopped");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_bridge_tool_row_becomes_a_display_snapshot() {
        let row = json!({
            "name": "Alchemy Tool",
            "current": 2480,
            "maximum": 3000,
            "percent": 82.7,
            "state": "Active · verified"
        });
        let tool = tool_snapshot(&row).unwrap();
        assert_eq!(tool.name, "Alchemy Tool");
        assert_eq!(tool.current, 2480);
        assert_eq!(tool.maximum, 3000);
        assert_eq!(tool.percent, 82.7);
        assert_eq!(tool.state, "Active · verified");
    }

    #[test]
    fn a_missing_or_nameless_row_is_not_a_tool() {
        assert!(tool_snapshot(&json!({})).is_none());
        assert!(tool_snapshot(&json!({"name": "  ", "current": 1, "maximum": 2})).is_none());
        assert!(tool_snapshot(&json!({"name": "Tool", "maximum": 2})).is_none());
    }

    #[test]
    fn a_missing_percent_is_derived_from_the_verified_counts() {
        let tool = tool_snapshot(&json!({
            "name": "Cooking Tool",
            "current": 1500,
            "maximum": 3000
        }))
        .unwrap();
        assert_eq!(tool.percent, 50.0);
    }
}
