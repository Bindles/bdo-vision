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
    let window = wait_for_planner_window(child.id());
    // Home is the default view; Tab enters the rail and Down selects Big Drops.
    post_key(
        window,
        windows::Win32::UI::Input::KeyboardAndMouse::VK_TAB.0,
    );
    post_key(
        window,
        windows::Win32::UI::Input::KeyboardAndMouse::VK_DOWN.0,
    );
    let output = child.wait_with_output().expect("wait for vision planner");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "planner failed\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        stdout.contains(
            "planner: local Home, Big Drops, CP, Imperial, Market, Fairy, Gear and Workerman views"
        ),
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

/// Home is the default native view. It shows accepted totals, the saved daily
/// goal, recent grind sessions, reader health and activity from one read-only
/// snapshot. The disposable profile must hold the same files afterwards and no
/// reward table may appear.
#[cfg(windows)]
#[test]
fn planner_shows_the_read_only_home_snapshot_without_writes() {
    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path().join("profile");
    std::fs::create_dir_all(&profile).unwrap();
    let history = profile.join("loot-history.sqlite3");
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    {
        let db = rusqlite::Connection::open(&history).unwrap();
        db.execute_batch(&format!(
            "CREATE TABLE loot (id INTEGER PRIMARY KEY, recorded_at TEXT NOT NULL, item TEXT NOT NULL, quantity INTEGER NOT NULL, source TEXT NOT NULL, session TEXT NOT NULL, kind TEXT NOT NULL);
             CREATE TABLE auto_craft_members (loot_id INTEGER PRIMARY KEY);
             CREATE TABLE insight_sessions (id TEXT PRIMARY KEY, created_at REAL NOT NULL, active_seconds REAL NOT NULL, label TEXT NOT NULL DEFAULT '', activity TEXT NOT NULL DEFAULT 'Other', ended_at REAL);
             CREATE TABLE insight_members (session TEXT NOT NULL, loot_id INTEGER NOT NULL, PRIMARY KEY(session,loot_id));
             CREATE TABLE grind_details (session TEXT PRIMARY KEY, spot TEXT NOT NULL, goal INTEGER NOT NULL);
             CREATE TABLE uncertain_observations (item TEXT NOT NULL, quantity INTEGER NOT NULL, feed TEXT NOT NULL, first_seen REAL NOT NULL, last_seen REAL NOT NULL, sightings INTEGER NOT NULL, PRIMARY KEY(item,quantity,feed));
             CREATE TABLE capture_clock (id INTEGER PRIMARY KEY CHECK(id=1), history_id TEXT NOT NULL, observed REAL NOT NULL, paused REAL NOT NULL);
             INSERT INTO loot VALUES (1,'{today}T10:00:00+00:00','Elixir',4,'OCR','s','Crafted');
             INSERT INTO loot VALUES (2,'{today}T10:00:01+00:00','Rare',1,'OCR','s','Rare craft');
             INSERT INTO loot VALUES (3,'2026-10-31T10:00:00+00:00','Loot',100,'OCR','s','Drop');
             INSERT INTO loot VALUES (4,'{today}T11:00:00+00:00','Linked Craft',2,'OCR','s','Drop');
             INSERT INTO auto_craft_members VALUES (4);
             INSERT INTO insight_sessions VALUES ('done',200,30,'Done run','Treasure hunt',400);
             INSERT INTO insight_members VALUES ('done',2);
             INSERT INTO insight_members VALUES ('done',3);
             INSERT INTO grind_details VALUES ('done','Crypt',20);
             INSERT INTO uncertain_observations VALUES ('Maybe',1,'item-log',1,2,3);
             INSERT INTO capture_clock VALUES (1,'history',3600,120);"
        ))
        .unwrap();
    }
    std::fs::write(
        profile.join("settings.json"),
        serde_json::json!({
            "loot_enabled": true,
            "loot_feed": "Text feed",
            "record_loot": true,
            "share_crafting_loot": false,
            "craft_tracking": true,
            "track_rare": false,
            "lite_use": false,
            "detailed_craft_tracking": false,
            "loot_auto_align": false,
            "loot_interval": 2.5,
            "platform_preferences": {"daily_goal": 500}
        })
        .to_string(),
    )
    .unwrap();

    let child = spawn_planner(&profile, 4_000);
    let _window = wait_for_planner_window(child.id());
    let output = child.wait_with_output().expect("wait for vision planner");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "planner failed\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let pages: Vec<serde_json::Value> = stdout
        .lines()
        .filter_map(|line| line.strip_prefix("planner: page "))
        .map(|line| serde_json::from_str(line).expect("parse a page summary"))
        .collect();
    assert_eq!(
        pages.first().expect("the Home page must trace")["view"],
        "home"
    );
    let trace = pages
        .iter()
        .find(|page| page["view"] == "home")
        .expect("the Home page must trace after loading");
    assert_eq!(trace["state"], "ready");
    assert_eq!(trace["ledger"], "ready");
    assert_eq!(trace["settings"], "saved");
    assert_eq!(trace["totals"]["lifetime_units"], 107);
    assert_eq!(trace["totals"]["today_units"], 7);
    assert_eq!(trace["totals"]["crafted"], 7);
    assert_eq!(trace["totals"]["rare"], 1);
    assert_eq!(trace["totals"]["events"], 3);
    assert_eq!(trace["daily_goal"], 500);
    assert_eq!(trace["goal_source"], "saved");
    assert_eq!(trace["milestones"], 1);
    assert_eq!(trace["sessions"], 1);
    assert_eq!(trace["first"]["id"], "done");
    assert_eq!(trace["first"]["spot"], "Crypt");
    assert_eq!(trace["first"]["observed_seconds"], 30.0);
    assert_eq!(trace["first"]["units"], 101);
    assert_eq!(trace["reader"], true);
    assert_eq!(
        trace["latest_recorded_at"],
        format!("{today}T11:00:00+00:00")
    );
    assert_eq!(trace["uncertain_observations"], 1);
    assert_eq!(trace["capture_clock"]["observed_seconds"], 3600.0);
    assert_eq!(trace["capture_clock"]["paused_seconds"], 120.0);

    let db =
        rusqlite::Connection::open_with_flags(&history, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let rewards: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='platform_achievements'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(rewards, 0, "Home must not create the reward table");
    let rows: i64 = db
        .query_row("SELECT COUNT(*) FROM loot", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 4, "Home must not add or remove loot");
    let mut files: Vec<String> = std::fs::read_dir(&profile)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    files.sort();
    assert_eq!(
        files,
        vec![
            "loot-history.sqlite3".to_owned(),
            "settings.json".to_owned()
        ],
        "Home must not create a ledger sidecar, import or settings file"
    );
}

/// Open the real host on a disposable profile, switch the rail to Fairy, and
/// check the diagnostic Fairy page. The ledger has one Treasure row and one
/// non-Treasure row; only the exact Treasure family may appear.
#[cfg(windows)]
#[test]
fn planner_reads_the_fairy_catalog_and_recorded_treasure_finds() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_END, VK_TAB, VK_UP};

    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path().join("profile");
    let history = profile.join("loot-history.sqlite3");
    {
        let mut store = vision_store::Store::open(&history).unwrap();
        for (item, quantity) in [
            ("Archaeologist's Map Piece", 2),
            ("Archaeologist's Map Piece", 1),
            ("Black Stone", 9),
        ] {
            store
                .add(
                    item,
                    quantity,
                    "OCR",
                    "s1",
                    "Drop",
                    Some("2026-12-09T10:00:00+00:00"),
                )
                .unwrap();
        }
    }
    let child = spawn_planner(&profile, 6_000);
    let window = wait_for_planner_window(child.id());
    post_key(window, VK_TAB.0);
    post_key(window, VK_END.0); // Workerman is last.
    post_key(window, VK_UP.0); // Gear.
    post_key(window, VK_UP.0); // Fairy.
    let output = child.wait_with_output().expect("wait for vision planner");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "planner failed\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let pages = stdout
        .lines()
        .filter_map(|line| line.strip_prefix("planner: page "))
        .map(|line| serde_json::from_str::<serde_json::Value>(line).expect("parse a page summary"))
        .collect::<Vec<_>>();
    let trace = pages
        .iter()
        .find(|page| page["view"] == "fairy")
        .expect("the Fairy page must trace after loading");
    assert_eq!(trace["state"], "ready");
    assert_eq!(trace["treasures"], 12);
    assert_eq!(trace["recorded"], 1);
    assert_eq!(trace["recorded_units"], 3);
    assert!(trace["recorded_note"].is_null());
    let store = vision_store::Store::open_read_only(&history).unwrap();
    assert_eq!(
        store.count().unwrap(),
        3,
        "the Fairy view must not change loot"
    );
}

