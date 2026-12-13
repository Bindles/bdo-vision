//! Real-process smoke tests for the native planner host.
//!
//! Each window is shown briefly and then closes through `--run-for-ms`. Windows
//! are found by the child process ID, so the tests can run together. The
//! diagnostic mode also prints one compact `planner: page` line after each load;
//! the CP test uses that line to check the active view without reading GDI
//! pixels. Rendering and selection have separate pure tests.

#[cfg(windows)]
use windows::Win32::Foundation::{HWND, LPARAM};
#[cfg(windows)]
use windows::core::BOOL;

/// Find the visible planner window that belongs to `pid`. The class and title
/// are shared by every planner process, so the PID is the only safe filter when
/// smoke tests run in parallel.
#[cfg(windows)]
fn planner_window_for(pid: u32) -> Option<HWND> {
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetWindowThreadProcessId, IsWindowVisible,
    };

    struct Search {
        pid: u32,
        found: Option<HWND>,
    }

    unsafe extern "system" fn visit(window: HWND, lparam: LPARAM) -> BOOL {
        let search = unsafe { &mut *(lparam.0 as *mut Search) };
        let mut owner = 0u32;
        unsafe { GetWindowThreadProcessId(window, Some(&mut owner as *mut u32)) };
        if owner != search.pid || !unsafe { IsWindowVisible(window) }.as_bool() {
            return true.into();
        }
        let mut class = [0u16; 64];
        let length = unsafe { GetClassNameW(window, &mut class) };
        if length > 0 && String::from_utf16_lossy(&class[..length as usize]) == "BdoVisionPlanner" {
            search.found = Some(window);
            return false.into();
        }
        true.into()
    }

    let mut search = Search { pid, found: None };
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM(&mut search as *mut Search as isize));
    }
    search.found
}

#[cfg(windows)]
fn wait_for_planner_window(pid: u32) -> HWND {
    (0..100)
        .find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            planner_window_for(pid)
        })
        .expect("the native planner window did not become visible")
}

/// Start one real planner host with the diagnostic limit. Both tests use the
/// same pipes so a failure always includes the child's stdout and stderr.
#[cfg(windows)]
fn spawn_planner(profile: &std::path::Path, run_for_ms: u64) -> std::process::Child {
    let run_for = run_for_ms.to_string();
    std::process::Command::new(env!("CARGO_BIN_EXE_vision"))
        .args([
            "planner",
            "--profile",
            profile.to_str().expect("profile path is UTF-8"),
            "--run-for-ms",
            &run_for,
        ])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("run vision planner")
}

/// Post the same `WM_KEYDOWN` that a physical key sends. The child's message
/// loop dispatches it through the real focus and input handlers.
#[cfg(windows)]
fn post_key(window: HWND, key: u16) {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_KEYDOWN};

    unsafe {
        PostMessageW(Some(window), WM_KEYDOWN, WPARAM(key as usize), LPARAM(0))
            .expect("post a planner key");
    }
}

/// Click the center of one CP target preset in the real window. The layout is
/// the same physical-pixel layout the window uses, so the hit test is real.
#[cfg(windows)]
fn click_cp_preset(window: HWND, index: usize) {
    use windows::Win32::Foundation::{LPARAM, RECT, WPARAM};
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClientRect, PostMessageW, WM_LBUTTONDOWN, WM_LBUTTONUP,
    };

    let mut area = RECT::default();
    unsafe {
        GetClientRect(window, &mut area).expect("read the planner client area");
    }
    let scale = unsafe { GetDpiForWindow(window) } as f32 / 96.0;
    let layout = vision_ui::planner::PlannerLayout::for_page(
        area.right as f32,
        area.bottom as f32,
        scale,
        true,
    );
    let form = layout
        .cp_form
        .as_ref()
        .expect("the CP form must be laid out");
    let preset = form.presets[index];
    let x = (preset.x + preset.width / 2.0) as isize;
    let y = (preset.y + preset.height / 2.0) as isize;
    let point = LPARAM((y << 16) | (x & 0xffff));
    unsafe {
        PostMessageW(Some(window), WM_LBUTTONDOWN, WPARAM(1), point)
            .expect("post the preset mouse down");
        PostMessageW(Some(window), WM_LBUTTONUP, WPARAM(0), point)
            .expect("post the preset mouse up");
    }
}

