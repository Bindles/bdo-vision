//! Atomic, bounded shell settings. This file is presentation state only; it
//! never contains profile history, captures or credentials.
//!
//! Global hotkeys live in the optional `bindings` object of
//! `shell-settings.json`:
//!
//! ```json
//! {
//!   "hud": true,
//!   "hotkeys": true,
//!   "opacity": 85,
//!   "bindings": {
//!     "hud": "Ctrl+Alt+H",
//!     "settings": "Ctrl+Alt+S",
//!     "dashboard": "Ctrl+Alt+B",
//!     "quit": "Ctrl+Alt+Q"
//!   }
//! }
//! ```
//!
//! A binding uses `Ctrl`, `Alt`, `Shift` and `Win` (case-insensitive), then a
//! key: `A`–`Z`, `0`–`9` or `F1`–`F24`. At least one modifier is required.
//! An invalid or duplicate value falls back to that action's default, so an
//! old or hand-edited file can never stop the shell from starting.

use serde::{Deserialize, Serialize};
use std::io::Write as _;
use std::path::Path;
use thiserror::Error;

pub const FILE_NAME: &str = "shell-settings.json";
const MAX_BYTES: usize = 16_384;
const MAX_BINDING_CHARS: usize = 64;

pub const DEFAULT_HUD_HOTKEY: &str = "Ctrl+Alt+H";
pub const DEFAULT_SETTINGS_HOTKEY: &str = "Ctrl+Alt+S";
pub const DEFAULT_DASHBOARD_HOTKEY: &str = "Ctrl+Alt+B";
pub const DEFAULT_QUIT_HOTKEY: &str = "Ctrl+Alt+Q";

/// Win32 `MOD_*` bits. The shell adds `MOD_NOREPEAT` at registration.
pub const MODIFIER_ALT: u32 = 0x0001;
pub const MODIFIER_CONTROL: u32 = 0x0002;
pub const MODIFIER_SHIFT: u32 = 0x0004;
pub const MODIFIER_WIN: u32 = 0x0008;
pub const MODIFIER_NOREPEAT: u32 = 0x4000;

/// One parsed global hotkey. Modifiers are the Win32 `MOD_*` bits above.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hotkey {
    pub modifiers: u32,
    pub key: u32,
}

impl Hotkey {
    /// The value for `RegisterHotKey`: parsed modifiers plus `MOD_NOREPEAT`.
    pub fn registration_modifiers(self) -> u32 {
        self.modifiers | MODIFIER_NOREPEAT
    }
}

/// Parse `Ctrl+Shift+F5` into its Win32 virtual key and modifier bits.
///
/// The parser is strict on purpose: an unknown, empty, overlong or duplicated
/// token is `None`, and a key always needs at least one modifier. That keeps a
/// typo in a hand-edited file from registering an unexpected global shortcut.
pub fn parse_hotkey(text: &str) -> Option<Hotkey> {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > MAX_BINDING_CHARS {
        return None;
    }
    let parts: Vec<&str> = text.split('+').map(str::trim).collect();
    if !(2..=5).contains(&parts.len()) {
        return None;
    }
    let (key, modifiers) = parts.split_last()?;
    let key = parse_key(key)?;
    let mut bits = 0_u32;
    for modifier in modifiers {
        let bit = match modifier.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => MODIFIER_CONTROL,
            "alt" => MODIFIER_ALT,
            "shift" => MODIFIER_SHIFT,
            "win" | "meta" | "windows" => MODIFIER_WIN,
            _ => return None,
        };
        if bits & bit != 0 {
            return None;
        }
        bits |= bit;
    }
    (bits != 0).then_some(Hotkey {
        modifiers: bits,
        key,
    })
}

