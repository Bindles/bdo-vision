//! `vision doctor`: what is installed, what is running, and what is missing.
//!
//! It is read-only. It never creates a ledger, never migrates a profile and
//! never starts a capture, so it is safe to run beside the Python app.

use crate::assets::{ModelFiles, bytes, find_models, load_catalog};
use anyhow::Result;
use std::time::SystemTime;
use vision_capture::layout::{FeedArea, find_saved_layout};
use vision_capture::rect::Rect;
use vision_capture::windows::{Readiness, find_game_windows, readiness, select_game_window};
use vision_store::{Profile, inspect};

pub struct DoctorArgs {
    pub profile: Profile,
    pub json: bool,
    pub check: bool,
}

#[derive(Default)]
struct Findings {
    ready: bool,
    blocker: Option<String>,
    next: String,
}

pub fn run(args: &DoctorArgs) -> Result<bool> {
    let profile = &args.profile;
    let ledger = inspect(&profile.ledger())?;
    let catalog = load_catalog(profile, None).ok();
    let models: Option<ModelFiles> = find_models(profile, None, None, None, None).ok();
    let windows = find_game_windows();
    let window = select_game_window(&windows).cloned();
    let layout: Option<vision_capture::layout::FoundLayout> = window.as_ref().and_then(|window| {
        find_saved_layout((window.client.width, window.client.height), None).ok()
    });

    let mut findings = Findings::default();
    let region = layout
        .as_ref()
        .and_then(|found| found.layout.feed(FeedArea::ItemLog));
    let ready_state = match (&window, region, &models) {
        (None, _, _) => {
            findings.blocker = Some("BDO is not running".to_owned());
            findings.next =
                "start BDO in borderless mode, enter the world, then: vision capture".to_owned();
            Readiness::GameNotRunning
        }
        (Some(_window), None, _) => {
            findings.blocker = Some(format!(
                "the saved layout has no Item Drop Log{}",
                layout
                    .as_ref()
                    .map(|found| if found.layout.notes.is_empty() {
                        String::new()
                    } else {
                        format!(" ({})", found.layout.notes.join("; "))
                    })
                    .unwrap_or_default()
            ));
            findings.next =
                "save your UI in BDO (Edit UI), or pass --region x,y,width,height".to_owned();
            Readiness::RegionOutside
        }
        (Some(window), Some(region), None) => {
            findings.blocker = Some("the recognizer assets are missing".to_owned());
            findings.next =
                "put paddle_rec.onnx, dict.txt and onnxruntime.dll in the profile's models folder"
                    .to_owned();
            readiness(window, region, true)
        }
        (Some(window), Some(region), Some(_)) => readiness(window, region, true),
    };
    findings.ready = ready_state == Readiness::Ready && findings.blocker.is_none();
    if !findings.ready {
        if findings.blocker.is_none() {
            findings.blocker = Some(ready_state.message().to_owned());
        }
        if findings.next.is_empty() {
            findings.next = "bring BDO to the front and keep the Item Drop Log visible".to_owned();
        }
    }
    if findings.ready {
        findings.next = "run: vision capture --feed item-log".to_owned();
    }

    if args.json {
        let payload = serde_json::json!({
            "app": "bdo-vision-engine",
            "version": env!("CARGO_PKG_VERSION"),
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "profile": {
                "root": profile.root,
                "exists": profile.exists(),
                "ledger": ledger.as_ref().map(|info| serde_json::json!({
                    "path": profile.ledger(), "rows": info.rows, "bytes": info.bytes, "schema_ok": info.schema_ok
                })),
                "catalog": catalog.as_ref().map(|loaded| serde_json::json!({
                    "source": loaded.source, "names": loaded.catalog.len()
                })),
            },
            "models": models.as_ref().map(|files| serde_json::json!({
                "model": files.model, "dict": files.dict, "runtime": files.runtime
            })),
            "capture": {
                "backend": vision_capture::windows::backend_name(),
                "window": window.as_ref().map(|window| serde_json::json!({
                    "pid": window.pid, "exe": window.exe, "title": window.title,
                    "client": { "width": window.client.width, "height": window.client.height },
                    "dpi": window.dpi, "visible": window.visible,
                    "minimized": window.minimized, "foreground": window.foreground,
                    "borderless": window.borderless
                })),
                "layout": layout.as_ref().map(|found| serde_json::json!({
                    "path": found.path, "ui_scale": found.layout.ui_scale,
                    "item_log": region.map(rect_json), "notes": found.layout.notes
                })),
                "status": ready_state.message(),
            },
            "ready": findings.ready,
            "blocker": findings.blocker,
            "next": findings.next,
        });
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(findings.ready || !args.check);
    }

    println!(
        "BDO Vision engine {} · {} {} · OCR only, read-only capture",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    println!("profile   {}", profile.root.display());
    match &ledger {
        Some(info) => println!(
            "ledger    {} rows · {} · schema {}",
            info.rows,
            bytes(profile.ledger()),
            if info.schema_ok {
                "ok"
            } else {
                "needs migration"
            }
        ),
        None => println!("ledger    not created yet (the first written event creates it)"),
    }
    match &catalog {
        Some(loaded) => println!(
            "catalog   {} names · {}",
            loaded.catalog.len(),
            loaded.source
        ),
        None => println!("catalog   unavailable"),
    }
    match &models {
        Some(files) => println!("models    {}", files.describe()),
        None => println!(
            "models    missing · put the recognizer in {} or pass --models DIR",
            profile.root.join("models").display()
        ),
    }
    println!("capture   {}", vision_capture::windows::backend_name());
    match &window {
        Some(window) => {
            println!("bdo       {}", window.describe());
            println!(
                "          visible {} · minimized {} · foreground {}",
                yes_no(window.visible),
                yes_no(window.minimized),
                yes_no(window.foreground)
            );
        }
        None => println!("bdo       not running (no verified Black Desert client window)"),
    }
    match &layout {
        Some(found) => {
            println!(
                "layout    {} · UI scale {} · saved {}",
                found.path.display(),
                found.layout.ui_scale,
                age(found.modified)
            );
            print_area("item log", found.layout.item_log);
            print_area("rare log", found.layout.rare_log);
            print_area("feed", found.layout.text_feed);
            for note in &found.layout.notes {
                println!("          note: {note}");
            }
        }
        None if window.is_some() => {
            println!("layout    unavailable · save your UI in BDO (Edit UI) or pass --region")
        }
        None => println!("layout    not resolved until BDO is running"),
    }
    println!(
        "ready     {}",
        if findings.ready {
            format!(
                "yes · Item Drop Log {}",
                region.map(|value| value.to_string()).unwrap_or_default()
            )
        } else {
            format!("no · {}", findings.blocker.clone().unwrap_or_default())
        }
    );
    println!("next      {}", findings.next);
    Ok(findings.ready || !args.check)
}

fn rect_json(rect: Rect) -> serde_json::Value {
    serde_json::json!({
        "x": rect.x, "y": rect.y, "width": rect.width, "height": rect.height
    })
}

fn print_area(label: &str, area: Option<Rect>) {
    match area {
        Some(rect) => println!(
            "          {label:<8} {}×{} at {},{}",
            rect.width, rect.height, rect.x, rect.y
        ),
        None => println!("          {label:<8} unavailable"),
    }
}

fn yes_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

pub fn age(time: SystemTime) -> String {
    let Ok(elapsed) = SystemTime::now().duration_since(time) else {
        return "just now".to_owned();
    };
    let seconds = elapsed.as_secs();
    match seconds {
        0..=59 => format!("{seconds}s ago"),
        60..=3599 => format!("{}m ago", seconds / 60),
        3600..=86_399 => format!("{}h ago", seconds / 3600),
        _ => format!("{}d ago", seconds / 86_400),
    }
}