#[cfg(windows)]
fn click_imperial_mastery(window: HWND) {
    use windows::Win32::Foundation::{LPARAM, RECT, WPARAM};
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClientRect, PostMessageW, WM_LBUTTONDOWN, WM_LBUTTONUP,
    };

    let mut area = RECT::default();
    unsafe {
        GetClientRect(window, &mut area).expect("read the planner client area");
    }
    let scale = unsafe { GetDpiForWindow(window) } as f32 / 96.0;
    let layout = vision_ui::planner::PlannerLayout::for_page(
        area.right as f32,
        area.bottom as f32,
        scale,
        false,
    );
    let field = layout.imperial_controls.mastery;
    let x = (field.x + field.width / 2.0) as isize;
    let y = (field.y + field.height / 2.0) as isize;
    let point = LPARAM((y << 16) | (x & 0xffff));
    unsafe {
        PostMessageW(Some(window), WM_LBUTTONDOWN, WPARAM(1), point)
            .expect("post the mastery mouse down");
        PostMessageW(Some(window), WM_LBUTTONUP, WPARAM(0), point)
            .expect("post the mastery mouse up");
    }
}

#[cfg(windows)]
fn click_market_control(window: HWND, control: &str) {
    use windows::Win32::Foundation::{LPARAM, RECT, WPARAM};
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClientRect, PostMessageW, WM_LBUTTONDOWN, WM_LBUTTONUP,
    };

    let mut area = RECT::default();
    unsafe {
        GetClientRect(window, &mut area).expect("read the planner client area");
    }
    let scale = unsafe { GetDpiForWindow(window) } as f32 / 96.0;
    let layout = vision_ui::planner::PlannerLayout::for_page(
        area.right as f32,
        area.bottom as f32,
        scale,
        false,
    );
    let field = match control {
        "EU" => layout.market_controls.eu,
        "RELOAD" => layout.market_controls.reload,
        _ => layout.market_controls.na,
    };
    let x = (field.x + field.width / 2.0) as isize;
    let y = (field.y + field.height / 2.0) as isize;
    let point = LPARAM((y << 16) | (x & 0xffff));
    unsafe {
        PostMessageW(Some(window), WM_LBUTTONDOWN, WPARAM(1), point)
            .expect("post the region mouse down");
        PostMessageW(Some(window), WM_LBUTTONUP, WPARAM(0), point)
            .expect("post the region mouse up");
    }
}

#[cfg(windows)]
#[test]
fn planner_opens_a_big_drops_window_and_stops() {
    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path().join("profile");
    let history = profile.join("loot-history.sqlite3");
    {
        let mut store = vision_store::Store::open(&history).unwrap();
        store
            .add(
                "Archaeologist's Map Piece",
                1,
                "OCR",
                "s1",
                "Drop",
                Some("2026-12-09T10:00:00+00:00"),
            )
            .unwrap();
    }
    let child = spawn_planner(&profile, 3000);
    let _window = wait_for_planner_window(child.id());
    let output = child.wait_with_output().expect("wait for vision planner");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "planner failed\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        stdout.contains("planner: read-only Big Drops, CP, Imperial and Market views"),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("planner: stopped"), "stdout: {stdout}");
    let prefix = "planner: page ";
    let trace: serde_json::Value = stdout
        .lines()
        .find_map(|line| line.strip_prefix(prefix))
        .map(|line| serde_json::from_str(line).expect("parse the Big Drops page summary"))
        .expect("the Big Drops page must trace after loading");
    assert_eq!(trace["view"], "big-drops");
    assert_eq!(trace["rows"], 1);
    assert_eq!(trace["heat"]["title"], "TROPHY SECURED");
    assert_eq!(trace["heat"]["score"], 30);
    assert_eq!(trace["comparisons"], 18);
    let store = vision_store::Store::open_read_only(&history).unwrap();
    assert_eq!(
        store.count().unwrap(),
        1,
        "the planner must not add or remove a loot row"
    );
}