/// Import two gear builds into a disposable profile and open the Gear rail
/// entry. The page reads only `planner-state.json`; the profile must still hold
/// no ledger. The second build is active, and the first build keeps one current
/// and one target slot.
#[cfg(windows)]
#[test]
fn planner_reads_imported_gear_without_a_ledger() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_END, VK_TAB, VK_UP};

    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path().join("profile");
    let mut entries = serde_json::Map::new();
    entries.insert(
        vision_planners::browser_state::GEAR_KEY.to_owned(),
        serde_json::json!({
            "version": 1,
            "active": "b2",
            "builds": [
                {
                    "id": "b1", "name": "Main", "character": "Ranger",
                    "current": {"ring1": {
                        "id": 123, "name": "Kharazad Ring", "mainCategory": 20,
                        "subCategory": 1, "enhance": 4, "caphras": 2
                    }},
                    "target": {"ring1": {
                        "id": 123, "name": "Kharazad Ring", "mainCategory": 20,
                        "subCategory": 1, "enhance": 5
                    }},
                    "sheet": {"ap": 280, "aap": null, "dp": 350}, "budget": 1_000_000
                },
                {
                    "id": "b2", "name": "Grind", "character": "",
                    "current": {}, "target": {}, "sheet": {}, "budget": 0
                }
            ]
        }),
    );
    vision_planners::native_state::save(
        &profile,
        &vision_planners::browser_state::import_storage(&entries),
    )
    .unwrap();
    let history = profile.join("loot-history.sqlite3");
    assert!(!history.exists(), "the fixture must not hold a ledger");

    let child = spawn_planner(&profile, 5_000);
    let window = wait_for_planner_window(child.id());
    post_key(window, VK_TAB.0);
    post_key(window, VK_END.0); // Workerman is last.
    post_key(window, VK_UP.0); // Gear.
    let output = child.wait_with_output().expect("wait for vision planner");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "planner failed\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let trace = stdout
        .lines()
        .filter_map(|line| line.strip_prefix("planner: page "))
        .map(|line| serde_json::from_str::<serde_json::Value>(line).expect("parse a page summary"))
        .find(|page| page["view"] == "gear")
        .expect("the Gear page must trace after loading");
    assert_eq!(trace["state"], "ready");
    assert_eq!(trace["builds"], 2);
    assert_eq!(trace["active"], "b2");
    assert_eq!(trace["slots"], 1);
    assert!(!history.exists(), "the Gear view must not create a ledger");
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
        VK_0, VK_2, VK_6, VK_9, VK_BACK, VK_DOWN, VK_F5, VK_RETURN, VK_TAB,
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
    post_key(window, VK_DOWN.0); // Big Drops
    post_key(window, VK_DOWN.0); // CP Intelligence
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
    let imported_batches = imported["required_batches"].as_i64().unwrap();
    assert_eq!(imported["routes"]["catalyst"]["batches"], imported_batches);
    assert_eq!(
        imported["routes"]["catalyst"]["items"],
        imported_batches * 10
    );
    assert_eq!(
        imported["routes"]["catalyst"]["exchange_xp"],
        imported_batches * 900
    );
    assert_eq!(imported["routes"]["leaf"]["items"], imported_batches * 20);
    assert!(imported["payback"]["cash_value"].is_null());
    assert!(imported["payback"]["break_even_days"].is_null());
    assert_eq!(imported["mixed"]["batches"], imported_batches);
    assert_eq!(imported["mixed"]["short_batches"], serde_json::Value::Null);
    assert_eq!(imported["mixed"]["counts_complete"], false);
    assert_eq!(imported["mixed"]["economic_order"], false);
    assert_eq!(imported["mixed"]["rows"][0]["key"], "catalyst");
    assert_eq!(imported["mixed"]["rows"][0]["batches"], imported_batches);
    assert_eq!(imported["mixed"]["rows"][1]["batches"], 0);
    assert_eq!(imported["quote"]["region"], serde_json::Value::Null);
    assert_eq!(imported["quote"]["priced"], 0);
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
    assert_eq!(page["routes"]["catalyst"]["batches"], expected);
    assert_eq!(page["routes"]["catalyst"]["items"], expected * 10);
    assert_eq!(page["routes"]["catalyst"]["exchange_xp"], expected * 900);
    assert_eq!(page["routes"]["leaf"]["items"], expected * 20);
    assert_eq!(page["routes"]["witch"]["items"], expected * 10);
    assert_eq!(page["payback"]["cash_value"], serde_json::Value::Null);
    assert_eq!(page["payback"]["break_even_days"], serde_json::Value::Null);
    assert_eq!(page["mixed"]["batches"], 10);
    assert_eq!(page["mixed"]["items"], 110);
    assert_eq!(page["mixed"]["rows"][0]["batches"], 9);
    assert_eq!(page["mixed"]["rows"][1]["batches"], 0);
    assert_eq!(page["mixed"]["rows"][2]["batches"], 1);
    assert_eq!(page["mixed"]["counts_complete"], false);
    assert_eq!(page["mixed"]["short_batches"], serde_json::Value::Null);
    assert_eq!(page["mixed"]["cash_value"], serde_json::Value::Null);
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

