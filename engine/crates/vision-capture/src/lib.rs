//! The capture layer: verified BDO geometry, saved UI layout, and frames.
//!
//! `layout` is platform-free and unit-tested everywhere. The Windows module is
//! the only code that talks to the compositor.

pub mod layout;
pub mod quality;
pub mod rect;

#[cfg(windows)]
pub mod windows;

#[cfg(not(windows))]
pub mod windows {
    //! A compile-time stub so the workspace tests on non-Windows machines.

    use crate::rect::Rect;

    #[derive(Debug, Clone)]
    pub struct GameWindow {
        pub hwnd: isize,
        pub pid: u32,
        pub exe: String,
        pub title: String,
        pub client: Rect,
        pub window: Rect,
        pub dpi: u32,
        pub visible: bool,
        pub minimized: bool,
        pub foreground: bool,
        pub borderless: bool,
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
            "BDO capture requires Windows"
        }
    }

    #[derive(Debug, thiserror::Error)]
    #[error("BDO capture requires Windows")]
    pub struct CaptureError;

    #[derive(Debug)]
    pub struct CapturedFrame {
        pub image: image::RgbImage,
        pub quality: crate::quality::FrameQuality,
        pub captured_at: std::time::SystemTime,
        pub copy_ms: f64,
    }

    pub struct WindowCapture;

    impl WindowCapture {
        pub fn open(_: &GameWindow) -> Result<Self, CaptureError> {
            Err(CaptureError)
        }

        pub fn size(&self) -> (u32, u32) {
            (0, 0)
        }

        pub fn next_frame(
            &mut self,
            _: std::time::Duration,
        ) -> Result<Option<CapturedFrame>, CaptureError> {
            Err(CaptureError)
        }
    }

    pub fn find_game_windows() -> Vec<GameWindow> {
        Vec::new()
    }

    pub fn select_game_window(_: &[GameWindow]) -> Option<&GameWindow> {
        None
    }

    pub fn cursor_position() -> Option<(i32, i32)> {
        None
    }

    pub fn region_uncovered(_: &GameWindow, _: Rect) -> bool {
        false
    }

    pub fn readiness(_: &GameWindow, _: Rect, _: bool) -> Readiness {
        Readiness::GameNotRunning
    }

    pub fn backend_name() -> &'static str {
        "unavailable (not Windows)"
    }

    pub fn lower_process_priority() -> bool {
        false
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct MemorySnapshot {
        pub working_set: u64,
        pub peak_working_set: u64,
        pub private_bytes: u64,
        pub peak_private_bytes: u64,
    }

    pub fn memory_snapshot() -> Option<MemorySnapshot> {
        None
    }
}

pub use layout::{FeedArea, FoundLayout, SavedLayout, find_saved_layout, parse_saved_layout};
pub use quality::{FrameQuality, inspect};
pub use rect::{Rect, RegionError};
