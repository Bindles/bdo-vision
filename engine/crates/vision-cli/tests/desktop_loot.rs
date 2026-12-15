//! End-to-end desktop loot capture on a synthetic BDO window.
//!
//! This test has two roles. In normal test runs, `synthetic_window_host` sees no
//! environment marker and returns immediately. The ignored outer test copies
//! this test binary to `BlackDesert64.exe`, starts that copy as the window host,
//! then starts the real `vision desktop --loot-reader` process. The desktop
//! process must use Windows Graphics Capture, PP-OCRv6, the evidence tracker and
//! the SQLite ledger; a second `vision capture` must be refused while it owns
//! the profile.
//!
//! The test needs the gitignored PP-OCRv6 assets and a visible desktop session:
//!
//! ```bash
//! cargo test -p vision-cli --test desktop_loot -- --ignored --nocapture
//! ```

#[cfg(windows)]
use std::process::{Child, Command, Stdio};
#[cfg(windows)]
use std::time::Duration;

#[cfg(windows)]
/// The desktop picker chooses one visible BDO window. Two ignored tests with
/// their own synthetic windows must not run at the same time or one desktop
/// can capture the other test's feed.
static WINDOW_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(windows)]
struct HostGuard(Child);

#[cfg(windows)]
impl Drop for HostGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(windows)]
#[test]
fn synthetic_window_host() {
    if std::env::var("VISION_WINDOW_HOST").as_deref() != Ok("1") {
        return;
    }
    run_window_host().expect("synthetic BDO window host");
}

#[cfg(windows)]
#[test]
#[ignore = "requires the gitignored PP-OCRv6 assets and a visible desktop session"]
fn desktop_reads_a_synthetic_bdo_window_into_the_profile() {
    use vision_capture::windows::find_game_windows;

    let _serial = WINDOW_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let engine = manifest.join("..").join("..");
    let models = engine.join("spike/models");
    for path in [
        models.join("paddle_rec.onnx"),
        models.join("dict.txt"),
        models.join("onnxruntime.dll"),
    ] {
        assert!(path.is_file(), "missing test asset: {}", path.display());
    }

    let temp = tempfile::tempdir().expect("temp profile");
    let catalog = temp.path().join("catalog.json");
    std::fs::write(
        &catalog,
        r#"["Black Stone","Cron Stone","Milk","Aloe","Black Pearl"]"#,
    )
    .expect("write the synthetic catalog");
    let host_exe = temp.path().join("BlackDesert64.exe");
    let current = std::env::current_exe().expect("current test executable");
    std::fs::hard_link(&current, &host_exe)
        .or_else(|_| std::fs::copy(&current, &host_exe).map(|_| ()))
        .expect("copy the test binary as a BDO-named window host");
    let host = Command::new(&host_exe)
        .args(["--exact", "synthetic_window_host", "--nocapture"])
        .env("VISION_WINDOW_HOST", "1")
        .env("VISION_WINDOW_HOLD_MS", "16000")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("start the synthetic BDO window");
    let _host = HostGuard(host);
    let host_pid = _host.0.id();
    let window = (0..80)
        .find_map(|_| {
            std::thread::sleep(Duration::from_millis(100));
            find_game_windows()
                .into_iter()
                .find(|window| window.pid == host_pid)
        })
        .expect("the synthetic BDO window was not discoverable");
    assert!(window.visible && !window.minimized);

    let profile = temp.path().join("profile");
    let settings = temp.path().join("shell-settings.json");
    let planner = temp.path().join("missing-planner.html");
    let mut desktop = Command::new(env!("CARGO_BIN_EXE_vision"))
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
            "--feed",
            "chat",
            "--bands",
            "ink",
            "--rows",
            "12",
            "--scan-ms",
            "100",
            "--region",
            "0,0,560,360",
            "--background",
            "--verbose",
            "--models",
            models.to_str().unwrap(),
            "--catalog",
            catalog.to_str().unwrap(),
            "--run-for-ms",
            "10000",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start vision desktop with the loot producer");

    // The bridge owns the same profile lock as capture. A second reader must
    // fail before it opens the game window or the model.
    std::thread::sleep(Duration::from_millis(1500));
    if let Some(status) = desktop.try_wait().expect("check the desktop process") {
        use std::io::Read as _;
        let mut error = String::new();
        if let Some(mut stderr) = desktop.stderr.take() {
            let _ = stderr.read_to_string(&mut error);
        }
        panic!("desktop exited before the lock check: {status}\nstderr:\n{error}");
    }
    let second = Command::new(env!("CARGO_BIN_EXE_vision"))
        .args([
            "capture",
            "--profile",
            profile.to_str().unwrap(),
            "--seconds",
            "1",
            "--background",
            "--region",
            "0,0,560,360",
            "--models",
            models.to_str().unwrap(),
            "--catalog",
            catalog.to_str().unwrap(),
        ])
        .output()
        .expect("run the second capture owner");
    let second_error = String::from_utf8_lossy(&second.stderr);
    assert!(
        !second.status.success() && second_error.contains("already running"),
        "a second capture owner was not refused: status={} stderr={second_error}",
        second.status
    );

    let output = desktop.wait_with_output().expect("wait for vision desktop");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "desktop failed with {}\nstdout:\n{stdout}\nstderr:\n{stderr}",
        output.status
    );
    assert!(
        stdout.contains("loot producer"),
        "the desktop did not report its loot producer\nstdout:\n{stdout}"
    );

    let store = vision_store::Store::open(profile.join("loot-history.sqlite3"))
        .expect("open the synthetic profile ledger");
    let rows = store.rows(20).expect("read the ledger");
    assert_eq!(
        rows.len(),
        1,
        "chat must not count its baseline rows: {rows:?}\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(rows[0].item, "Black Pearl");
    assert_eq!(rows[0].quantity, 5);
    assert_eq!(rows[0].source, "OCR");
    assert_eq!(rows[0].session, "live");
    assert_eq!(rows[0].kind, "Drop");
}

