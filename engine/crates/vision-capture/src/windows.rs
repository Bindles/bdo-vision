//! Verified BDO window discovery and Windows.Graphics.Capture frames.
//!
//! Read-only by construction: this module enumerates windows, reads their
//! process name and geometry, and asks the compositor for that one window's
//! pixels. It never reads game memory, injects code, or sends input.
//!
//! The supported presentation is borderless/windowed. Exclusive fullscreen has
//! no compositor surface to capture and is reported as unavailable rather than
//! silently producing black frames.

use crate::quality::{FrameQuality, inspect};
use crate::rect::Rect;
use std::ffi::c_void;
use std::sync::Once;
use std::time::{Duration, Instant, SystemTime};
use thiserror::Error;
use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::{
    BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcess, OpenProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW, SetPriorityClass,
};
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GA_ROOT, GWL_STYLE, GetAncestor, GetClientRect, GetCursorPos, GetForegroundWindow,
    GetWindowLongW, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
    IsWindowVisible, WS_CAPTION, WindowFromPoint,
};
use windows::core::Interface;

pub const GAME_EXE_HINTS: [&str; 4] = [
    "blackdesert64",
    "blackdesert32",
    "blackdesertonline",
    "blackdesert.exe",
];

#[derive(Debug, Error)]
pub enum CaptureError {
    #[error("Windows Graphics Capture is unavailable on this system: {0}")]
    Unavailable(String),
    #[error("capture failed: {0}")]
    Backend(String),
    #[error("the game window closed")]
    Closed,
}

/// A BDO client window and everything the reader verifies before a capture.
#[derive(Debug, Clone)]
pub struct GameWindow {
    pub hwnd: isize,
    pub pid: u32,
    pub exe: String,
    pub title: String,
    /// Client area in screen coordinates plus its size.
    pub client: Rect,
    pub window: Rect,
    pub dpi: u32,
    pub visible: bool,
    pub minimized: bool,
    pub foreground: bool,
    pub borderless: bool,
}

impl GameWindow {
    /// Client-relative viewport, which is the coordinate space of the saved UI
    /// layout and of a WGC window frame.
    pub fn viewport(&self) -> Rect {
        Rect::new(0, 0, self.client.width, self.client.height)
    }

    pub fn refresh(&self) -> Option<Self> {
        inspect_window(HWND(self.hwnd as *mut c_void))
    }

    pub fn describe(&self) -> String {
        format!(
            "{} (pid {}) {}×{} @{},{} · {} dpi{}",
            if self.title.is_empty() {
                &self.exe
            } else {
                &self.title
            },
            self.pid,
            self.client.width,
            self.client.height,
            self.client.x,
            self.client.y,
            self.dpi,
            if self.borderless {
                " · borderless"
            } else {
                ""
            }
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Readiness {
    Ready,
    GameNotRunning,
    WindowHidden,
    WindowMinimized,
    NotForeground,
    RegionOutside,
}

impl Readiness {
    pub fn message(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::GameNotRunning => "BDO is not running",
            Self::WindowHidden => "the BDO window is hidden (tray or another desktop)",
            Self::WindowMinimized => "the BDO window is minimized",
            Self::NotForeground => "BDO is not in front",
            Self::RegionOutside => "the capture area is outside the BDO client",
        }
    }
}

/// Check the evidence contract before any pixels are read.
pub fn readiness(window: &GameWindow, region: Rect, require_foreground: bool) -> Readiness {
    if !window.visible {
        return Readiness::WindowHidden;
    }
    if window.minimized {
        return Readiness::WindowMinimized;
    }
    if require_foreground && !window.foreground {
        return Readiness::NotForeground;
    }
    if region
        .clamp_to(window.client.width, window.client.height)
        .is_none()
    {
        return Readiness::RegionOutside;
    }
    Readiness::Ready
}

fn process_name(hwnd: HWND) -> Option<String> {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buffer = [0u16; 1024];
        let mut length = buffer.len() as u32;
        let result = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buffer.as_mut_ptr()),
            &mut length,
        );
        let _ = CloseHandle(handle);
        result.ok()?;
        let path = String::from_utf16_lossy(&buffer[..length as usize]);
        Some(
            path.rsplit(['\\', '/'])
                .next()
                .unwrap_or(&path)
                .to_ascii_lowercase(),
        )
    }
}

