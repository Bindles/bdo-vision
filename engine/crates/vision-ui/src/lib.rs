//! The native P4 shell surface for BDO Vision.
//!
//! `vision-ui` owns presentation only: tray, hotkeys, the click-through status
//! HUD and the settings window. The bridge and OCR reader live outside this
//! crate. A [`Host`] supplies a small read-only snapshot; the shell never reads
//! the profile, captures pixels or runs recognition on the UI thread.

mod model;
pub mod planner;
mod settings;
pub mod workerman_view;

#[cfg(windows)]
mod planner_window;
#[cfg(windows)]
mod windows;

pub use model::{
    Anchor, Host, HudLines, LootCommand, LootState, ShellSnapshot, ToolSnapshot, hud_lines,
};
pub use settings::{FILE_NAME as SETTINGS_FILE, Settings, SettingsError, load, save};

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;
use thiserror::Error;

/// What the shell should create when it starts.
#[derive(Debug, Clone)]
pub struct Options {
    pub tray: bool,
    pub hud: bool,
    pub open_settings: bool,
    /// Test/diagnostic aid: close the message loop after this long.
    pub run_for: Option<Duration>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            tray: true,
            hud: true,
            open_settings: false,
            run_for: None,
        }
    }
}

#[derive(Debug, Error)]
pub enum UiError {
    #[error("the native shell requires Windows")]
    Unsupported,
    #[error("settings: {0}")]
    Settings(#[from] SettingsError),
    #[error("Windows shell: {0}")]
    Windows(String),
    #[error("I/O: {0}")]
    Io(#[from] std::io::Error),
}

/// Run the native message loop until the tray Quit command, a hotkey or the
/// `running` flag asks it to stop. The caller owns the bridge and reader and
/// must set `running` to false before joining them.
#[cfg(windows)]
pub fn run(
    host: Arc<dyn Host>,
    settings: Settings,
    settings_path: PathBuf,
    running: Arc<AtomicBool>,
    options: Options,
) -> Result<(), UiError> {
    windows::run(host, settings, settings_path, running, options)
}

#[cfg(not(windows))]
pub fn run(
    _host: Arc<dyn Host>,
    _settings: Settings,
    _settings_path: PathBuf,
    _running: Arc<AtomicBool>,
    _options: Options,
) -> Result<(), UiError> {
    Err(UiError::Unsupported)
}
