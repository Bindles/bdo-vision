//! Real-process lifecycle tests for the native bridge and desktop shell.
//!
//! These tests use disposable profiles. They prove the capture owner holds the
//! profile lock while the bridge listens, that a second process is refused, and
//! that a clean exit or a failed start releases the lock for the next owner.

#![cfg(windows)]

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, MutexGuard, mpsc};
use std::time::Duration;
use vision_store::{ProfileLock, StoreError};

/// One desktop process at a time. The tests use separate profiles, but four
/// hidden shells at once add avoidable load to the other window smoke tests.
static LIFECYCLE_LOCK: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    LIFECYCLE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn read_bridge_url(child: &mut Child) -> u16 {
    let stdout = child.stdout.take().expect("desktop stdout");
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut first = true;
        loop {
            let mut line = String::new();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) if first => {
                    first = false;
                    let _ = sender.send(line);
                }
                Ok(_) => {}
            }
        }
    });
    let line = receiver
        .recv_timeout(Duration::from_secs(10))
        .expect("desktop printed its bridge URL");
    let base = line
        .trim()
        .strip_prefix("bridge: ")
        .expect("the first line is the bridge URL");
    base.rsplit(':')
        .next()
        .and_then(|port| port.parse().ok())
        .expect("bridge URL ends in a port")
}

fn start_desktop(
    profile: &Path,
    settings: &Path,
    planner: &Path,
    models: &Path,
    run_for_ms: u64,
) -> (Child, u16) {
    let run_for = run_for_ms.to_string();
    let mut child = Command::new(env!("CARGO_BIN_EXE_vision"))
        .args([
            "desktop",
            "--profile",
            profile.to_str().unwrap(),
            "--planner",
            planner.to_str().unwrap(),
            "--port",
            "0",
            "--settings",
            settings.to_str().unwrap(),
            "--no-tray",
            "--no-hud",
            "--no-open",
            "--no-tool-reader",
            "--loot-reader",
            "--no-tier2",
            "--models",
            models.to_str().unwrap(),
            "--run-for-ms",
            &run_for,
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start vision desktop");
    let port = read_bridge_url(&mut child);
    (child, port)
}

fn stderr_after_exit(child: &mut Child) -> String {
    let mut error = String::new();
    if let Some(mut stderr) = child.stderr.take() {
        let _ = stderr.read_to_string(&mut error);
    }
    error
}

fn temp_paths() -> (tempfile::TempDir, PathBuf, PathBuf, PathBuf, PathBuf) {
    let temp = tempfile::tempdir().expect("temporary profile");
    let profile = temp.path().join("profile");
    let settings = temp.path().join("shell-settings.json");
    let planner = temp.path().join("missing-planner.html");
    let models = temp.path().join("missing-models");
    (temp, profile, settings, planner, models)
}

#[test]
fn desktop_holds_the_lock_while_listening_and_releases_it_on_clean_exit() {
    let _serial = serial();
    let (_temp, profile, settings, planner, models) = temp_paths();
    let (mut child, port) = start_desktop(&profile, &settings, &planner, &models, 2_500);
    assert!(port > 0, "the bridge must bind a real port");

    let held = ProfileLock::acquire(&profile);
    assert!(
        matches!(held, Err(StoreError::AlreadyRunning(_))),
        "the bridge must hold the profile lock while it listens"
    );

    let second = Command::new(env!("CARGO_BIN_EXE_vision"))
        .args([
            "capture",
            "--profile",
            profile.to_str().unwrap(),
            "--seconds",
            "1",
            "--background",
        ])
        .output()
        .expect("run a second capture owner");
    let second_error = String::from_utf8_lossy(&second.stderr);
    assert!(
        !second.status.success() && second_error.contains("already running"),
        "a second capture owner was not refused: status={} stderr={second_error}",
        second.status
    );

    let status = child.wait().expect("wait for vision desktop");
    let error = stderr_after_exit(&mut child);
    assert!(
        status.success(),
        "desktop failed with {status}\nstderr:\n{error}"
    );
    let released = ProfileLock::acquire(&profile).expect("clean exit releases the profile lock");
    drop(released);
}

#[test]
fn a_second_bridge_is_refused_before_it_can_listen() {
    let _serial = serial();
    let (_temp, profile, settings, planner, models) = temp_paths();
    let (mut child, _port) = start_desktop(&profile, &settings, &planner, &models, 2_500);

    let second = Command::new(env!("CARGO_BIN_EXE_vision"))
        .args([
            "desktop",
            "--profile",
            profile.to_str().unwrap(),
            "--planner",
            planner.to_str().unwrap(),
            "--port",
            "0",
            "--settings",
            settings.to_str().unwrap(),
            "--no-tray",
            "--no-hud",
            "--no-open",
            "--no-tool-reader",
            "--loot-reader",
            "--no-tier2",
            "--models",
            models.to_str().unwrap(),
            "--run-for-ms",
            "300",
        ])
        .output()
        .expect("run a second bridge");
    let second_error = String::from_utf8_lossy(&second.stderr);
    assert!(
        !second.status.success() && second_error.contains("already running"),
        "a second bridge was not refused: status={} stderr={second_error}",
        second.status
    );

    let status = child.wait().expect("wait for vision desktop");
    assert!(status.success(), "desktop exited with {status}");
}

#[test]
fn a_killed_owner_releases_the_lock() {
    let _serial = serial();
    let (_temp, profile, settings, planner, models) = temp_paths();
    let (mut child, _port) = start_desktop(&profile, &settings, &planner, &models, 5_000);
    child.kill().expect("kill the desktop owner");
    child.wait().expect("reap the killed desktop owner");

    let released = ProfileLock::acquire(&profile).expect("the OS releases a killed owner's lock");
    drop(released);
}

#[test]
fn a_failed_start_releases_the_lock_for_the_next_owner() {
    let _serial = serial();
    let (_temp, profile, settings, planner, models) = temp_paths();

    let failed = Command::new(env!("CARGO_BIN_EXE_vision"))
        .args([
            "app",
            "--profile",
            profile.to_str().unwrap(),
            "--planner",
            planner.to_str().unwrap(),
            "--port",
            "0",
            "--tool-reader",
            "--models",
            models.to_str().unwrap(),
            "--no-open",
        ])
        .output()
        .expect("run a bridge that fails after taking the lock");
    let failed_error = String::from_utf8_lossy(&failed.stderr);
    assert!(
        !failed.status.success(),
        "the missing-model bridge unexpectedly succeeded"
    );
    assert!(
        failed_error.contains("model") || failed_error.contains("unavailable"),
        "the failed start did not report its cause: {failed_error}"
    );

    let released =
        ProfileLock::acquire(&profile).expect("a failed start releases the profile lock");
    drop(released);

    let (mut child, _port) = start_desktop(&profile, &settings, &planner, &models, 300);
    let status = child.wait().expect("wait for the recovery desktop");
    let error = stderr_after_exit(&mut child);
    assert!(
        status.success(),
        "the next owner could not start after a failed start: {status}\nstderr:\n{error}"
    );
}