#[cfg(windows)]
#[test]
#[ignore = "requires the gitignored PP-OCRv6 assets and a visible desktop session"]
fn desktop_reads_the_item_log_and_rare_log() {
    use vision_capture::windows::find_game_windows;

    let _serial = WINDOW_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let engine = manifest.join("..").join("..");
    let models = engine.join("spike/models");
    for path in [
        models.join("paddle_rec.onnx"),
        models.join("dict.txt"),
        models.join("onnxruntime.dll"),
    ] {
        assert!(path.is_file(), "missing test asset: {}", path.display());
    }
    let temp = tempfile::tempdir().expect("temp log profile");
    let catalog = temp.path().join("catalog.json");
    std::fs::write(
        &catalog,
        r#"["Black Stone","Cron Stone","Milk","Aloe","Black Pearl"]"#,
    )
    .expect("write the synthetic catalog");
    let host_exe = temp.path().join("BlackDesert64.exe");
    let current = std::env::current_exe().expect("current test executable");
    std::fs::hard_link(&current, &host_exe)
        .or_else(|_| std::fs::copy(&current, &host_exe).map(|_| ()))
        .expect("copy the test binary as a BDO-named window host");
    for (feed, kind) in [("item-log", "Drop"), ("rare-log", "Rare drop")] {
        // A fresh window per feed: the host scrolls once, after four seconds.
        let host = Command::new(&host_exe)
            .args(["--exact", "synthetic_window_host", "--nocapture"])
            .env("VISION_WINDOW_HOST", "1")
            .env("VISION_WINDOW_STYLE", "bare")
            .env("VISION_WINDOW_HOLD_MS", "9000")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("start the synthetic BDO window");
        let _host = HostGuard(host);
        let host_pid = _host.0.id();
        (0..80)
            .find_map(|_| {
                std::thread::sleep(Duration::from_millis(100));
                find_game_windows()
                    .into_iter()
                    .find(|window| window.pid == host_pid)
            })
            .expect("the synthetic BDO window was not discoverable");

        let profile = temp.path().join(format!("profile-{feed}"));
        let output = Command::new(env!("CARGO_BIN_EXE_vision"))
            .args([
                "desktop",
                "--profile",
                profile.to_str().unwrap(),
                "--planner",
                temp.path().join("missing-planner.html").to_str().unwrap(),
                "--port",
                "0",
                "--settings",
                temp.path()
                    .join(format!("settings-{feed}.json"))
                    .to_str()
                    .unwrap(),
                "--no-tray",
                "--no-hud",
                "--no-open",
                "--no-tool-reader",
                "--loot-reader",
                "--no-tier2",
                "--feed",
                feed,
                "--bands",
                "ink",
                "--rows",
                "12",
                "--scan-ms",
                "100",
                "--region",
                "0,0,560,360",
                "--background",
                "--models",
                models.to_str().unwrap(),
                "--catalog",
                catalog.to_str().unwrap(),
                "--run-for-ms",
                "6500",
            ])
            .output()
            .expect("run vision desktop for the log feed");
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success(),
            "{feed} desktop failed with {}\nstdout:\n{stdout}\nstderr:\n{stderr}",
            output.status
        );
        let store = vision_store::Store::open(profile.join("loot-history.sqlite3"))
            .unwrap_or_else(|error| panic!("open the {feed} ledger: {error}"));
        let rows = store.rows(20).expect("read the log ledger");
        assert_eq!(
            rows.len(),
            5,
            "{feed} should count four baseline rows and one scrolled row: {rows:?}\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        assert_eq!(
            rows.iter().filter(|row| row.item == "Black Pearl").count(),
            1,
            "{feed} counted the scrolled drop more than once: {rows:?}"
        );
        assert!(
            rows.iter().all(|row| row.kind == kind),
            "{feed} wrote the wrong event kind: {rows:?}"
        );
    }
}