fn parse_key(text: &str) -> Option<u32> {
    let upper = text.to_ascii_uppercase();
    let mut characters = upper.chars();
    let (first, rest) = (characters.next()?, characters.next());
    match (first, rest) {
        ('A'..='Z' | '0'..='9', None) => Some(first as u32),
        ('F', Some(rest)) if rest.is_ascii_digit() => {
            let number = upper[1..].parse::<u32>().ok()?;
            (1..=24).contains(&number).then_some(0x70 + number - 1)
        }
        _ => None,
    }
}

/// One string per global action. The defaults are the shipped shortcuts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bindings {
    pub hud: String,
    pub settings: String,
    pub dashboard: String,
    pub quit: String,
}

impl Default for Bindings {
    fn default() -> Self {
        Self {
            hud: DEFAULT_HUD_HOTKEY.to_owned(),
            settings: DEFAULT_SETTINGS_HOTKEY.to_owned(),
            dashboard: DEFAULT_DASHBOARD_HOTKEY.to_owned(),
            quit: DEFAULT_QUIT_HOTKEY.to_owned(),
        }
    }
}

impl Bindings {
    /// Replace an invalid binding with its default and a later duplicate with
    /// its default when possible. A duplicate that cannot be resolved is left
    /// in place; [`Bindings::hotkeys`] drops it at registration time.
    pub fn normalized(mut self) -> Self {
        let defaults = Self::default();
        let fallbacks = [
            &defaults.hud,
            &defaults.settings,
            &defaults.dashboard,
            &defaults.quit,
        ];
        let mut slots: [&mut String; 4] = [
            &mut self.hud,
            &mut self.settings,
            &mut self.dashboard,
            &mut self.quit,
        ];
        let mut seen: Vec<Hotkey> = Vec::with_capacity(4);
        for (slot, fallback) in slots.iter_mut().zip(fallbacks) {
            match parse_hotkey(slot) {
                None => {
                    **slot = fallback.to_owned();
                    if let Some(hotkey) = parse_hotkey(fallback) {
                        seen.push(hotkey);
                    }
                }
                Some(hotkey) if seen.contains(&hotkey) => {
                    if let Some(parsed) = parse_hotkey(fallback)
                        && !seen.contains(&parsed)
                    {
                        **slot = fallback.to_owned();
                        seen.push(parsed);
                    }
                }
                Some(hotkey) => seen.push(hotkey),
            }
        }
        self
    }

    /// The four effective shortcuts in `hud`, `settings`, `dashboard`, `quit`
    /// order. An invalid or duplicated entry is `None`, never a different key.
    pub fn hotkeys(&self) -> [Option<Hotkey>; 4] {
        let mut seen: Vec<Hotkey> = Vec::with_capacity(4);
        [&self.hud, &self.settings, &self.dashboard, &self.quit].map(|value| {
            let hotkey = parse_hotkey(value)?;
            if seen.contains(&hotkey) {
                None
            } else {
                seen.push(hotkey);
                Some(hotkey)
            }
        })
    }
}

#[derive(Debug, Error)]
pub enum SettingsError {
    #[error("could not read {path}: {source}")]
    Read {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("settings are larger than {MAX_BYTES} bytes")]
    TooLarge,
    #[error("could not parse settings: {0}")]
    Parse(#[from] serde_json::Error),
    #[error("could not write {path}: {source}")]
    Write {
        path: String,
        #[source]
        source: std::io::Error,
    },
}

/// User-visible preferences. Unknown fields are ignored for forward
/// compatibility; values are clamped before they reach the Win32 layer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub hud: bool,
    pub hotkeys: bool,
    /// Whole-window opacity, 40–100 percent.
    pub opacity: u8,
    /// Global shortcut strings. See the module comment for the JSON keys.
    pub(crate) bindings: Bindings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            hud: true,
            hotkeys: true,
            opacity: 85,
            bindings: Bindings::default(),
        }
    }
}

impl Settings {
    pub fn normalized(mut self) -> Self {
        self.opacity = self.opacity.clamp(40, 100);
        self.bindings = self.bindings.normalized();
        self
    }

    pub fn alpha(&self) -> u8 {
        ((u16::from(self.opacity.clamp(40, 100)) * 255) / 100) as u8
    }

