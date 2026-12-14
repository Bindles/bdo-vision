//! A stand-in game window for product-level tests.
//!
//! It is not shipped. Copy the built example to `BlackDesert64.exe`, run it, and
//! `vision capture --background --region 0,0,560,360` can read a known feed
//! through the real command path without BDO. It never sends input.

#[cfg(not(windows))]
fn main() {
    eprintln!("window-stage is Windows-only");
}

#[cfg(windows)]
fn main() {
    if let Err(error) = run() {
        eprintln!("window-stage: {error}");
        std::process::exit(1);
    }
}

#[cfg(windows)]
fn run() -> Result<(), Box<dyn std::error::Error>> {
    use std::time::{Duration, Instant};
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
    use windows::core::w;

    const WIDTH: i32 = 560;
    const HEIGHT: i32 = 360;
    let arguments: Vec<String> = std::env::args().collect();
    let hold: f64 = arguments
        .iter()
        .position(|value| value == "--hold")
        .and_then(|index| arguments.get(index + 1))
        .and_then(|value| value.parse().ok())
        .unwrap_or(14.0);
    let scroll_on = arguments
        .iter()
        .position(|value| value == "--scroll-on")
        .and_then(|index| arguments.get(index + 1))
        .cloned();
    let blank_for: f64 = arguments
        .iter()
        .position(|value| value == "--blank-for")
        .and_then(|index| arguments.get(index + 1))
        .and_then(|value| value.parse().ok())
        .unwrap_or(0.0);
    let scroll_after: f64 = arguments
        .iter()
        .position(|value| value == "--scroll-after")
        .and_then(|index| arguments.get(index + 1))
        .and_then(|value| value.parse().ok())
        .unwrap_or(4.0);
    let bare = arguments
        .iter()
        .position(|value| value == "--feed")
        .and_then(|index| arguments.get(index + 1))
        .is_some_and(|value| value == "item-log");
    let tool = arguments.iter().any(|value| value == "--tool");
    let mut tool_current = 2_491i64;
    let baseline: Vec<&str> = if bare {
        vec!["Black Stone x 7", "Cron Stone x 3", "Milk x 12", "Aloe x 2"]
    } else {
        vec![
            "You have obtained [Black Stone] x 7",
            "You have obtained [Cron Stone] x 3",
            "You have obtained [Milk] x 12",
            "You have obtained [Aloe] x 2",
        ]
    };
    let scrolled_rows: Vec<&str> = if bare {
        vec!["Cron Stone x 3", "Milk x 12", "Aloe x 2", "Black Pearl x 5"]
    } else {
        vec![
            "You have obtained [Cron Stone] x 3",
            "You have obtained [Milk] x 12",
            "You have obtained [Aloe] x 2",
            "You have obtained [Black Pearl] x 5",
        ]
    };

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
        let class = w!("VisionWindowStage");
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
        let started = Instant::now();
        let mut painted_baseline = blank_for <= 0.0;
        if tool {
            paint(hwnd, &[&format!("Alchemy Tool ({tool_current} / 3,000)")]);
        } else if painted_baseline {
            paint(hwnd, &baseline);
        } else {
            // A real empty loot panel still draws its dark background; a black
            // unpainted window would be skipped as a flat capture.
            paint(hwnd, &[]);
        }
        let scroll_at = Duration::from_secs_f64(scroll_after);
        let mut scrolled = false;
        let mut last_repaint = Instant::now();
        let mut last_tool_change = Instant::now();
        let mut message = MSG::default();
        while started.elapsed() < Duration::from_secs_f64(hold) {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            if !painted_baseline && started.elapsed() >= Duration::from_secs_f64(blank_for) {
                paint(hwnd, &baseline);
                painted_baseline = true;
            }
            let triggered = scroll_on
                .as_ref()
                .map(|path| std::path::Path::new(path).exists())
                .unwrap_or(false);
            if tool && last_tool_change.elapsed() >= Duration::from_secs(1) {
                tool_current = (tool_current - 1).max(0);
                last_tool_change = Instant::now();
            }
            if !tool
                && painted_baseline
                && !scrolled
                && (triggered || started.elapsed() >= scroll_at)
            {
                paint(hwnd, &scrolled_rows);
                scrolled = true;
            }
            // A static window may not produce a new WGC frame. Repaint the same
            // content so capture/recording sees a live surface, as the game does.
            if last_repaint.elapsed() >= Duration::from_millis(400) {
                if tool {
                    paint(hwnd, &[&format!("Alchemy Tool ({tool_current} / 3,000)")]);
                } else {
                    let rows: &[&str] = if !painted_baseline {
                        &[]
                    } else if scrolled {
                        &scrolled_rows
                    } else {
                        &baseline
                    };
                    paint(hwnd, rows);
                }
                last_repaint = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = DestroyWindow(hwnd);
        Ok(())
    }
}