/// The native mixed plan uses the same whole-batch allocation and priced
/// opportunity cost as the CP domain. This is native parity; browser parity for
/// mixed plans remains a separate task.
#[test]
fn sampled_cp_mixed_plans_match_the_domain_target_plan() {
    use std::collections::BTreeMap;
    use vision_ui::planner::{CpPage, CpProduct, CpQuote};

    let products = vec![
        CpProduct {
            key: "catalyst".to_owned(),
            name: "Mysterious Catalyst".to_owned(),
            batch: Some(10),
            xp: 900,
        },
        CpProduct {
            key: "witch".to_owned(),
            name: "Witch's Delicacy".to_owned(),
            batch: Some(10),
            xp: 900,
        },
        CpProduct {
            key: "leaf".to_owned(),
            name: "Blush Leaf".to_owned(),
            batch: Some(20),
            xp: 900,
        },
    ];
    let curve = (0..vision_planners::cp::max_cp())
        .map(vision_planners::cp::xp_per_cp)
        .collect::<Option<Vec<_>>>()
        .expect("the bundled CP curve");
    let state = serde_json::json!({
        "schema": 1,
        "cp_plan": {
            "cp": 400,
            "percent": 50.0,
            "target": 525,
            "counts": {"catalyst": 5000, "witch": 4000, "leaf": 3000}
        }
    });
    let mut page = CpPage::from_state_with_curve(&state, &products, &curve);
    let quote_prices = [
        ("catalyst", "Powder of Time", 10_000_i64, 200_i64),
        ("witch", "Beer", 1_000_i64, 500_i64),
        ("leaf", "Special Pepper Seed", 20_000_i64, 4_i64),
    ];
    let quotes: BTreeMap<String, CpQuote> = quote_prices
        .iter()
        .map(|(key, route, unit, units)| {
            (
                (*key).to_owned(),
                CpQuote {
                    per_batch: *unit as f64 * *units as f64 * 0.845,
                    cash_route: (*route).to_owned(),
                    source: "Central Market (NA)".to_owned(),
                    region: "NA".to_owned(),
                },
            )
        })
        .collect();
    page.apply_quotes(quotes.clone());
    let plan = page.mixed_plan().expect("the native mixed plan");

    let domain_quotes: vision_planners::loot::Quotes = quote_prices
        .iter()
        .map(|(_, route, unit, _)| ((*route).to_owned(), serde_json::json!({"unit_price": unit})))
        .collect();
    let report = vision_planners::cp::calculate(
        &serde_json::json!({
            "cp": 400,
            "percent": 50.0,
            "target": 525,
            "counts": {"catalyst": 5000, "witch": 4000, "leaf": 3000},
            "cashPolicy": "market"
        }),
        &domain_quotes,
    )
    .expect("the CP domain report");
    let target = vision_planners::cp::target_plan(&report).expect("the domain target plan");
    let owned = &target["owned"];
    assert_eq!(plan.required_batches, target["requiredBatches"]);
    assert_eq!(plan.batches, owned["batches"]);
    assert_eq!(
        plan.items,
        owned["allocation"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["items"].as_i64().unwrap())
            .sum::<i64>()
    );
    assert_eq!(target["economicOrderKnown"], true);
    assert!(plan.economic_order);
    assert!((plan.cash_value.unwrap() - owned["opportunityCost"].as_f64().unwrap()).abs() < 1e-6);
    for row in owned["allocation"].as_array().unwrap() {
        let key = row["key"].as_str().unwrap();
        let native = plan
            .rows
            .iter()
            .find(|candidate| candidate.key == key)
            .expect("each domain row has a native row");
        assert_eq!(native.batches, row["batches"]);
        assert_eq!(native.items, row["items"]);
        assert!(
            (native.cash_value.unwrap() - row["opportunityCost"].as_f64().unwrap()).abs() < 1e-6
        );
    }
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
    post_key(window, VK_DOWN.0); // Big Drops
    post_key(window, VK_DOWN.0); // CP Intelligence
    post_key(window, VK_DOWN.0); // Imperial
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
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_END, VK_TAB, VK_UP};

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
    post_key(window, VK_END.0); // Workerman is last.
    post_key(window, VK_UP.0); // Gear.
    post_key(window, VK_UP.0); // Fairy.
    post_key(window, VK_UP.0); // Market.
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

