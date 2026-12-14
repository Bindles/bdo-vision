//! Real-process smoke test for the native P4 shell lifecycle.
//!
//! The tray/HUD are deliberately disabled here: this checks the hidden Win32
//! message window, bridge ownership, reader-free startup and clean shutdown in
//! a normal test process. The visual shell is exercised separately.

#[cfg(windows)]
static DESKTOP_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(windows)]
#[test]
fn desktop_starts_and_stops_without_a_game_or_tray() {
    let _guard = DESKTOP_TEST_LOCK.lock().unwrap();
    let temp = tempfile::tempdir().unwrap();
    let planner = temp.path().join("missing-planner.html");
    let settings = temp.path().join("shell-settings.json");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_vision"))
        .args([
            "desktop",
            "--profile",
            temp.path().join("profile").to_str().unwrap(),
            "--planner",
            planner.to_str().unwrap(),
            "--port",
            "0",
            "--settings",
            settings.to_str().unwrap(),
            "--no-tool-reader",
            "--no-tray",
            "--no-hud",
            "--no-open",
            "--run-for-ms",
            "300",
        ])
        .output()
        .expect("run vision desktop");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "desktop failed\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(stdout.contains("desktop: tray off"), "stdout: {stdout}");
    assert!(stdout.contains("desktop: stopped"), "stdout: {stdout}");
    assert!(
        !settings.exists(),
        "a clean start must not rewrite settings"
    );
}

#[cfg(windows)]
#[test]
fn desktop_creates_the_native_settings_window_and_stops() {
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, GetWindowThreadProcessId, IsWindowVisible,
    };
    use windows::core::w;

    let _guard = DESKTOP_TEST_LOCK.lock().unwrap();
    let temp = tempfile::tempdir().unwrap();
    let settings = temp.path().join("shell-settings.json");
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_vision"))
        .args([
            "desktop",
            "--profile",
            temp.path().join("profile").to_str().unwrap(),
            "--port",
            "0",
            "--settings",
            settings.to_str().unwrap(),
            "--no-tool-reader",
            "--no-tray",
            "--no-hud",
            "--open-settings",
            "--no-open",
            "--run-for-ms",
            "1200",
        ])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("run vision desktop with settings");
    let window = (0..30)
        .find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            let window =
                unsafe { FindWindowW(w!("BdoVisionNativeShell"), w!("BDO Vision settings")) }
                    .ok()?;
            unsafe { IsWindowVisible(window) }
                .as_bool()
                .then_some(window)
        })
        .expect("the native settings window did not become visible");
    let mut owner = 0;
    unsafe {
        GetWindowThreadProcessId(window, Some(&mut owner as *mut u32));
    }
    assert_eq!(
        owner,
        child.id(),
        "settings window belongs to another process"
    );
    let status = child.wait().expect("wait for vision desktop");
    assert!(status.success(), "desktop exited with {status}");
    assert!(!settings.exists(), "opening settings must not rewrite it");
}

#[cfg(windows)]
#[test]
fn desktop_first_hud_hotkey_creates_the_hud_after_no_hud_start() {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_HOTKEY,
    };
    use windows::core::w;

    let _guard = DESKTOP_TEST_LOCK.lock().unwrap();
    let temp = tempfile::tempdir().unwrap();
    let settings = temp.path().join("shell-settings.json");
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_vision"))
        .args([
            "desktop",
            "--profile",
            temp.path().join("profile").to_str().unwrap(),
            "--port",
            "0",
            "--settings",
            settings.to_str().unwrap(),
            "--no-tool-reader",
            "--no-tray",
            "--no-hud",
            "--no-open",
            "--run-for-ms",
            "2500",
        ])
        .spawn()
        .expect("run vision desktop");

    let main = (0..40)
        .find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            unsafe { FindWindowW(w!("BdoVisionNativeShell"), w!("BDO Vision")).ok() }
        })
        .expect("the hidden shell window did not appear");
    let mut owner = 0;
    unsafe {
        GetWindowThreadProcessId(main, Some(&mut owner as *mut u32));
    }
    assert_eq!(owner, child.id(), "shell window belongs to another process");
    assert!(
        unsafe { FindWindowW(w!("BdoVisionNativeShell"), w!("BDO Vision HUD")) }.is_err(),
        "--no-hud created a HUD at startup"
    );

    unsafe {
        PostMessageW(Some(main), WM_HOTKEY, WPARAM(1), LPARAM(0)).expect("post HUD hotkey");
    }
    let hud = (0..20)
        .find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            let hud =
                unsafe { FindWindowW(w!("BdoVisionNativeShell"), w!("BDO Vision HUD")) }.ok()?;
            unsafe { IsWindowVisible(hud) }.as_bool().then_some(hud)
        })
        .expect("the first HUD hotkey did not create a visible HUD");

    unsafe {
        PostMessageW(Some(main), WM_HOTKEY, WPARAM(1), LPARAM(0)).expect("post HUD hotkey again");
    }
    let hidden = (0..20).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(50));
        !unsafe { IsWindowVisible(hud) }.as_bool()
    });
    assert!(hidden, "the second HUD hotkey did not hide the HUD");

    let status = child.wait().expect("wait for vision desktop");
    assert!(status.success(), "desktop exited with {status}");
}