/// Import a CP plan into a disposable profile, launch the real host, switch to
/// CP Intelligence with the same keys a user presses, and edit the target and
/// counts through the real input handlers. The imported leaf count is absent,
/// so the unknown state is part of the test, and the import is marked as the
/// browser example, so the first edit must clear that label. The diagnostic
/// summary must show the imported values and the edited values separately,
/// every market price must stay `Unpriced`, and the profile must still hold no
/// ledger.
#[cfg(windows)]
#[test]
fn planner_edits_the_imported_cp_plan_without_a_ledger() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        VK_0, VK_2, VK_6, VK_9, VK_BACK, VK_END, VK_F5, VK_RETURN, VK_TAB,
    };

    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path().join("profile");
    let mut entries = serde_json::Map::new();
    entries.insert(
        vision_planners::browser_state::CP_PLAN_KEY.to_owned(),
        serde_json::json!({
            "cp": 490,
            "percent": 19.26,
            "target": 500,
            "counts": {"catalyst": 750_000, "witch": 0},
            "example": true
        }),
    );
    vision_planners::native_state::save(
        &profile,
        &vision_planners::browser_state::import_storage(&entries),
    )
    .unwrap();
    let history = profile.join("loot-history.sqlite3");
    assert!(!history.exists(), "the fixture must not hold a ledger");

    let child = spawn_planner(&profile, 10_000);
    let window = wait_for_planner_window(child.id());
    post_key(window, VK_TAB.0);
    post_key(window, VK_END.0);
    // The CP page reads planner-state.json on the loader thread. Let that load
    // finish before the first Tab, so focus enters the CP inputs in order.
    std::thread::sleep(std::time::Duration::from_millis(1_000));

    // The real mouse path: preset 510 focuses the target and starts a draft.
    // The first digit replaces that draft, then 600 becomes the new target.
    click_cp_preset(window, 1);
    for key in [VK_6, VK_0, VK_0] {
        post_key(window, key.0);
    }
    post_key(window, VK_RETURN.0);

    // Target -> catalyst -> witch -> leaf. Backspace on a fresh draft clears
    // the witch count, so it stays unknown instead of becoming zero.
    post_key(window, VK_TAB.0);
    for key in [VK_9, VK_9] {
        post_key(window, key.0);
    }
    post_key(window, VK_RETURN.0);
    post_key(window, VK_TAB.0);
    post_key(window, VK_BACK.0);
    post_key(window, VK_RETURN.0);
    post_key(window, VK_TAB.0);
    for key in [VK_2, VK_0] {
        post_key(window, key.0);
    }
    post_key(window, VK_RETURN.0);

    // F5 reloads planner-state.json and discards every local edit.
    post_key(window, VK_F5.0);

    let output = child.wait_with_output().expect("wait for vision planner");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "planner failed\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );

    let prefix = "planner: page ";
    let traces: Vec<serde_json::Value> = stdout
        .lines()
        .filter(|line| line.starts_with(prefix) && line.contains("\"view\":\"cp\""))
        .map(|line| {
            serde_json::from_str(line.trim_start_matches(prefix))
                .expect("parse the CP page summary")
        })
        .collect();
    assert!(
        traces.len() >= 4,
        "the host must trace the loaded, preset, edited and reloaded CP pages\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let imported = &traces[0];
    assert_eq!(imported["state"], "ready");
    assert_eq!(imported["cp"], 490);
    assert_eq!(imported["target"], 500);
    assert_eq!(imported["remaining"], 10);
    assert_eq!(imported["counts"]["catalyst"], 750_000);
    assert_eq!(imported["counts"]["witch"], 0);
    assert_eq!(imported["counts"]["leaf"], serde_json::Value::Null);
    assert_eq!(imported["edited"], false);
    assert_eq!(imported["example"], true);
    assert_eq!(imported["plan_supported"], true);
    assert!(imported["required_batches"].as_i64().unwrap() > 0);
    assert!(imported["required_xp"].as_f64().unwrap() > 0.0);
    assert!((imported["target_progress"].as_f64().unwrap() - 490.1926 / 500.0).abs() < 1e-9);
    let catalyst_required = imported["stock_cover"]["catalyst"]["required"]
        .as_i64()
        .unwrap();
    assert!(catalyst_required > 0);
    assert_eq!(
        imported["stock_cover"]["catalyst"]["used"],
        catalyst_required
    );
    assert_eq!(imported["stock_cover"]["catalyst"]["shortage"], 0);
    assert_eq!(imported["stock_cover"]["catalyst"]["percent"], 100);
    assert_eq!(
        imported["stock_cover"]["catalyst"]["spare"],
        750_000 - catalyst_required
    );
    let witch_required = imported["stock_cover"]["witch"]["required"]
        .as_i64()
        .unwrap();
    assert_eq!(imported["stock_cover"]["witch"]["used"], 0);
    assert_eq!(imported["stock_cover"]["witch"]["shortage"], witch_required);
    assert_eq!(imported["stock_cover"]["witch"]["percent"], 0);
    assert_eq!(imported["stock_cover"]["leaf"], serde_json::Value::Null);

    let preset = traces
        .iter()
        .find(|trace| trace["target"] == 510)
        .expect("the preset click page");
    assert_eq!(preset["edited"], true);
    assert_eq!(preset["example"], false);

    let page = traces
        .iter()
        .rev()
        .find(|trace| trace["counts"]["leaf"] == 20)
        .expect("the final edited CP page");
    assert_eq!(page["state"], "ready");
    assert_eq!(page["cp"], 490);
    assert_eq!(page["target"], 600);
    assert_eq!(page["remaining"], 110);
    assert_eq!(page["edited"], true);
    assert_eq!(
        page["example"], false,
        "a local edit must clear the browser example label"
    );
    assert_eq!(page["counts"]["catalyst"], 99);
    assert_eq!(page["counts"]["witch"], serde_json::Value::Null);
    assert_eq!(page["counts"]["leaf"], 20);
    let need = vision_planners::cp::to_target(490, 19.26, 600);
    let expected = ((need - 1e-7).max(0.0) / 900.0).ceil() as i64;
    assert_eq!(page["plan_supported"], true);
    assert_eq!(page["required_batches"], expected);
    assert!((page["required_xp"].as_f64().unwrap() - need).abs() < 1e-6);
    let catalyst_required = expected * 10;
    let catalyst_used = 99.min(catalyst_required);
    assert_eq!(
        page["stock_cover"]["catalyst"]["required"],
        catalyst_required
    );
    assert_eq!(page["stock_cover"]["catalyst"]["used"], catalyst_used);
    assert_eq!(page["stock_cover"]["catalyst"]["spare"], 99 - catalyst_used);
    assert_eq!(
        page["stock_cover"]["catalyst"]["shortage"],
        catalyst_required - catalyst_used
    );
    assert_eq!(
        page["stock_cover"]["catalyst"]["percent"],
        catalyst_used * 100 / catalyst_required
    );
    assert_eq!(page["stock_cover"]["witch"], serde_json::Value::Null);
    let leaf_required = expected * 20;
    let leaf_used = 20.min(leaf_required);
    assert_eq!(page["stock_cover"]["leaf"]["required"], leaf_required);
    assert_eq!(page["stock_cover"]["leaf"]["used"], leaf_used);
    assert_eq!(
        page["stock_cover"]["leaf"]["shortage"],
        leaf_required - leaf_used
    );
    assert_eq!(
        page["stock_cover"]["leaf"]["percent"],
        leaf_used * 100 / leaf_required
    );
    assert_eq!(page["imported"]["target"], 500);
    assert_eq!(page["imported"]["counts"]["catalyst"], 750_000);
    assert_eq!(page["imported"]["counts"]["witch"], 0);
    assert_eq!(page["imported"]["counts"]["leaf"], serde_json::Value::Null);
    assert_eq!(page["values"]["catalyst"], "Unpriced");
    assert_eq!(page["values"]["witch"], "Unpriced");
    assert_eq!(page["values"]["leaf"], "Unpriced");
    assert_eq!(
        page["unpriced"], 3,
        "every byproduct must stay unpriced after an edit"
    );

    let reloaded = traces.last().expect("the reloaded CP page");
    assert_eq!(reloaded["target"], 500);
    assert_eq!(reloaded["counts"]["catalyst"], 750_000);
    assert_eq!(reloaded["counts"]["witch"], 0);
    assert_eq!(reloaded["counts"]["leaf"], serde_json::Value::Null);
    assert_eq!(reloaded["edited"], false);
    assert_eq!(reloaded["example"], true);
    assert_eq!(reloaded["plan_supported"], true);

    assert!(!history.exists(), "the CP edits must not create a ledger");
    let mut files: Vec<String> = std::fs::read_dir(&profile)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    files.sort();
    assert_eq!(
        files,
        vec!["planner-state.json".to_owned()],
        "a CP edit must not write a ledger, quote cache or settings file"
    );
}