#[cfg(windows)]
#[test]
#[ignore = "requires the gitignored PP-OCRv6 assets and synthetic frames"]
fn replay_every_existing_frame_fixture() {
    let _serial = WINDOW_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let engine = manifest.join("..").join("..");
    let models = engine.join("spike/models");
    for path in [
        models.join("paddle_rec.onnx"),
        models.join("dict.txt"),
        models.join("onnxruntime.dll"),
    ] {
        assert!(path.is_file(), "missing test asset: {}", path.display());
    }
    let temp = tempfile::tempdir().expect("temp fixture catalog");
    let trade_catalog = temp.path().join("trade-names.json");
    std::fs::write(
        &trade_catalog,
        r#"["Black Stone","Ash Sap","Antidote Elixir"]"#,
    )
    .expect("write the trade catalog");

    let mut expected = std::collections::BTreeMap::new();
    expected.insert(
        "chat-frames",
        (
            "chat",
            Some(engine.join("spike/chat-names.json")),
            vec![("Black Stone", 7)],
        ),
    );
    expected.insert(
        "mixed-frames",
        (
            "chat",
            Some(engine.join("spike/mixed-names.json")),
            vec![("Aloe Cookie", 6)],
        ),
    );
    expected.insert(
        "wrap-frames",
        (
            "chat",
            Some(engine.join("spike/chat-names.json")),
            vec![("Aloe", 2)],
        ),
    );
    expected.insert(
        "replay-frames",
        (
            "item-log",
            Some(engine.join("spike/replay-names.json")),
            vec![
                ("Black Stone", 10),
                ("Cron Stone", 5),
                ("Memory Fragment", 2),
                ("Sharp Black Crystal Shard", 3),
                ("Elixir of Demihuman Hunt", 4),
                ("Ancient Iron Coin", 1),
                ("Ancient Iron Coin", 7),
            ],
        ),
    );
    expected.insert(
        "trade-frames",
        (
            "item-log",
            Some(trade_catalog.clone()),
            vec![
                ("Black Stone", 5),
                ("Ash Sap", 9),
                ("Antidote Elixir", 3),
                ("Black Stone", 8),
            ],
        ),
    );

    let mut present = Vec::new();
    for entry in std::fs::read_dir(engine.join("spike")).expect("read spike fixtures") {
        let path = entry.expect("fixture entry").path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if path.is_dir() && name.ends_with("-frames") {
            assert!(
                expected.contains_key(name.as_ref()),
                "new fixture {name} has no expected events; add it to this manifest"
            );
            present.push(name.into_owned());
        }
    }
    present.sort();
    assert_eq!(present.len(), expected.len(), "fixtures: {present:?}");

    for (name, (feed, catalog, events)) in expected {
        let frames = engine.join("spike").join(name);
        assert!(frames.is_dir(), "missing fixture {name}");
        let mut command = Command::new(env!("CARGO_BIN_EXE_vision"));
        command.args([
            "replay",
            "--frames",
            frames.to_str().unwrap(),
            "--model",
            models.join("paddle_rec.onnx").to_str().unwrap(),
            "--dict",
            models.join("dict.txt").to_str().unwrap(),
            "--runtime",
            models.join("onnxruntime.dll").to_str().unwrap(),
            "--feed",
            feed,
            "--bands",
            "ink",
            "--rows",
            "12",
            "--verbose",
        ]);
        if let Some(catalog) = catalog {
            command.args(["--catalog", catalog.to_str().unwrap()]);
        }
        let output = command
            .output()
            .unwrap_or_else(|error| panic!("replay {name}: {error}"));
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success(),
            "replay {name} failed\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        assert!(
            stdout.contains("replay: frames ") && !stdout.contains("replay: frames 0 "),
            "replay {name} read no frames\nstdout:\n{stdout}"
        );
        assert!(
            stdout.contains("ambiguous_frames 0"),
            "replay {name} counted an ambiguous frame\nstdout:\n{stdout}"
        );
        let mut actual: Vec<(String, u32)> = stdout
            .lines()
            .filter(|line| !line.starts_with("frame ") && !line.starts_with("replay:"))
            .filter_map(|line| {
                let (item, quantity) = line.rsplit_once(" x")?;
                Some((item.to_owned(), quantity.parse::<u32>().ok()?))
            })
            .collect();
        let mut expected: Vec<(String, u32)> = events
            .into_iter()
            .map(|(item, quantity)| (item.to_owned(), quantity))
            .collect();
        actual.sort();
        expected.sort();
        assert_eq!(actual, expected, "replay {name}\nstdout:\n{stdout}");
    }
}

