//! End-to-end probe: WGC capture → ink bands → PP-OCRv6 → receipt → exactly-once.
//!
//! Creates a 560×360 borderless window on screen, paints a synthetic loot feed,
//! reads the baseline, scrolls one row and checks that exactly one new event is
//! produced and it is not produced twice. The window is visible for a few
//! seconds; it does not activate and no input is sent.
//!
//!   cargo run --release -p vision-capture --example live-ocr-probe
//!   cargo run --release -p vision-capture --example live-ocr-probe -- --models path/to/models

#[cfg(not(windows))]
fn main() {
    eprintln!("live-ocr-probe is Windows-only");
}

#[cfg(windows)]
fn main() {
    if let Err(error) = run() {
        eprintln!("live-ocr-probe: {error}");
        std::process::exit(1);
    }
}

#[cfg(windows)]
fn run() -> Result<(), Box<dyn std::error::Error>> {
    use std::time::{Duration, Instant};
    use vision_capture::rect::Rect;
    use vision_capture::windows::{GameWindow, WindowCapture};
    use vision_catalog::Catalog;
    use vision_ocr::Dictionary;
    use vision_pipeline::{FeedKind, FeedPipeline, detect_bands};
    use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        CLEARTYPE_QUALITY, CreateFontW, CreateSolidBrush, DEFAULT_CHARSET, DT_LEFT, DT_NOPREFIX,
        DT_SINGLELINE, DeleteObject, DrawTextW, FONT_CLIP_PRECISION, FONT_OUTPUT_PRECISION,
        FillRect, GetDC, HGDIOBJ, ReleaseDC, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
        UpdateWindow,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, MSG, PM_REMOVE,
        PeekMessageW, RegisterClassW, SW_SHOWNA, ShowWindow, TranslateMessage, WINDOW_EX_STYLE,
        WNDCLASSW, WS_POPUP, WS_VISIBLE,
    };
    use windows::core::{PCWSTR, w};

    let arguments: Vec<String> = std::env::args().collect();
    let models = arguments
        .iter()
        .position(|value| value == "--models")
        .and_then(|index| arguments.get(index + 1))
        .cloned()
        .unwrap_or_else(|| "spike/models".to_owned());
    let models = std::path::Path::new(&models);
    let environment = ort::init_from(models.join("onnxruntime.dll"))?
        .with_name("bdo-vision-probe")
        .build()?;
    let mut session = ort::session::Session::builder(&environment)?
        .commit_from_file(models.join("paddle_rec.onnx"))?;
    let dict = Dictionary::from_lines(&std::fs::read_to_string(models.join("dict.txt"))?);

    let names = ["Black Stone", "Cron Stone", "Milk", "Aloe", "Black Pearl"];
    let catalog = Catalog::from_names(names);
    let mut pipeline = FeedPipeline::with_kind(8, FeedKind::Chat, catalog);

    const WIDTH: i32 = 560;
    const HEIGHT: i32 = 360;
    let baseline = [
        "You have obtained [Black Stone] x 7",
        "You have obtained [Cron Stone] x 3",
        "You have obtained [Milk] x 12",
        "You have obtained [Aloe] x 2",
    ];
    let scrolled_rows = [
        "You have obtained [Cron Stone] x 3",
        "You have obtained [Milk] x 12",
        "You have obtained [Aloe] x 2",
        "You have obtained [Black Pearl] x 5",
    ];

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
            paint_inner(hwnd, rows);
        }
    }

    unsafe fn paint_inner(hwnd: HWND, rows: &[&str]) {
        unsafe {
            let dc = GetDC(Some(hwnd));
            let background = CreateSolidBrush(COLORREF(0x0014_0e10));
            let area = RECT {
                left: 0,
                top: 0,
                right: WIDTH,
                bottom: HEIGHT,
            };
            FillRect(dc, &area, background);
            let _ = DeleteObject(background.into());
            let _ = SetBkMode(dc, TRANSPARENT);
            let _ = SetTextColor(dc, COLORREF(0x00f0_f0f0));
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
            let previous = SelectObject(dc, HGDIOBJ(font.0));
            for (index, row) in rows.iter().enumerate() {
                let mut text: Vec<u16> = row.encode_utf16().collect();
                let mut rect = RECT {
                    left: 24,
                    top: 26 + index as i32 * 76,
                    right: WIDTH - 24,
                    bottom: 26 + index as i32 * 76 + 44,
                };
                let _ = DrawTextW(
                    dc,
                    &mut text,
                    &mut rect,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
                );
            }
            let _ = SelectObject(dc, previous);
            let _ = DeleteObject(font.into());
            let _ = ReleaseDC(Some(hwnd), dc);
            let _ = UpdateWindow(hwnd);
        }
    }

    unsafe {
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        let instance = GetModuleHandleW(None)?;
        let class = w!("VisionLiveOcrProbe");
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
            w!("Vision live OCR probe"),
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
        paint(hwnd, &baseline);
        std::thread::sleep(Duration::from_millis(150));
        paint(hwnd, &baseline);

        let window = GameWindow {
            hwnd: hwnd.0 as isize,
            pid: std::process::id(),
            exe: "live-ocr-probe.exe".to_owned(),
            title: "Vision live OCR probe".to_owned(),
            client: Rect::new(0, 0, WIDTH as u32, HEIGHT as u32),
            window: Rect::new(80, 80, WIDTH as u32, HEIGHT as u32),
            dpi: 96,
            visible: true,
            minimized: false,
            foreground: false,
            borderless: true,
        };
        let mut capture = WindowCapture::open(&window)?;
        let mut message = MSG::default();
        let started = Instant::now();
        let mut baseline_seen = false;
        let mut scroll_at: Option<Instant> = None;
        let mut scrolled = false;
        let mut confirmed: Option<(String, u32)> = None;
        let mut duplicates = 0usize;
        let mut frame_number = 0usize;
        let deadline = Instant::now() + Duration::from_secs(20);

        while Instant::now() < deadline {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            if !scrolled && scroll_at.is_some_and(|at| at.elapsed() > Duration::from_millis(350)) {
                paint(hwnd, &scrolled_rows);
                scrolled = true;
            }
            let Some(frame) = capture.next_frame(Duration::from_millis(60))? else {
                continue;
            };
            if frame.quality.is_black() {
                continue;
            }
            let crop =
                Rect::new(0, 0, frame.image.width(), frame.image.height()).crop(&frame.image)?;
            let bands = detect_bands(&crop, 16);
            if bands.len() < 4 {
                continue;
            }
            let outcome = pipeline.process_bands(&mut session, &dict, &bands)?;
            frame_number += 1;
            println!(
                "frame {frame_number}: {} bands · {} · events {}",
                outcome.bands,
                outcome
                    .items
                    .iter()
                    .map(|item| item.as_deref().unwrap_or("·"))
                    .collect::<Vec<_>>()
                    .join(" | "),
                outcome.events.len()
            );
            for event in &outcome.events {
                println!("event: {} x{}", event.item, event.quantity);
                match &confirmed {
                    None => confirmed = Some((event.item.clone(), event.quantity)),
                    Some(_) => duplicates += 1,
                }
            }
            if !baseline_seen && outcome.bands >= 4 && outcome.items.iter().flatten().count() >= 4 {
                baseline_seen = true;
                println!(
                    "baseline: {} bands · {}",
                    outcome.bands,
                    outcome
                        .items
                        .iter()
                        .map(|item| item.as_deref().unwrap_or("·"))
                        .collect::<Vec<_>>()
                        .join(" | ")
                );
                scroll_at = Some(Instant::now());
            }
            if confirmed.is_some() && scrolled && started.elapsed() > Duration::from_secs(1) {
                // Read a few more unchanged frames: the event must not repeat.
                for _ in 0..6 {
                    if let Some(frame) = capture.next_frame(Duration::from_millis(80))? {
                        if frame.quality.is_black() {
                            continue;
                        }
                        let crop = Rect::new(0, 0, frame.image.width(), frame.image.height())
                            .crop(&frame.image)?;
                        let bands = detect_bands(&crop, 16);
                        let outcome = pipeline.process_bands(&mut session, &dict, &bands)?;
                        println!(
                            "extra: {} bands · {} · events {}",
                            outcome.bands,
                            outcome
                                .items
                                .iter()
                                .map(|item| item.as_deref().unwrap_or("·"))
                                .collect::<Vec<_>>()
                                .join(" | "),
                            outcome.events.len()
                        );
                        duplicates += outcome.events.len();
                    }
                }
                break;
            }
        }
        let _ = DestroyWindow(hwnd);
        let _ = PCWSTR::null();

        let Some((item, quantity)) = confirmed else {
            return Err(format!(
                "no event was read (baseline seen: {baseline_seen}, scrolled: {scrolled})"
            )
            .into());
        };
        if item != "Black Pearl" || quantity != 5 {
            return Err(format!("read the wrong event: {item} x{quantity}").into());
        }
        if duplicates != 0 {
            return Err(format!("the event counted {duplicates} extra time(s)").into());
        }
        println!("live-ocr-probe: capture → OCR → receipt → exactly one event");
        Ok(())
    }
}