fn assert_json_close(actual: &serde_json::Value, expected: &serde_json::Value, path: &str) {
    use serde_json::Value;
    match (actual, expected) {
        (Value::Object(actual), Value::Object(expected)) => {
            assert_eq!(
                actual.len(),
                expected.len(),
                "{path}: object field count differs ({} != {})",
                actual.len(),
                expected.len()
            );
            for (key, expected) in expected {
                let actual = actual
                    .get(key)
                    .unwrap_or_else(|| panic!("{path}.{key}: missing"));
                assert_json_close(actual, expected, &format!("{path}.{key}"));
            }
        }
        (Value::Array(actual), Value::Array(expected)) => {
            assert_eq!(actual.len(), expected.len(), "{path}: array length differs");
            for (index, (actual, expected)) in actual.iter().zip(expected).enumerate() {
                assert_json_close(actual, expected, &format!("{path}[{index}]"));
            }
        }
        (Value::Number(actual), Value::Number(expected)) => {
            let actual = actual.as_f64().unwrap();
            let expected = expected.as_f64().unwrap();
            assert!(
                (actual - expected).abs() <= 1e-6_f64.max(expected.abs() * 1e-9),
                "{path}: {actual} != {expected}"
            );
        }
        _ => assert_eq!(actual, expected, "{path} differs"),
    }
}

