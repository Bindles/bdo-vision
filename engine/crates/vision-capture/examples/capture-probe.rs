//! Manual WGC probe: capture a window this program owns and verify its pixels.
//!
//! Not shipped and not part of the reader. It exists because a capture backend
//! that has never produced a frame is only a claim. Run:
//!   cargo run --release -p vision-capture --example capture-probe
//! Add `--onscreen` if an offscreen window is not composited on your system.

#[cfg(not(windows))]
fn main() {
    eprintln!("capture-probe is Windows-only");
}

#[cfg(windows)]
fn main() {
    if let Err(error) = run() {
        eprintln!("capture-probe: {error}");
        std::process::exit(1);
    }
}

#[cfg(windows)]
fn run() -> Result<(), Box<dyn std::error::Error>> {
    use std::time::{Duration, Instant};
    use vision_capture::rect::Rect;
    use vision_capture::windows::{GameWindow, WindowCapture};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        CreateSolidBrush, DeleteObject, FillRect, GetDC, HBRUSH, HDC, ReleaseDC, UpdateWindow,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, MSG, PM_REMOVE,
        PeekMessageW, RegisterClassW, SW_SHOWNA, ShowWindow, TranslateMessage, WINDOW_EX_STYLE,
        WNDCLASSW, WS_POPUP, WS_VISIBLE,
    };
    use windows::core::{PCWSTR, w};

    let onscreen = std::env::args().any(|argument| argument == "--onscreen");
    let (x, y) = if onscreen { (40, 40) } else { (-20000, -20000) };

    unsafe extern "system" fn window_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
    }

    unsafe {
        let instance = windows::Win32::System::LibraryLoader::GetModuleHandleW(None)?;
        let class = w!("VisionCaptureProbe");
        let window_class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            lpszClassName: class,
            ..Default::default()
        };
        if RegisterClassW(&window_class) == 0 {
            return Err("RegisterClassW failed".into());
        }
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            w!("Vision capture probe"),
            WS_POPUP | WS_VISIBLE,
            x,
            y,
            240,
            160,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        let _ = ShowWindow(hwnd, SW_SHOWNA);

        let brush =
            |rgb: u32| -> HBRUSH { CreateSolidBrush(windows::Win32::Foundation::COLORREF(rgb)) };
        let paint = |hwnd: HWND| {
            let dc: HDC = GetDC(Some(hwnd));
            for (color, left, top, right, bottom) in [
                (0x0028_180c, 0, 0, 240, 160),
                (0x00ff_ffff, 20, 20, 140, 60),
                (0x0040_c040, 20, 80, 140, 120),
            ] {
                let brush = brush(color);
                let rect = RECT {
                    left,
                    top,
                    right,
                    bottom,
                };
                FillRect(dc, &rect, brush);
                let _ = DeleteObject(brush.into());
            }
            let _ = ReleaseDC(Some(hwnd), dc);
            let _ = UpdateWindow(hwnd);
        };

        let mut message = MSG::default();
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        paint(hwnd);
        std::thread::sleep(Duration::from_millis(120));
        paint(hwnd);

        let mut client = RECT::default();
        windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut client)?;
        let width = (client.right - client.left) as u32;
        let height = (client.bottom - client.top) as u32;
        println!("window: {width}×{height} at {x},{y}");

        let window = GameWindow {
            hwnd: hwnd.0 as isize,
            pid: std::process::id(),
            exe: "capture-probe.exe".to_owned(),
            title: "Vision capture probe".to_owned(),
            client: Rect::new(0, 0, width, height),
            window: Rect::new(0, 0, width, height),
            dpi: 96,
            visible: true,
            minimized: false,
            foreground: false,
            borderless: true,
        };
        let mut capture = WindowCapture::open(&window)?;
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut captured = None;
        while Instant::now() < deadline {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            paint(hwnd);
            if let Some(frame) = capture
                .next_frame(Duration::from_millis(60))?
                .filter(|frame| !frame.quality.is_black())
            {
                captured = Some(frame);
                break;
            }
        }
        let _ = DestroyWindow(hwnd);

        let Some(frame) = captured else {
            return Err("no non-black frame arrived; try --onscreen".into());
        };
        println!(
            "frame: {}×{} mean {:.1} peak {} lit {:.3} copy {:.2} ms",
            frame.image.width(),
            frame.image.height(),
            frame.quality.mean,
            frame.quality.peak,
            frame.quality.lit,
            frame.copy_ms
        );
        let pixel = |x: u32, y: u32| {
            let value = frame.image.get_pixel(x, y);
            (value[0], value[1], value[2])
        };
        let white = pixel(60, 40);
        let green = pixel(60, 100);
        let background = pixel(200, 10);
        println!("white {white:?} green {green:?} background {background:?}");
        let bright = |p: (u8, u8, u8)| p.0 > 180 && p.1 > 180 && p.2 > 180;
        let greenish = |p: (u8, u8, u8)| p.1 > 120 && p.0 < 120;
        let dark = |p: (u8, u8, u8)| p.0 < 70 && p.1 < 70 && p.2 < 90;
        if !bright(white) || !greenish(green) || !dark(background) {
            return Err(format!(
                "captured pixels do not match the painted pattern: white={white:?} green={green:?} background={background:?}"
            )
            .into());
        }
        println!("capture-probe: WGC produced the expected pixels");
        let _ = PCWSTR::null();
        Ok(())
    }
}