    pub fn next_opacity(&self) -> u8 {
        match self.opacity.clamp(40, 100) {
            value if value < 60 => 60,
            value if value < 75 => 75,
            value if value < 85 => 85,
            value if value < 95 => 95,
            _ => 60,
        }
    }
}

/// A missing file is the default; a malformed file is an error so the caller
/// can warn and fall back without silently rewriting the user's choice.
pub fn load(path: &Path) -> Result<Settings, SettingsError> {
    if !path.is_file() {
        return Ok(Settings::default());
    }
    if let Ok(metadata) = std::fs::metadata(path)
        && metadata.len() > MAX_BYTES as u64
    {
        return Err(SettingsError::TooLarge);
    }
    let bytes = std::fs::read(path).map_err(|source| SettingsError::Read {
        path: path.display().to_string(),
        source,
    })?;
    if bytes.len() > MAX_BYTES {
        return Err(SettingsError::TooLarge);
    }
    let settings: Settings = serde_json::from_slice(&bytes)?;
    Ok(settings.normalized())
}

/// Write a sibling temporary file, fsync it, then replace the destination. The
/// shell never leaves a partially written preference file behind.
pub fn save(path: &Path, settings: &Settings) -> Result<(), SettingsError> {
    let settings = settings.clone().normalized();
    let bytes = serde_json::to_vec_pretty(&settings)?;
    if bytes.len() > MAX_BYTES {
        return Err(SettingsError::TooLarge);
    }
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent).map_err(|source| SettingsError::Write {
            path: path.display().to_string(),
            source,
        })?;
    }
    let temp = path.with_extension("json.tmp");
    let write = || -> Result<(), std::io::Error> {
        let mut file = std::fs::File::create(&temp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        std::fs::rename(&temp, path)?;
        Ok(())
    };
    if let Err(source) = write() {
        let _ = std::fs::remove_file(&temp);
        return Err(SettingsError::Write {
            path: path.display().to_string(),
            source,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_bounded_and_have_a_visible_hud() {
        let value = Settings::default();
        assert!(value.hud);
        assert!(value.hotkeys);
        assert_eq!(value.opacity, 85);
        assert_eq!(value.alpha(), 216);
        assert_eq!(value.bindings, Bindings::default());
    }

    #[test]
    fn out_of_range_opacity_is_clamped_on_load_and_save() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        std::fs::write(&path, r#"{"hud":false,"hotkeys":true,"opacity":2}"#).unwrap();
        let loaded = load(&path).unwrap();
        assert_eq!(loaded.opacity, 40);
        save(&path, &loaded).unwrap();
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved["opacity"], 40);
        assert_eq!(saved["hud"], false);
    }

    #[test]
    fn a_settings_file_round_trips_atomically() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        let value = Settings {
            hud: false,
            hotkeys: false,
            opacity: 75,
            bindings: Bindings::default(),
        };
        save(&path, &value).unwrap();
        assert_eq!(load(&path).unwrap(), value);
        assert!(!path.with_extension("json.tmp").exists());
    }

    #[test]
    fn a_second_save_replaces_the_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        save(&path, &Settings::default()).unwrap();
        let changed = Settings {
            hud: false,
            hotkeys: true,
            opacity: 95,
            bindings: Bindings::default(),
        };
        save(&path, &changed).unwrap();
        assert_eq!(load(&path).unwrap(), changed);
    }

    #[test]
    fn a_malformed_file_is_reported_without_being_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        std::fs::write(&path, "{not json").unwrap();
        assert!(matches!(load(&path), Err(SettingsError::Parse(_))));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{not json");
    }

    #[test]
    fn old_settings_without_bindings_load_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        std::fs::write(&path, r#"{"hud":false,"hotkeys":true,"opacity":85}"#).unwrap();
        let loaded = load(&path).unwrap();
        assert_eq!(loaded.bindings, Bindings::default());
    }

    #[test]
    fn custom_bindings_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        let mut value = Settings {
            hud: false,
            hotkeys: false,
            opacity: 75,
            bindings: Bindings::default(),
        };
        value.bindings.hud = "Ctrl+Shift+F5".to_owned();
        value.bindings.quit = "Alt+0".to_owned();
        save(&path, &value).unwrap();
        assert_eq!(load(&path).unwrap(), value);
    }

    #[test]
    fn invalid_bindings_fall_back_per_action() {
        let bindings = Bindings {
            hud: "H".to_owned(),
            settings: "Ctrl+Nope".to_owned(),
            dashboard: String::new(),
            quit: "x".repeat(MAX_BINDING_CHARS + 1),
        }
        .normalized();
        assert_eq!(bindings, Bindings::default());
    }

    #[test]
    fn duplicate_bindings_fall_back_and_never_register_twice() {
        let bindings = Bindings {
            settings: DEFAULT_HUD_HOTKEY.to_owned(),
            ..Bindings::default()
        }
        .normalized();
        assert_eq!(bindings.settings, DEFAULT_SETTINGS_HOTKEY);
        assert_eq!(bindings.hotkeys().iter().flatten().count(), 4);

        let shared = Bindings {
            hud: "Ctrl+Alt+X".to_owned(),
            settings: "Ctrl+Alt+X".to_owned(),
            dashboard: "Ctrl+Alt+X".to_owned(),
            quit: "Ctrl+Alt+X".to_owned(),
        }
        .normalized();
        let effective = shared.hotkeys();
        assert_eq!(effective[0].map(|hotkey| hotkey.key), Some('X' as u32));
        assert_eq!(effective.iter().flatten().count(), 4);
        let mut unique: Vec<Hotkey> = effective.iter().flatten().copied().collect();
        unique.sort_by_key(|hotkey| (hotkey.modifiers, hotkey.key));
        unique.dedup();
        assert_eq!(unique.len(), 4);
    }

    #[test]
    fn parsing_covers_modifiers_keys_and_rejections() {
        assert_eq!(
            parse_hotkey("Ctrl+Shift+F5"),
            Some(Hotkey {
                modifiers: MODIFIER_CONTROL | MODIFIER_SHIFT,
                key: 0x74,
            })
        );
        assert_eq!(parse_hotkey("shift+ctrl+f5"), parse_hotkey("Ctrl+Shift+F5"));
        assert!(parse_hotkey("Alt+0").is_some());
        assert!(parse_hotkey("Win+F24").is_some());
        assert!(parse_hotkey("Meta+A").is_some());
        assert_eq!(
            parse_hotkey("Ctrl+Alt+H").map(|hotkey| hotkey.registration_modifiers()),
            Some(MODIFIER_CONTROL | MODIFIER_ALT | MODIFIER_NOREPEAT)
        );
        for invalid in [
            "",
            "H",
            "5",
            "F5",
            "Ctrl",
            "Ctrl+Nope",
            "Ctrl+",
            "Ctrl+F25",
            "Ctrl+F0",
            "Ctrl+Ctrl+A",
            "Ctrl+Alt+H+X",
        ] {
            assert!(parse_hotkey(invalid).is_none(), "{invalid:?}");
        }
        let overlong = format!("Ctrl+{}", "A".repeat(MAX_BINDING_CHARS));
        assert!(parse_hotkey(&overlong).is_none());
    }

    #[test]
    fn opacity_cycles_through_known_presets() {
        assert_eq!(
            Settings {
                opacity: 40,
                ..Settings::default()
            }
            .next_opacity(),
            60
        );
        assert_eq!(
            Settings {
                opacity: 60,
                ..Settings::default()
            }
            .next_opacity(),
            75
        );
        assert_eq!(
            Settings {
                opacity: 85,
                ..Settings::default()
            }
            .next_opacity(),
            95
        );
        assert_eq!(
            Settings {
                opacity: 95,
                ..Settings::default()
            }
            .next_opacity(),
            60
        );
    }
}