/// The native mixed plan and the domain inverse target must match samples
/// produced by the shipped browser engine. The fixture is regenerated with
/// `python engine/tools/cp_mixed_browser.py`; it is synthetic and reads no
/// profile. Native deliberately withholds the lowest-order claim when an owned
/// count is unknown, so those safer fields are checked separately.
#[test]
fn sampled_browser_mixed_plans_match_native() {
    use std::collections::BTreeMap;
    use vision_ui::planner::{CpPage, CpProduct, CpQuote};

    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../vision-planners/tests/fixtures/cp-mixed-browser.json"
    ))
    .expect("the browser parity fixture");
    let spec = vision_planners::assets::cp();
    let products: Vec<CpProduct> = spec["products"]
        .as_array()
        .unwrap()
        .iter()
        .map(|product| CpProduct {
            key: product["key"].as_str().unwrap().to_owned(),
            name: product["name"].as_str().unwrap().to_owned(),
            batch: product["batch"].as_i64(),
            xp: product["xp"].as_i64().unwrap_or(900),
        })
        .collect();
    let curve = (0..vision_planners::cp::max_cp())
        .map(vision_planners::cp::xp_per_cp)
        .collect::<Option<Vec<_>>>()
        .expect("the bundled CP curve");
    let samples = fixture["samples"].as_array().expect("fixture samples");
    assert_eq!(samples.len(), 14, "the committed browser sample set");
    let all_keys = ["catalyst", "witch", "leaf"];

    for (index, sample) in samples.iter().enumerate() {
        let label = sample["label"].as_str().unwrap_or("sample");
        let state = &sample["state"];
        let quotes: vision_planners::loot::Quotes = sample["quotes"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(name, quote)| (name.clone(), quote.clone()))
            .collect();
        let report = vision_planners::cp::calculate(state, &quotes)
            .unwrap_or_else(|error| panic!("sample {index} ({label}): {error}"));
        let target = vision_planners::cp::target_plan(&report)
            .unwrap_or_else(|error| panic!("sample {index} ({label}): {error}"));
        assert_json_close(
            &target,
            &sample["target_plan"],
            &format!("sample {index} ({label})"),
        );

        let page = CpPage::from_state_with_curve(
            &serde_json::json!({"cp_plan": state}),
            &products,
            &curve,
        );
        assert!(
            page.state.is_ready(),
            "sample {index} ({label}): native page must be ready"
        );
        let mut native_quotes: BTreeMap<String, CpQuote> = BTreeMap::new();
        for product in report["products"].as_array().unwrap() {
            let key = product["key"].as_str().unwrap();
            let best = &product["best"];
            if best["known"] == true
                && let Some(per_batch) = best["perBatch"].as_f64()
            {
                native_quotes.insert(
                    key.to_owned(),
                    CpQuote {
                        per_batch,
                        cash_route: best["item"].as_str().unwrap_or("").to_owned(),
                        source: best["source"].as_str().unwrap_or("").to_owned(),
                        region: "NA".to_owned(),
                    },
                );
            }
        }
        let mut page = page;
        page.apply_quotes(native_quotes);
        let plan = page
            .mixed_plan()
            .unwrap_or_else(|| panic!("sample {index} ({label}): native mixed plan"));
        let owned = &target["owned"];
        assert_eq!(
            plan.required_batches, target["requiredBatches"],
            "sample {index} ({label}): required batches"
        );
        assert_eq!(
            plan.batches, owned["batches"],
            "sample {index} ({label}): owned batches"
        );
        let owned_items: i64 = owned["allocation"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["items"].as_i64().unwrap())
            .sum();
        assert_eq!(
            plan.items, owned_items,
            "sample {index} ({label}): owned items"
        );
        for row in owned["allocation"].as_array().unwrap() {
            let key = row["key"].as_str().unwrap();
            let native = plan
                .rows
                .iter()
                .find(|candidate| candidate.key == key)
                .unwrap_or_else(|| panic!("sample {index} ({label}): missing native row {key}"));
            assert_eq!(
                native.batches, row["batches"],
                "sample {index} ({label}): {key} batches"
            );
            assert_eq!(
                native.items, row["items"],
                "sample {index} ({label}): {key} items"
            );
        }
        let counts_complete = state["counts"]
            .as_object()
            .is_some_and(|counts| all_keys.iter().all(|key| counts.contains_key(*key)));
        if counts_complete {
            assert_eq!(
                plan.cash_value.is_some(),
                owned["opportunityCost"].is_number(),
                "sample {index} ({label}): cash completeness"
            );
            if let Some(cash) = plan.cash_value {
                assert!(
                    (cash - owned["opportunityCost"].as_f64().unwrap()).abs() < 1e-6,
                    "sample {index} ({label}): cash {cash} != {}",
                    owned["opportunityCost"]
                );
            }
        }
    }
}

