//! Pure state shown by the HUD and settings window.

use std::fmt::Write as _;

/// One tool row copied out of the bridge, never a borrow of bridge state.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolSnapshot {
    pub name: String,
    pub current: i64,
    pub maximum: i64,
    pub percent: f64,
    pub state: String,
}

/// A read-only view supplied by the application wiring.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ShellSnapshot {
    pub bridge_url: String,
    pub port: u16,
    pub signal: u64,
    pub stage: String,
    pub detail: String,
    pub tool: Option<ToolSnapshot>,
    /// The verified BDO client rectangle, when one is present. The shell uses
    /// this only to place the HUD; it never captures pixels.
    pub anchor: Option<Anchor>,
}

impl ShellSnapshot {
    /// A row is current only while the producer marks it active. A paused or
    /// unreadable scan retains the last row as history, and the HUD must not
    /// present that history as a current durability reading.
    pub fn active_tool(&self) -> Option<&ToolSnapshot> {
        self.tool
            .as_ref()
            .filter(|tool| tool.state.to_ascii_lowercase().starts_with("active"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Anchor {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// The explicit capture controls available in the native shell. A control
/// changes scheduling only; it never writes a reading, a profile or an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LootState {
    /// This build or command line has no loot producer.
    #[default]
    Disabled,
    Stopped,
    Running,
    Paused,
    Failed,
}

impl LootState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Disabled => "not enabled",
            Self::Stopped => "stopped",
            Self::Running => "running",
            Self::Paused => "paused",
            Self::Failed => "failed",
        }
    }

    pub fn enabled(self) -> bool {
        self != Self::Disabled
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LootCommand {
    Start,
    Pause,
    Stop,
}

/// What the tray application must provide. It cannot write a reading or touch
/// the profile; the loot commands only start, pause or stop capture.
pub trait Host: Send + Sync {
    fn snapshot(&self) -> ShellSnapshot;
    fn dashboard_url(&self) -> String;
    fn planner_url(&self) -> Option<String>;
    /// Consume a browser `/show` request. The native shell owns the visible
    /// surface, so the bridge cannot act on this itself.
    fn take_show_request(&self) -> bool {
        false
    }

    /// A producer that is not enabled reports `Disabled`, and the shell shows
    /// no capture controls for it.
    fn loot_state(&self) -> LootState {
        LootState::Disabled
    }

    /// Commands are idempotent. A stop does not release the profile lock; the
    /// process still owns the profile until the app exits.
    fn loot_command(&self, _: LootCommand) {}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HudLines {
    pub title: String,
    pub primary: String,
    pub secondary: String,
    pub footer: String,
}

/// Format the compact HUD. The three lines are deliberately short: a missing
/// read remains visibly unknown, and the bridge identity is always present.
pub fn hud_lines(snapshot: &ShellSnapshot) -> HudLines {
    let active = snapshot.active_tool();
    let primary = match active {
        Some(tool) if !tool.name.trim().is_empty() => tool.name.clone(),
        _ => stage_title(&snapshot.stage).to_owned(),
    };
    let secondary = match active {
        Some(tool) => format!(
            "{} / {}  ·  {:.1}%",
            thousands(tool.current),
            thousands(tool.maximum),
            tool.percent
        ),
        None => truncate(&snapshot.detail, 58),
    };
    let footer = if snapshot.port == 0 {
        "Bridge not ready".to_owned()
    } else if snapshot.signal == 0 {
        format!("Bridge :{}  ·  waiting", snapshot.port)
    } else {
        format!("Bridge :{}  ·  signal {}", snapshot.port, snapshot.signal)
    };
    HudLines {
        title: "BDO Vision".to_owned(),
        primary: truncate(&primary, 30),
        secondary: truncate(&secondary, 44),
        footer,
    }
}

fn stage_title(stage: &str) -> &'static str {
    match stage {
        "tracking" | "found" => "Tool verified",
        "confirming" => "Confirming tool",
        "paused" => "Capture paused",
        "waiting" | "idle" | "" => "Waiting for BDO",
        "ambiguous" => "Checking several tools",
        "unreadable" => "Durability unreadable",
        "error" => "Reader retrying",
        _ => "Tool reader",
    }
}

fn thousands(value: i64) -> String {
    let negative = value < 0;
    let digits = value.unsigned_abs().to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    if negative {
        grouped.push('-');
    }
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    grouped
}

fn truncate(text: &str, limit: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    let mut out = String::with_capacity(limit + 1);
    for ch in text.chars().take(limit.saturating_sub(1)) {
        out.push(ch);
    }
    let _ = write!(out, "…");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot() -> ShellSnapshot {
        ShellSnapshot {
            bridge_url: "http://127.0.0.1:7288".to_owned(),
            port: 7288,
            signal: 4,
            stage: "tracking".to_owned(),
            detail: "Alchemy Tool · 2480 / 3000".to_owned(),
            tool: Some(ToolSnapshot {
                name: "Alchemy Tool".to_owned(),
                current: 2480,
                maximum: 3000,
                percent: 82.7,
                state: "Active · verified".to_owned(),
            }),
            anchor: None,
        }
    }

    #[test]
    fn a_verified_tool_formats_with_grouped_numbers_and_signal() {
        let lines = hud_lines(&snapshot());
        assert_eq!(lines.title, "BDO Vision");
        assert_eq!(lines.primary, "Alchemy Tool");
        assert_eq!(lines.secondary, "2,480 / 3,000  ·  82.7%");
        assert_eq!(lines.footer, "Bridge :7288  ·  signal 4");
    }

    #[test]
    fn an_unknown_read_does_not_invent_a_tool() {
        let mut value = snapshot();
        value.tool = None;
        value.stage = "paused".to_owned();
        value.detail = "The BDO window is minimized; no durability was accepted.".to_owned();
        value.signal = 0;
        let lines = hud_lines(&value);
        assert_eq!(lines.primary, "Capture paused");
        assert!(lines.secondary.starts_with("The BDO window is minimized"));
        assert_eq!(lines.footer, "Bridge :7288  ·  waiting");
    }

    #[test]
    fn a_paused_row_is_history_not_a_current_reading() {
        let mut value = snapshot();
        value.stage = "paused".to_owned();
        value.detail = "The BDO window is minimized; no durability was accepted.".to_owned();
        value.tool.as_mut().unwrap().state = "Last verified · awaiting refresh".to_owned();
        let lines = hud_lines(&value);
        assert_eq!(lines.primary, "Capture paused");
        assert!(lines.secondary.starts_with("The BDO window is minimized"));
        assert!(!lines.secondary.contains("2,480"));
        assert!(value.active_tool().is_none());
    }

    #[test]
    fn long_detail_is_bounded_on_a_character_boundary() {
        let mut value = snapshot();
        value.tool = None;
        value.detail = "界".repeat(80);
        let lines = hud_lines(&value);
        assert!(lines.secondary.ends_with('…'));
        assert!(lines.secondary.chars().count() <= 44);
        assert!(lines.primary.chars().count() <= 30);
    }

    #[test]
    fn a_missing_bridge_is_not_shown_as_port_zero() {
        let mut value = snapshot();
        value.port = 0;
        value.signal = 0;
        assert_eq!(hud_lines(&value).footer, "Bridge not ready");
    }
}