#[cfg(windows)]
fn run_window_host() -> Result<(), Box<dyn std::error::Error>> {
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        BitBlt, CLEARTYPE_QUALITY, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW,
        CreateSolidBrush, DEFAULT_CHARSET, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DeleteDC,
        DeleteObject, DrawTextW, FONT_CLIP_PRECISION, FONT_OUTPUT_PRECISION, FillRect, GetDC,
        HGDIOBJ, ReleaseDC, SRCCOPY, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
        UpdateWindow,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, MSG, PM_REMOVE,
        PeekMessageW, RegisterClassW, SW_SHOWNA, ShowWindow, TranslateMessage, WINDOW_EX_STYLE,
        WNDCLASSW, WS_POPUP, WS_VISIBLE,
    };
    use windows::core::w;

    const WIDTH: i32 = 560;
    const HEIGHT: i32 = 360;
    let hold_ms: u64 = std::env::var("VISION_WINDOW_HOLD_MS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(12_000);

    unsafe extern "system" fn window_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
    }

    unsafe fn paint(hwnd: HWND, rows: &[&str]) {
        unsafe {
            // Draw the whole frame into a memory bitmap, then present it in one
            // BitBlt. Clearing the visible window first can give WGC a torn
            // half-painted frame, which is not representative of the game.
            let dc = GetDC(Some(hwnd));
            let memory = CreateCompatibleDC(Some(dc));
            let bitmap = CreateCompatibleBitmap(dc, WIDTH, HEIGHT);
            let previous_bitmap = SelectObject(memory, HGDIOBJ(bitmap.0));
            let background = CreateSolidBrush(COLORREF(0x0014_0e10));
            let area = RECT {
                left: 0,
                top: 0,
                right: WIDTH,
                bottom: HEIGHT,
            };
            FillRect(memory, &area, background);
            let _ = DeleteObject(background.into());
            let _ = SetBkMode(memory, TRANSPARENT);
            let _ = SetTextColor(memory, COLORREF(0x00f0_f0f0));
            let font = CreateFontW(
                -24,
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                FONT_OUTPUT_PRECISION(0),
                FONT_CLIP_PRECISION(0),
                CLEARTYPE_QUALITY,
                0,
                w!("Segoe UI"),
            );
            let previous_font = SelectObject(memory, HGDIOBJ(font.0));
            for (index, row) in rows.iter().enumerate() {
                let mut text: Vec<u16> = row.encode_utf16().collect();
                let mut rect = RECT {
                    left: 24,
                    top: 26 + index as i32 * 76,
                    right: WIDTH - 24,
                    bottom: 26 + index as i32 * 76 + 44,
                };
                let _ = DrawTextW(
                    memory,
                    &mut text,
                    &mut rect,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
                );
            }
            let _ = SelectObject(memory, previous_font);
            let _ = DeleteObject(font.into());
            let _ = BitBlt(dc, 0, 0, WIDTH, HEIGHT, Some(memory), 0, 0, SRCCOPY);
            let _ = SelectObject(memory, previous_bitmap);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(memory);
            let _ = ReleaseDC(Some(hwnd), dc);
            let _ = UpdateWindow(hwnd);
        }
    }

    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = w!("VisionDesktopLootWindow");
        let window_class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: windows::Win32::Foundation::HINSTANCE(instance.0),
            lpszClassName: class,
            ..Default::default()
        };
        if RegisterClassW(&window_class) == 0 {
            return Err("RegisterClassW failed".into());
        }
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            w!("Black Desert"),
            WS_POPUP | WS_VISIBLE,
            80,
            80,
            WIDTH,
            HEIGHT,
            None,
            None,
            Some(windows::Win32::Foundation::HINSTANCE(instance.0)),
            None,
        )?;
        let _ = ShowWindow(hwnd, SW_SHOWNA);
        let bare = std::env::var("VISION_WINDOW_STYLE").as_deref() == Ok("bare");
        let (baseline, scrolled) = if bare {
            (
                ["Black Stone x 7", "Cron Stone x 3", "Milk x 12", "Aloe x 2"],
                ["Cron Stone x 3", "Milk x 12", "Aloe x 2", "Black Pearl x 5"],
            )
        } else {
            (
                [
                    "You have obtained [Black Stone] x 7",
                    "You have obtained [Cron Stone] x 3",
                    "You have obtained [Milk] x 12",
                    "You have obtained [Aloe] x 2",
                ],
                [
                    "You have obtained [Cron Stone] x 3",
                    "You have obtained [Milk] x 12",
                    "You have obtained [Aloe] x 2",
                    "You have obtained [Black Pearl] x 5",
                ],
            )
        };
        let started = Instant::now();
        paint(hwnd, &baseline);
        let mut scrolled_once = false;
        let mut message = MSG::default();
        while started.elapsed() < Duration::from_millis(hold_ms) {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            if !scrolled_once && started.elapsed() >= Duration::from_secs(4) {
                paint(hwnd, &scrolled);
                scrolled_once = true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = DestroyWindow(hwnd);
    }
    Ok(())
}