/// The Workerman view reads the cached reference and imported CP plan, shows
/// unknown modeled income without inventing a price, and leaves the profile
/// without a ledger.
#[cfg(windows)]
#[test]
fn planner_reads_the_cached_workerman_page() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_END, VK_TAB};

    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path().join("profile");
    std::fs::create_dir_all(&profile).unwrap();
    let reference = serde_json::json!({
        "schema": 1,
        "source": "https://github.com/shrddr/workermanjs",
        "revision": "0123456789abcdef0123456789abcdef01234567",
        "fetchedAt": 1_700_000_000.0,
        "jobs": [{
            "id": "1",
            "name": "Wheat · Wheat",
            "town": "Velia",
            "townKey": "1",
            "connectionCp": 2,
            "path": ["1"],
            "distance": 180.0,
            "workload": 200.0,
            "samples": 10,
            "outputs": [{"id": "1", "name": "Wheat", "quantity": 2.0, "giant": 3.0}]
        }]
    });
    std::fs::write(
        vision_planners::workerman::reference_path(&profile),
        serde_json::to_string(&reference).unwrap(),
    )
    .unwrap();
    let state = serde_json::json!({
        "schema": 1,
        "imported_at": "2026-12-09T12:00:00Z",
        "accepted": ["vision-cp-plan-v1"],
        "cp_plan": {
            "cp": 490,
            "percent": 19.26,
            "target": 500,
            "counts": {"catalyst": 750_000, "witch": 0}
        }
    });
    std::fs::write(
        vision_planners::native_state::path(&profile),
        serde_json::to_string(&state).unwrap(),
    )
    .unwrap();

    let child = spawn_planner(&profile, 5_000);
    let window = wait_for_planner_window(child.id());
    post_key(window, VK_TAB.0);
    post_key(window, VK_END.0);
    let output = child.wait_with_output().expect("wait for vision planner");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "planner failed\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let trace = stdout
        .lines()
        .filter_map(|line| line.strip_prefix("planner: page "))
        .map(|line| serde_json::from_str::<serde_json::Value>(line).expect("parse page summary"))
        .find(|page| page["view"] == "workerman")
        .expect("the Workerman page must trace after loading");
    assert_eq!(trace["state"], "ready");
    assert_eq!(trace["rows"], 1);
    assert_eq!(trace["cp"], 490);
    assert_eq!(trace["target"], 500);
    assert_eq!(trace["first"]["name"], "Wheat · Wheat");
    assert!(trace["first"]["effective_per_day"].is_null());
    assert!(trace["first"]["error"].is_null());
    assert!(
        trace["note"]
            .as_str()
            .is_some_and(|note| note.contains("No profile ledger"))
    );
    assert!(
        !profile.join("loot-history.sqlite3").exists(),
        "a Workerman read must not create a ledger"
    );
}