fn window_title(hwnd: HWND) -> String {
    let mut buffer = [0u16; 512];
    let length = unsafe { GetWindowTextW(hwnd, &mut buffer) };
    String::from_utf16_lossy(&buffer[..length.max(0) as usize])
}

fn is_game_identity(exe: &str, title: &str) -> bool {
    if exe.is_empty() {
        let title = title.to_ascii_lowercase();
        return (title.contains("black desert") || title.contains("blackdesert"))
            && !title.contains("launcher");
    }
    !exe.contains("launcher") && GAME_EXE_HINTS.iter().any(|hint| exe.contains(hint))
}

fn inspect_window(hwnd: HWND) -> Option<GameWindow> {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let exe = process_name(hwnd).unwrap_or_default();
        let title = window_title(hwnd);
        if !is_game_identity(&exe, &title) {
            return None;
        }
        let mut client = RECT::default();
        if GetClientRect(hwnd, &mut client).is_err() {
            return None;
        }
        let mut window = RECT::default();
        if GetWindowRect(hwnd, &mut window).is_err() {
            return None;
        }
        let mut origin = POINT { x: 0, y: 0 };
        if !ClientToScreen(hwnd, &mut origin).as_bool() {
            return None;
        }
        let width = u32::try_from(client.right - client.left).ok()?;
        let height = u32::try_from(client.bottom - client.top).ok()?;
        if width == 0 || height == 0 {
            return None;
        }
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let dpi = GetDpiForWindow(hwnd);
        Some(GameWindow {
            hwnd: hwnd.0 as isize,
            pid,
            exe,
            title,
            client: Rect::new(origin.x, origin.y, width, height),
            window: Rect::new(
                window.left,
                window.top,
                u32::try_from(window.right - window.left).unwrap_or(0),
                u32::try_from(window.bottom - window.top).unwrap_or(0),
            ),
            dpi: if dpi == 0 { 96 } else { dpi },
            visible: IsWindowVisible(hwnd).as_bool(),
            minimized: IsIconic(hwnd).as_bool(),
            foreground: GetForegroundWindow() == hwnd,
            borderless: style & WS_CAPTION.0 == 0,
        })
    }
}

/// Every BDO client window, largest and visible first.
pub fn find_game_windows() -> Vec<GameWindow> {
    unsafe extern "system" fn callback(hwnd: HWND, lparam: LPARAM) -> windows::core::BOOL {
        unsafe {
            let windows = &mut *(lparam.0 as *mut Vec<GameWindow>);
            if let Some(window) =
                inspect_window(hwnd).filter(|window| window.window.area() > 30_000)
            {
                windows.push(window);
            }
        }
        true.into()
    }
    let mut windows: Vec<GameWindow> = Vec::new();
    unsafe {
        let _ = EnumWindows(
            Some(callback),
            LPARAM(&mut windows as *mut Vec<GameWindow> as isize),
        );
    }
    windows.sort_by(|a, b| {
        (b.visible && !b.minimized)
            .cmp(&(a.visible && !a.minimized))
            .then_with(|| b.window.area().cmp(&a.window.area()))
    });
    windows
}

/// The window to read: the foreground client, else the largest visible one.
/// The current pointer position in screen coordinates. Used only by the
/// explicit, user-started equipment sweep; it is never polled by a reader.
pub fn cursor_position() -> Option<(i32, i32)> {
    let mut point = POINT::default();
    unsafe { GetCursorPos(&mut point) }.ok()?;
    Some((point.x, point.y))
}

/// True when every sampled screen point inside `region` still belongs to this
/// BDO client. WGC captures window content even when another window covers it;
/// the CP/sweep readers use this check so a covered HUD is not read as current.
pub fn region_uncovered(window: &GameWindow, region: Rect) -> bool {
    if !region.is_valid() {
        return false;
    }
    let mut points = Vec::with_capacity(32);
    let left = window.client.x + region.x;
    let top = window.client.y + region.y;
    points.push((left + 2, top + 2));
    points.push((
        left + region.width as i32 - 3,
        top + region.height as i32 - 3,
    ));
    let mut y = top + 3;
    while y < top + region.height as i32 {
        let mut x = left + 3;
        while x < left + region.width as i32 {
            points.push((x, y));
            x += 24;
        }
        y += 24;
    }
    let target = HWND(window.hwnd as *mut c_void);
    points.into_iter().all(|(x, y)| unsafe {
        let point = POINT { x, y };
        let hit = WindowFromPoint(point);
        !hit.is_invalid() && GetAncestor(hit, GA_ROOT) == target
    })
}

