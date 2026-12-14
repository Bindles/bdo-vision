//! `vision import-state` reads a browser export and writes only the bounded
//! planner-state file. These tests use a disposable profile and never touch a
//! real ledger.

use serde_json::{Value, json};
use std::path::Path;
use std::process::Command;

fn export_file(folder: &Path) -> std::path::PathBuf {
    let path = folder.join("bdo-vision-planner-state.json");
    let gear = json!({
        "version": 1,
        "active": "b1",
        "builds": [{
            "id": "b1",
            "name": "Main",
            "character": "",
            "current": {},
            "target": {},
            "sheet": {},
            "budget": 0,
        }],
    });
    let state = json!({
        "schema": "bdo-vision-planner-state/v1",
        "exportedAt": "2026-12-09T12:00:00.000Z",
        "data": {
            "vision-gear-v1": gear,
            "vision.craft.roadmap.v1": {"goals": {"x": 1}},
            "vision.craft.workspace.v1": "timers",
            "vision-cp-plan-v1": {
                "cp": 490,
                "percent": 19.26,
                "target": 500,
                "counts": {"catalyst": 750000},
                "example": true,
            },
        },
    });
    std::fs::write(&path, serde_json::to_vec_pretty(&state).unwrap()).unwrap();
    path
}

#[test]
fn import_state_writes_only_the_planner_state_file() {
    let folder = tempfile::tempdir().unwrap();
    let file = export_file(folder.path());
    let profile = folder.path().join("profile");
    let output = Command::new(env!("CARGO_BIN_EXE_vision"))
        .args([
            "import-state",
            "--file",
            file.to_str().unwrap(),
            "--profile",
            profile.to_str().unwrap(),
            "--json",
        ])
        .output()
        .expect("run vision import-state");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "stdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let report: Value = serde_json::from_str(stdout.trim()).expect("one JSON report");
    assert_eq!(
        report["accepted"],
        json!([
            "vision-gear-v1",
            "vision.craft.roadmap.v1",
            "vision.craft.workspace.v1",
            "vision-cp-plan-v1"
        ])
    );
    assert_eq!(report["gear_builds"], json!(1));
    assert_eq!(report["dry_run"], json!(false));
    assert_eq!(
        report["state"],
        json!(profile.join("planner-state.json").display().to_string())
    );
    let state: Value = serde_json::from_slice(
        &std::fs::read(profile.join("planner-state.json")).expect("state file"),
    )
    .unwrap();
    assert_eq!(state["schema"], json!(1));
    assert_eq!(state["gear"]["builds"][0]["id"], json!("b1"));
    assert_eq!(state["roadmap"]["goals"]["x"], json!(1));
    assert_eq!(state["workflow"], json!("timers"));
    assert_eq!(state["cp_plan"]["counts"]["catalyst"], json!(750000));
    assert_eq!(state["cp_plan"]["cp"], json!(490));
    assert_eq!(state["cp_plan"]["target"], json!(500));
    assert_eq!(state["cp_plan"]["example"], json!(true));
    assert!(
        !profile.join("loot-history.sqlite3").exists(),
        "the import must not create a ledger"
    );
}

#[test]
fn a_dry_run_writes_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let file = export_file(folder.path());
    let profile = folder.path().join("profile");
    let output = Command::new(env!("CARGO_BIN_EXE_vision"))
        .args([
            "import-state",
            "--file",
            file.to_str().unwrap(),
            "--profile",
            profile.to_str().unwrap(),
            "--dry-run",
        ])
        .output()
        .expect("run vision import-state --dry-run");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("nothing written"));
    assert!(!profile.join("planner-state.json").exists());
    assert!(!profile.join("loot-history.sqlite3").exists());
}

#[test]
fn an_unknown_export_is_refused_without_a_file() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("unknown.json");
    std::fs::write(&file, br#"{"hello":"world"}"#).unwrap();
    let profile = folder.path().join("profile");
    let output = Command::new(env!("CARGO_BIN_EXE_vision"))
        .args([
            "import-state",
            "--file",
            file.to_str().unwrap(),
            "--profile",
            profile.to_str().unwrap(),
        ])
        .output()
        .expect("run vision import-state");
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("known planner key"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!profile.join("planner-state.json").exists());
}