/// The Imperial page loads without a ledger, keeps every price unknown, and
/// applies the real keyboard filters. A mastery edit reloads the rankings on
/// the background loader, and the trace proves the daily maximum comes from the
/// imported CP while actual deliveries stay unrecorded.
#[cfg(windows)]
#[test]
fn planner_loads_imperial_with_unknown_prices_and_local_filters() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        VK_0, VK_1, VK_5, VK_DOWN, VK_F5, VK_RETURN, VK_TAB,
    };

    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path().join("profile");
    let mut entries = serde_json::Map::new();
    entries.insert(
        vision_planners::browser_state::CP_PLAN_KEY.to_owned(),
        serde_json::json!({
            "cp": 490,
            "percent": 19.26,
            "target": 500,
            "counts": {}
        }),
    );
    vision_planners::native_state::save(
        &profile,
        &vision_planners::browser_state::import_storage(&entries),
    )
    .unwrap();
    assert!(!profile.join("loot-history.sqlite3").exists());

    let child = spawn_planner(&profile, 10_000);
    let window = wait_for_planner_window(child.id());
    post_key(window, VK_TAB.0);
    post_key(window, VK_DOWN.0);
    post_key(window, VK_DOWN.0);
    std::thread::sleep(std::time::Duration::from_millis(1_000));

    // A real mouse click enters the mastery field. 1500 replaces the initial 0
    // and applies. The click must not hand focus back to the table.
    click_imperial_mastery(window);
    for key in [VK_1, VK_5, VK_0, VK_0] {
        post_key(window, key.0);
    }
    post_key(window, VK_RETURN.0);
    std::thread::sleep(std::time::Duration::from_millis(750));
    post_key(window, VK_TAB.0);

    // G turns on the Guru-only filter and A switches to Alchemy. Both are real
    // keyboard paths, not direct model calls.
    post_key(window, 0x47);
    post_key(window, 0x41);
    post_key(window, VK_F5.0);
    let output = child.wait_with_output().expect("wait for vision planner");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "planner failed\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let prefix = "planner: page ";
    let traces: Vec<serde_json::Value> = stdout
        .lines()
        .filter(|line| line.starts_with(prefix) && line.contains("\"view\":\"imperial\""))
        .map(|line| {
            serde_json::from_str(line.trim_start_matches(prefix))
                .expect("parse the Imperial page summary")
        })
        .collect();
    assert!(
        traces.len() >= 4,
        "the host must trace the loaded, mastery, Guru and Alchemy pages\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let loaded = &traces[0];
    assert_eq!(loaded["state"], "ready");
    assert_eq!(loaded["kind"], "cooking");
    assert_eq!(loaded["mastery"], 0);
    assert_eq!(loaded["guru_only"], false);
    assert_eq!(loaded["quotes"], 0);
    assert_eq!(loaded["boxes"], 245);
    assert!(loaded["best_buy"].is_null());
    assert!(loaded["actual_deliveries"].is_null());
    assert_eq!(loaded["delivery_note"], "Not recorded");
    assert!(loaded["rows"].as_u64().unwrap() > 0);

    let filtered = traces.last().unwrap();
    assert_eq!(filtered["state"], "ready");
    assert_eq!(filtered["kind"], "alchemy");
    assert_eq!(filtered["mastery"], 1500);
    assert_eq!(filtered["guru_only"], true);
    assert!(filtered["rows"].as_u64().unwrap() > 0);
    assert_eq!(filtered["quote_error"], serde_json::Value::Null);
    assert!(filtered["best_buy_in_stock"].is_null());
    assert!(filtered["best_craft_in_stock"].is_null());
    assert!(!profile.join("loot-history.sqlite3").exists());
}