pub fn select_game_window(windows: &[GameWindow]) -> Option<&GameWindow> {
    windows
        .iter()
        .find(|window| window.foreground)
        .or_else(|| {
            windows
                .iter()
                .find(|window| window.visible && !window.minimized)
        })
        .or_else(|| windows.first())
}

/// A captured frame and the moment the compositor produced it.
#[derive(Debug)]
pub struct CapturedFrame {
    pub image: image::RgbImage,
    pub quality: FrameQuality,
    pub captured_at: SystemTime,
    /// Time spent converting the GPU surface to RGB.
    pub copy_ms: f64,
}

/// One WGC session for one window.
pub struct WindowCapture {
    direct: IDirect3DDevice,
    pool: Direct3D11CaptureFramePool,
    _session: windows::Graphics::Capture::GraphicsCaptureSession,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    staging: Option<ID3D11Texture2D>,
    size: (u32, u32),
}

impl WindowCapture {
    pub fn open(window: &GameWindow) -> Result<Self, CaptureError> {
        static INIT: Once = Once::new();
        INIT.call_once(|| unsafe {
            // RPC_E_CHANGED_MODE means another library chose STA first. WGC's
            // free-threaded pool still works, so only a hard failure matters.
            let _ = RoInitialize(RO_INIT_MULTITHREADED);
        });
        unsafe {
            if !windows::Graphics::Capture::GraphicsCaptureSession::IsSupported().unwrap_or(false) {
                return Err(CaptureError::Unavailable(
                    "GraphicsCaptureSession is not supported".to_owned(),
                ));
            }
            let mut device: Option<ID3D11Device> = None;
            let mut context: Option<ID3D11DeviceContext> = None;
            let mut level = D3D_FEATURE_LEVEL_11_0;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                windows::Win32::Foundation::HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                Some(&mut level),
                Some(&mut context),
            )
            .map_err(|error| CaptureError::Backend(format!("D3D11 device: {error}")))?;
            let device = device
                .ok_or_else(|| CaptureError::Backend("D3D11 device was not created".to_owned()))?;
            let context = context
                .ok_or_else(|| CaptureError::Backend("D3D11 context was not created".to_owned()))?;

            let dxgi: IDXGIDevice = device
                .cast()
                .map_err(|error| CaptureError::Backend(format!("DXGI device: {error}")))?;
            let inspectable = CreateDirect3D11DeviceFromDXGIDevice(&dxgi)
                .map_err(|error| CaptureError::Backend(format!("Direct3D device: {error}")))?;
            let direct: IDirect3DDevice = inspectable
                .cast()
                .map_err(|error| CaptureError::Backend(format!("WinRT device: {error}")))?;

            let interop: IGraphicsCaptureItemInterop =
                windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
                    .map_err(|error| CaptureError::Unavailable(error.to_string()))?;
            let item: GraphicsCaptureItem = interop
                .CreateForWindow(HWND(window.hwnd as *mut c_void))
                .map_err(|error| {
                    CaptureError::Backend(format!(
                        "BDO did not allow a window capture ({error}); use borderless/windowed mode and run at the same privilege level as the game"
                    ))
                })?;
            let size = item
                .Size()
                .map_err(|error| CaptureError::Backend(error.to_string()))?;
            let width = u32::try_from(size.Width).unwrap_or(0);
            let height = u32::try_from(size.Height).unwrap_or(0);
            if width < 8 || height < 8 {
                return Err(CaptureError::Backend(
                    "the game window has no capturable content".to_owned(),
                ));
            }
            let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
                &direct,
                DirectXPixelFormat::B8G8R8A8UIntNormalized,
                2,
                size,
            )
            .map_err(|error| CaptureError::Backend(format!("capture frame pool: {error}")))?;
            let session = pool
                .CreateCaptureSession(&item)
                .map_err(|error| CaptureError::Backend(format!("capture session: {error}")))?;
            // The pointer is not part of the UI. Capturing it can insert a
            // spurious ink band and shift evidence; it is also the user's mouse.
            let _ = session.SetIsCursorCaptureEnabled(false);
            session
                .StartCapture()
                .map_err(|error| CaptureError::Backend(format!("start capture: {error}")))?;
            Ok(Self {
                direct,
                pool,
                _session: session,
                device,
                context,
                staging: None,
                size: (width, height),
            })
        }
    }

    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// Wait up to `timeout` for a frame. `None` means the pool had nothing new,
    /// which is normal when the game is static.
    pub fn next_frame(&mut self, timeout: Duration) -> Result<Option<CapturedFrame>, CaptureError> {
        let deadline = Instant::now() + timeout;
        loop {
            match self.pool.TryGetNextFrame() {
                Ok(frame) => {
                    let content = frame
                        .ContentSize()
                        .map_err(|error| CaptureError::Backend(error.to_string()))?;
                    let width = u32::try_from(content.Width).unwrap_or(0);
                    let height = u32::try_from(content.Height).unwrap_or(0);
                    if width < 8 || height < 8 {
                        continue;
                    }
                    if (width, height) != self.size {
                        // The client was resized; WGC needs a new pool size.
                        self.pool
                            .Recreate(
                                &self.direct,
                                DirectXPixelFormat::B8G8R8A8UIntNormalized,
                                2,
                                content,
                            )
                            .map_err(|error| CaptureError::Backend(error.to_string()))?;
                        self.size = (width, height);
                        self.staging = None;
                        continue;
                    }
                    let start = Instant::now();
                    let image = self.copy_frame(&frame, width, height)?;
                    let copy_ms = start.elapsed().as_secs_f64() * 1000.0;
                    return Ok(Some(CapturedFrame {
                        quality: inspect(&image),
                        image,
                        captured_at: SystemTime::now(),
                        copy_ms,
                    }));
                }
                Err(_) => {
                    if Instant::now() >= deadline {
                        return Ok(None);
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
        }
    }

    fn copy_frame(
        &mut self,
        frame: &windows::Graphics::Capture::Direct3D11CaptureFrame,
        width: u32,
        height: u32,
    ) -> Result<image::RgbImage, CaptureError> {
        unsafe {
            let surface = frame
                .Surface()
                .map_err(|error| CaptureError::Backend(error.to_string()))?;
            // A WinRT surface is not itself a D3D texture; the documented bridge
            // is IDirect3DDxgiInterfaceAccess. Querying for a texture directly
            // fails with E_NOINTERFACE.
            let access: IDirect3DDxgiInterfaceAccess = surface
                .cast()
                .map_err(|error| CaptureError::Backend(format!("capture surface: {error}")))?;
            let texture: ID3D11Texture2D = access
                .GetInterface()
                .map_err(|error| CaptureError::Backend(format!("capture texture: {error}")))?;
            let mut description = D3D11_TEXTURE2D_DESC::default();
            texture.GetDesc(&mut description);
            if description.Format.0 != 87 {
                return Err(CaptureError::Backend(format!(
                    "unexpected capture format {}",
                    description.Format.0
                )));
            }
            let staging = match &self.staging {
                Some(staging) if self.staging_matches(staging) => staging.clone(),
                _ => {
                    let mut staging_description = description;
                    staging_description.Usage = D3D11_USAGE_STAGING;
                    staging_description.BindFlags = 0;
                    staging_description.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
                    staging_description.MiscFlags = 0;
                    staging_description.MipLevels = 1;
                    staging_description.ArraySize = 1;
                    staging_description.SampleDesc.Count = 1;
                    staging_description.SampleDesc.Quality = 0;
                    let mut staging: Option<ID3D11Texture2D> = None;
                    self.device
                        .CreateTexture2D(&staging_description, None, Some(&mut staging as *mut _))
                        .map_err(|error| {
                            CaptureError::Backend(format!("staging texture: {error}"))
                        })?;
                    let staging = staging.ok_or_else(|| {
                        CaptureError::Backend("staging texture was not created".to_owned())
                    })?;
                    self.staging = Some(staging.clone());
                    staging
                }
            };
            self.context.CopyResource(&staging, &texture);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped as *mut _))
                .map_err(|error| CaptureError::Backend(format!("map capture frame: {error}")))?;
            if mapped.pData.is_null() {
                self.context.Unmap(&staging, 0);
                return Err(CaptureError::Backend(
                    "capture frame mapped to a null pointer".to_owned(),
                ));
            }
            let pitch = mapped.RowPitch as usize;
            let source =
                std::slice::from_raw_parts(mapped.pData as *const u8, pitch * height as usize);
            let mut pixels = vec![0u8; width as usize * height as usize * 3];
            for y in 0..height as usize {
                let row = &source[y * pitch..y * pitch + width as usize * 4];
                let target = &mut pixels[y * width as usize * 3..(y + 1) * width as usize * 3];
                for x in 0..width as usize {
                    target[x * 3] = row[x * 4 + 2];
                    target[x * 3 + 1] = row[x * 4 + 1];
                    target[x * 3 + 2] = row[x * 4];
                }
            }
            self.context.Unmap(&staging, 0);
            image::RgbImage::from_raw(width, height, pixels)
                .ok_or_else(|| CaptureError::Backend("capture frame size mismatch".to_owned()))
        }
    }

    fn staging_matches(&self, staging: &ID3D11Texture2D) -> bool {
        unsafe {
            let mut description = D3D11_TEXTURE2D_DESC::default();
            staging.GetDesc(&mut description);
            description.Width == self.size.0
                && description.Height == self.size.1
                && description.Usage == D3D11_USAGE_STAGING
        }
    }
}