/// The native route uses the same whole-bundle arithmetic as the CP domain.
/// Prices stay absent, so no sample may turn an unknown payback into zero.
#[test]
fn sampled_cp_routes_match_the_domain_curve() {
    use vision_ui::planner::{CpPage, CpProduct};

    let products = vec![
        CpProduct {
            key: "catalyst".to_owned(),
            name: "Mysterious Catalyst".to_owned(),
            batch: Some(10),
            xp: 900,
        },
        CpProduct {
            key: "witch".to_owned(),
            name: "Witch's Delicacy".to_owned(),
            batch: Some(10),
            xp: 900,
        },
        CpProduct {
            key: "leaf".to_owned(),
            name: "Blush Leaf".to_owned(),
            batch: Some(20),
            xp: 900,
        },
    ];
    let curve = (0..vision_planners::cp::max_cp())
        .map(vision_planners::cp::xp_per_cp)
        .collect::<Option<Vec<_>>>()
        .expect("the bundled CP curve");
    for (cp, percent, target) in [(0, 0.0, 600), (490, 19.26, 500), (490, 19.26, 600)] {
        let state = serde_json::json!({
            "schema": 1,
            "cp_plan": {
                "cp": cp,
                "percent": percent,
                "target": target,
                "counts": {"catalyst": 0}
            }
        });
        let page = CpPage::from_state_with_curve(&state, &products, &curve);
        let need = vision_planners::cp::to_target(cp, percent, target);
        let expected = ((need - 1e-7).max(0.0) / 900.0).ceil() as i64;
        assert_eq!(
            page.required_batches(),
            Some(expected),
            "cp={cp}, percent={percent}, target={target}"
        );
        let route = page.route(&page.counts[0]).expect("the sampled route");
        assert_eq!(route.batches, expected);
        assert_eq!(route.items, expected * 10);
        assert_eq!(route.exchange_xp, expected * 900);
        let payback = page.payback().expect("the payback state");
        assert_eq!(payback.cash_value, None, "no quote may imply zero cash");
        assert_eq!(payback.break_even_days, None);
    }
}