/// The Market page reads the saved region, keeps an unknown price as null and
/// switches to EU through a real mouse click. R reloads the cache and the
/// selected region must survive; no saved `market_context` region is changed.
#[cfg(windows)]
#[test]
fn planner_reads_market_regions_and_reloads_the_cache() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_END, VK_TAB};

    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path().join("profile");
    std::fs::create_dir_all(&profile).unwrap();
    let history = profile.join("loot-history.sqlite3");
    {
        vision_store::Store::open(&history).unwrap();
        let book = vision_planners::price_book::PriceBook::open(&history).unwrap();
        book.update_market(
            &serde_json::json!([
                {"id": 1, "name": "Quoted Item", "price": 950},
                {"id": 2, "name": "Unknown Item", "price": 0}
            ]),
            "NA",
            true,
        )
        .unwrap();
        book.update_market(
            &serde_json::json!([{"id": 3, "name": "EU Item", "price": 1200}]),
            "EU",
            false,
        )
        .unwrap();
    }

    let child = spawn_planner(&profile, 12_000);
    let window = wait_for_planner_window(child.id());
    post_key(window, VK_TAB.0);
    post_key(window, VK_END.0);
    std::thread::sleep(std::time::Duration::from_millis(1_200));
    click_market_control(window, "EU");
    std::thread::sleep(std::time::Duration::from_millis(900));
    // A browser write lands after the EU page loaded. R must re-read it without
    // changing the saved region or starting a network request.
    {
        let book = vision_planners::price_book::PriceBook::open(&history).unwrap();
        book.update_market(
            &serde_json::json!([{"id": 4, "name": "EU Item 2", "price": 800}]),
            "EU",
            false,
        )
        .unwrap();
    }
    post_key(window, 0x52);
    std::thread::sleep(std::time::Duration::from_millis(900));
    // The button must work too, not only the R key. A second write makes the
    // click visible in the page trace.
    {
        let book = vision_planners::price_book::PriceBook::open(&history).unwrap();
        book.update_market(
            &serde_json::json!([{"id": 5, "name": "EU Item 3", "price": 600}]),
            "EU",
            false,
        )
        .unwrap();
    }
    click_market_control(window, "RELOAD");
    std::thread::sleep(std::time::Duration::from_millis(900));

    let output = child.wait_with_output().expect("wait for vision planner");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "planner failed\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let prefix = "planner: page ";
    let traces: Vec<serde_json::Value> = stdout
        .lines()
        .filter(|line| line.starts_with(prefix) && line.contains("\"view\":\"market\""))
        .map(|line| {
            serde_json::from_str(line.trim_start_matches(prefix))
                .expect("parse the Market page summary")
        })
        .collect();
    assert!(
        traces.len() >= 4,
        "the host must trace the NA load, the EU click, R and the Reload click\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let na = &traces[0];
    assert_eq!(na["state"], "ready");
    assert_eq!(na["region"], "NA");
    assert_eq!(na["saved_region"], "NA");
    assert_eq!(na["rows"], 2);
    assert_eq!(na["priced"], 1);
    assert_eq!(na["unknown"], 1);
    assert_eq!(na["first"]["name"], "Quoted Item");
    assert_eq!(na["first"]["price"], 950);
    assert_eq!(na["first"]["stock"], serde_json::Value::Null);

    let eu = traces
        .iter()
        .find(|trace| trace["region"] == "EU")
        .expect("the EU cache page");
    assert_eq!(eu["saved_region"], "NA");
    assert_eq!(eu["rows"], 1);
    assert_eq!(eu["priced"], 1);
    assert_eq!(eu["unknown"], 0);
    assert_eq!(eu["first"]["name"], "EU Item");
    assert_eq!(eu["first"]["price"], 1200);
    let key_reloaded = traces
        .iter()
        .find(|trace| trace["region"] == "EU" && trace["rows"] == 2)
        .expect("R reloads the displayed region and picks up the new row");
    assert_eq!(key_reloaded["saved_region"], "NA");
    assert_eq!(key_reloaded["priced"], 2);
    assert_eq!(key_reloaded["unknown"], 0);

    let clicked = traces.last().unwrap();
    assert_eq!(
        clicked["region"], "EU",
        "the Reload button keeps the displayed region"
    );
    assert_eq!(clicked["saved_region"], "NA");
    assert_eq!(clicked["rows"], 3, "Reload must pick up the second new row");
    assert_eq!(clicked["priced"], 3);
    assert_eq!(clicked["unknown"], 0);

    let book = vision_planners::price_book::PriceBook::open_readonly(&history).unwrap();
    assert_eq!(book.market_region().unwrap().as_deref(), Some("NA"));
    let store = vision_store::Store::open_read_only(&history).unwrap();
    assert_eq!(store.count().unwrap(), 0, "the market view writes no loot");
}