impl Drop for WindowCapture {
    fn drop(&mut self) {
        // Releasing the WinRT references stops the session. Do not call
        // `Close` here: on Windows 11 its asynchronous frame-pool teardown can
        // race a still-running desktop process and fail with an access
        // violation after the capture thread has already returned.
    }
}

/// Lower the whole engine process below normal. Capture and OCR must never
/// compete with the game or the user's foreground work; threads inherit the
/// process class. Returns false when the OS refused the change.
pub fn lower_process_priority() -> bool {
    unsafe { SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS).is_ok() }
}

/// Memory this process is using now, and the peak since it started.
///
/// `private_bytes` is the process's pagefile commit, which is the number the
/// release budget tracks; the working set is reported beside it because that is
/// what Task Manager shows. `None` when Windows refuses the query.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemorySnapshot {
    pub working_set: u64,
    pub peak_working_set: u64,
    pub private_bytes: u64,
    pub peak_private_bytes: u64,
}

pub fn memory_snapshot() -> Option<MemorySnapshot> {
    let mut counters = PROCESS_MEMORY_COUNTERS::default();
    unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            &mut counters,
            std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        )
        .ok()?;
    }
    Some(MemorySnapshot {
        working_set: counters.WorkingSetSize as u64,
        peak_working_set: counters.PeakWorkingSetSize as u64,
        private_bytes: counters.PagefileUsage as u64,
        peak_private_bytes: counters.PeakPagefileUsage as u64,
    })
}

/// Version string for diagnostics.
pub fn backend_name() -> &'static str {
    "Windows.Graphics.Capture + Direct3D 11"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_game_identities_are_rejected() {
        assert!(!is_game_identity("chrome.exe", "Black Desert - YouTube"));
        assert!(!is_game_identity("blackdesertlauncher.exe", "Black Desert"));
        assert!(is_game_identity("blackdesert64.exe", "Black Desert"));
        assert!(is_game_identity("", "BLACK DESERT ONLINE"));
    }

    #[test]
    fn readiness_reports_the_first_real_blocker() {
        let window = GameWindow {
            hwnd: 1,
            pid: 1,
            exe: "blackdesert64.exe".to_owned(),
            title: "Black Desert".to_owned(),
            client: Rect::new(0, 0, 1920, 1080),
            window: Rect::new(0, 0, 1920, 1080),
            dpi: 96,
            visible: true,
            minimized: false,
            foreground: true,
            borderless: true,
        };
        let region = Rect::new(500, 200, 350, 300);
        assert_eq!(readiness(&window, region, true), Readiness::Ready);
        assert_eq!(
            readiness(&window, Rect::new(1900, 200, 350, 300), true),
            Readiness::RegionOutside
        );
        let mut hidden = window.clone();
        hidden.visible = false;
        assert_eq!(readiness(&hidden, region, true), Readiness::WindowHidden);
        let mut background = window;
        background.foreground = false;
        assert_eq!(
            readiness(&background, region, true),
            Readiness::NotForeground
        );
        assert_eq!(
            readiness(&background, region, false),
            Readiness::Ready,
            "background capture is an explicit opt-in"
        );
    }
}
