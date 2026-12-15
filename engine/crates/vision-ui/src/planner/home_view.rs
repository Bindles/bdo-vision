//! Read-only Home page model.
//!
//! The source supplies typed snapshot values built from the existing profile
//! ledger, `settings.json` and saved sessions. This module only parses and
//! formats those values; it never opens SQLite, reads a settings file, writes
//! a profile or starts capture.

use super::{PageState, format_count, format_observed, format_recorded};
use serde_json::{Map, Value};

/// Accepted loot totals. The scopes match Python `ledger_totals`: lifetime
/// quantity, today's quantity, today's crafted (including auto-craft members),
/// today's rare and today's event count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HomeTotals {
    pub lifetime_units: i64,
    pub today_units: i64,
    pub crafted: i64,
    pub rare: i64,
    pub events: i64,
}

/// One lean recent session. Only the fields the Home table and rail show are
/// kept; values are not enriched with prices or unmeasured rates.
#[derive(Debug, Clone, PartialEq)]
pub struct HomeSession {
    pub id: String,
    pub spot: String,
    pub observed_seconds: f64,
    pub units: i64,
}

/// Saved reader settings. Each field is optional so a missing or invalid key
/// stays visibly unknown instead of being guessed.
#[derive(Debug, Clone, PartialEq)]
pub struct HomeReaderHealth {
    pub loot_enabled: Option<bool>,
    pub loot_feed: Option<String>,
    pub record_loot: Option<bool>,
    pub share_crafting_loot: Option<bool>,
    pub craft_tracking: Option<bool>,
    pub track_rare: Option<bool>,
    pub lite_use: Option<bool>,
    pub detailed_craft_tracking: Option<bool>,
    pub loot_auto_align: Option<bool>,
    pub loot_interval: Option<f64>,
}

/// One derived lifetime milestone. It is display state only; this view never
/// creates or changes `platform_achievements`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HomeMilestone {
    pub units: i64,
    pub unlocked: bool,
}

/// The saved capture clock, independent of live Python health.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HomeCaptureClock {
    pub observed_seconds: f64,
    pub paused_seconds: f64,
}

/// Text tone for one detail-rail line. The window maps it to its palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HomeTone {
    Normal,
    Muted,
    Good,
    Warning,
    Heading,
}

/// One formatted detail-rail line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeDetailLine {
    pub text: String,
    pub tone: HomeTone,
}

/// The read-only Home page. `sessions: None` means the insights schema is not
/// available; `Some(empty)` means it exists and has no qualifying session.
#[derive(Debug, Clone, PartialEq)]
pub struct HomePage {
    pub state: PageState,
    pub today: Option<String>,
    pub ledger_state: String,
    pub ledger_note: Option<String>,
    pub settings_state: String,
    pub settings_note: Option<String>,
    pub totals: Option<HomeTotals>,
    pub daily_goal: Option<i64>,
    pub daily_goal_source: String,
    pub milestones: Option<Vec<HomeMilestone>>,
    pub sessions: Option<Vec<HomeSession>>,
    pub sessions_note: Option<String>,
    pub latest_recorded_at: Option<String>,
    pub uncertain_observations: Option<i64>,
    pub capture_clock: Option<HomeCaptureClock>,
    pub reader: Option<HomeReaderHealth>,
    pub basis: String,
}

impl Default for HomePage {
    fn default() -> Self {
        Self::loading()
    }
}

impl HomePage {
    pub fn loading() -> Self {
        Self {
            state: PageState::Loading,
            today: None,
            ledger_state: String::new(),
            ledger_note: None,
            settings_state: String::new(),
            settings_note: None,
            totals: None,
            daily_goal: None,
            daily_goal_source: String::new(),
            milestones: None,
            sessions: None,
            sessions_note: None,
            latest_recorded_at: None,
            uncertain_observations: None,
            capture_clock: None,
            reader: None,
            basis: String::new(),
        }
    }

    pub fn unavailable(message: impl Into<String>) -> Self {
        Self {
            state: PageState::Unavailable(message.into()),
            ..Self::loading()
        }
    }

    /// Parse the exact object returned by `vision_planners::home::snapshot`.
    /// A malformed contract is an error so the host shows unavailable instead
    /// of presenting a partial snapshot as complete.
    pub fn from_snapshot(value: &Value) -> Result<Self, String> {
        let object = value
            .as_object()
            .ok_or_else(|| "the Home snapshot is not an object".to_owned())?;
        if object.get("schema").and_then(Value::as_i64) != Some(1) {
            return Err("the Home snapshot schema is missing or unsupported".to_owned());
        }
        let ledger_state = required_text(object, "ledger_state")?;
        if !matches!(ledger_state.as_str(), "ready" | "missing" | "partial") {
            return Err("the ledger state is invalid".to_owned());
        }
        let settings_state = required_text(object, "settings_state")?;
        if !matches!(settings_state.as_str(), "saved" | "missing" | "invalid") {
            return Err("the settings state is invalid".to_owned());
        }
        let today = optional_text(object, "today");
        let totals = match object.get("totals") {
            None | Some(Value::Null) => None,
            Some(value) => Some(parse_totals(value)?),
        };
        let daily_goal = match object.get("daily_goal") {
            None | Some(Value::Null) => None,
            Some(value) => Some(
                value
                    .as_i64()
                    .filter(|goal| (1..=100_000_000).contains(goal))
                    .ok_or_else(|| "daily goal is outside 1–100,000,000".to_owned())?,
            ),
        };
        let daily_goal_source = object
            .get("daily_goal_source")
            .and_then(Value::as_str)
            .filter(|source| matches!(*source, "saved" | "default" | "unknown"))
            .ok_or_else(|| "the daily goal source is missing".to_owned())?
            .to_owned();
        let milestones = match object.get("milestones") {
            None | Some(Value::Null) => None,
            Some(value) => Some(parse_milestones(value)?),
        };
        let sessions = match object.get("sessions") {
            None | Some(Value::Null) => None,
            Some(value) => Some(parse_sessions(value)?),
        };
        let sessions_note = optional_text(object, "sessions_note");
        if sessions.is_none() && sessions_note.is_none() {
            return Err("recent sessions are unavailable without a note".to_owned());
        }
        let latest_recorded_at = optional_text(object, "latest_recorded_at");
        let uncertain_observations = match object.get("uncertain_observations") {
            None | Some(Value::Null) => None,
            Some(value) => Some(
                value
                    .as_i64()
                    .filter(|count| *count >= 0)
                    .ok_or_else(|| "uncertain observations is invalid".to_owned())?,
            ),
        };
        let capture_clock = match object.get("capture_clock") {
            None | Some(Value::Null) => None,
            Some(value) => Some(parse_capture_clock(value)?),
        };
        let reader = match object.get("reader") {
            None | Some(Value::Null) => None,
            Some(value) => Some(parse_reader(value)?),
        };
        let basis = required_text(object, "basis")?;
        Ok(Self {
            state: PageState::Ready,
            today,
            ledger_state,
            ledger_note: optional_text(object, "ledger_note"),
            settings_state,
            settings_note: optional_text(object, "settings_note"),
            totals,
            daily_goal,
            daily_goal_source,
            milestones,
            sessions,
            sessions_note,
            latest_recorded_at,
            uncertain_observations,
            capture_clock,
            reader,
            basis,
        })
    }

    pub fn selected_session(&self, index: Option<usize>) -> Option<&HomeSession> {
        index.and_then(|index| self.sessions.as_ref()?.get(index))
    }

    pub fn goal_percent(&self) -> Option<i64> {
        let totals = self.totals?;
        let goal = self.daily_goal?;
        if goal <= 0 {
            return None;
        }
        let percent = (totals.today_units as f64 / goal as f64 * 100.0)
            .clamp(0.0, 100.0)
            .floor() as i64;
        Some(percent)
    }

    pub fn goal_remaining(&self) -> Option<i64> {
        let totals = self.totals?;
        let goal = self.daily_goal?;
        Some((goal - totals.today_units).max(0))
    }

    pub fn goal_complete(&self) -> bool {
        self.totals
            .zip(self.daily_goal)
            .is_some_and(|(totals, goal)| totals.today_units >= goal)
    }

    pub fn goal_summary(&self) -> String {
        match (self.totals, self.daily_goal) {
            (Some(totals), Some(goal)) if totals.today_units >= goal => {
                format!(
                    "Goal complete · {} / {} units",
                    format_count(Some(totals.today_units)),
                    format_count(Some(goal))
                )
            }
            (Some(totals), Some(goal)) => format!(
                "{} to go · {} / {} units",
                format_count(Some((goal - totals.today_units).max(0))),
                format_count(Some(totals.today_units)),
                format_count(Some(goal))
            ),
            (None, Some(goal)) => {
                format!("{} goal · today's units unknown", format_count(Some(goal)))
            }
            (_, None) => "Daily goal unknown".to_owned(),
        }
    }

    pub fn unlocked_milestones(&self) -> usize {
        self.milestones
            .as_ref()
            .map(|rows| rows.iter().filter(|row| row.unlocked).count())
            .unwrap_or(0)
    }

    /// One scrollable detail rail for Home: goal, milestones, selected session
    /// and persisted reader health. Live Python capture health is never
    /// invented; the rail says it is not persisted.
    pub fn detail_lines(&self, selected: Option<usize>) -> Vec<HomeDetailLine> {
        let mut lines = Vec::new();
        let mut push = |text: String, tone: HomeTone| {
            lines.push(HomeDetailLine { text, tone });
        };

        let goal_tone = match (self.totals, self.daily_goal) {
            (_, None) => HomeTone::Warning,
            _ if self.goal_complete() => HomeTone::Good,
            _ => HomeTone::Normal,
        };
        push("DAILY GOAL".to_owned(), HomeTone::Heading);
        push(self.goal_summary(), goal_tone);
        if let Some(percent) = self.goal_percent() {
            push(
                format!("Progress · {percent}% of the saved goal"),
                HomeTone::Muted,
            );
        }
        if let Some(note) = &self.ledger_note {
            push(note.clone(), HomeTone::Muted);
        }
        if let Some(note) = &self.settings_note {
            push(note.clone(), HomeTone::Muted);
        }

        push("LIFETIME MILESTONES".to_owned(), HomeTone::Heading);
        match &self.milestones {
            None => push(
                "Milestones unavailable — lifetime units are unknown.".to_owned(),
                HomeTone::Warning,
            ),
            Some(rows) => {
                for row in rows {
                    if row.unlocked {
                        push(
                            format!("{} units unlocked", format_count(Some(row.units))),
                            HomeTone::Good,
                        );
                    } else {
                        push(
                            format!("{} units — not reached", format_count(Some(row.units))),
                            HomeTone::Muted,
                        );
                    }
                }
                push(
                    "Derived from accepted units; no reward write.".to_owned(),
                    HomeTone::Muted,
                );
            }
        }

        push("SELECTED SESSION".to_owned(), HomeTone::Heading);
        match (&self.sessions, self.selected_session(selected)) {
            (None, _) => push(
                self.sessions_note
                    .clone()
                    .unwrap_or_else(|| "Recent sessions are unavailable.".to_owned()),
                HomeTone::Warning,
            ),
            (Some(rows), _) if rows.is_empty() => push(
                "No recent grind or treasure sessions.".to_owned(),
                HomeTone::Muted,
            ),
            (Some(_), None) => push(
                "Select a session to see its id.".to_owned(),
                HomeTone::Muted,
            ),
            (Some(_), Some(session)) => {
                push(format!("Id · {}", session.id), HomeTone::Muted);
                push(
                    format!(
                        "Spot · {}",
                        if session.spot.is_empty() {
                            "—"
                        } else {
                            session.spot.as_str()
                        }
                    ),
                    HomeTone::Normal,
                );
                push(
                    format!(
                        "Observed · {} · Units {}",
                        format_observed(Some(session.observed_seconds)),
                        format_count(Some(session.units))
                    ),
                    HomeTone::Normal,
                );
            }
        }

        push(
            "READER HEALTH · SAVED SETTINGS".to_owned(),
            HomeTone::Heading,
        );
        push(
            "Live capture health is not persisted by Python.".to_owned(),
            HomeTone::Muted,
        );
        match &self.reader {
            None => push(
                self.settings_note
                    .clone()
                    .unwrap_or_else(|| "Saved reader settings are unknown.".to_owned()),
                HomeTone::Warning,
            ),
            Some(reader) => {
                push(
                    format!("Tracking · {}", on_off(reader.loot_enabled)),
                    bool_tone(reader.loot_enabled, true),
                );
                push(
                    format!(
                        "Feed · {}",
                        reader.loot_feed.as_deref().unwrap_or("Unknown")
                    ),
                    if reader.loot_feed.is_some() {
                        HomeTone::Normal
                    } else {
                        HomeTone::Warning
                    },
                );
                push(
                    format!("Recording · {}", on_off(reader.record_loot)),
                    bool_tone(reader.record_loot, true),
                );
                push(
                    format!(
                        "Share crafting loot · {}",
                        on_off(reader.share_crafting_loot)
                    ),
                    bool_tone(reader.share_crafting_loot, false),
                );
                push(
                    format!("Craft tracking · {}", on_off(reader.craft_tracking)),
                    bool_tone(reader.craft_tracking, true),
                );
                push(
                    format!("Rare log · {}", on_off(reader.track_rare)),
                    bool_tone(reader.track_rare, true),
                );
                push(
                    format!("Lite Use · {}", on_off(reader.lite_use)),
                    bool_tone(reader.lite_use, false),
                );
                push(
                    format!(
                        "Detailed craft · {}",
                        on_off(reader.detailed_craft_tracking)
                    ),
                    bool_tone(reader.detailed_craft_tracking, false),
                );
                push(
                    format!("Auto-align · {}", on_off(reader.loot_auto_align)),
                    bool_tone(reader.loot_auto_align, false),
                );
                push(
                    format!(
                        "Cadence · {}",
                        reader
                            .loot_interval
                            .map(|seconds| format!("{seconds:.1} s"))
                            .unwrap_or_else(|| "Unknown".to_owned())
                    ),
                    if reader.loot_interval.is_some() {
                        HomeTone::Normal
                    } else {
                        HomeTone::Warning
                    },
                );
                if reader.lite_use == Some(true) && reader.detailed_craft_tracking == Some(true) {
                    push(
                        "Lite Use pauses capture; saved Detailed craft loads OFF in Python."
                            .to_owned(),
                        HomeTone::Warning,
                    );
                }
            }
        }
        push(
            format!(
                "Last accepted loot · {}",
                match (&self.latest_recorded_at, self.ledger_state.as_str()) {
                    (Some(at), _) => format_recorded(at),
                    (None, "missing") => "Unknown (no ledger)".to_owned(),
                    (None, "partial") => "Unknown (incomplete ledger)".to_owned(),
                    (None, _) => "Not recorded".to_owned(),
                }
            ),
            HomeTone::Muted,
        );
        push(
            format!(
                "Uncertain observations · {}",
                match (self.uncertain_observations, self.ledger_state.as_str()) {
                    (Some(count), _) => format_count(Some(count)),
                    (None, "missing") => "Unknown (no ledger)".to_owned(),
                    (None, "partial") => "Unknown (incomplete ledger)".to_owned(),
                    (None, _) => "Not tracked".to_owned(),
                }
            ),
            HomeTone::Muted,
        );
        push(
            format!(
                "Capture clock · {}",
                match (&self.capture_clock, self.ledger_state.as_str()) {
                    (Some(clock), _) => format!(
                        "{} observed · {} paused",
                        format_duration(clock.observed_seconds),
                        format_duration(clock.paused_seconds)
                    ),
                    (None, "missing") => "Unknown (no ledger)".to_owned(),
                    (None, "partial") => "Unknown (incomplete ledger)".to_owned(),
                    (None, _) => "Not recorded".to_owned(),
                }
            ),
            HomeTone::Muted,
        );
        lines
    }
}

fn on_off(value: Option<bool>) -> &'static str {
    match value {
        Some(true) => "ON",
        Some(false) => "OFF",
        None => "Unknown",
    }
}

fn bool_tone(value: Option<bool>, highlight_enabled: bool) -> HomeTone {
    match value {
        None => HomeTone::Warning,
        Some(enabled) if enabled == highlight_enabled => HomeTone::Good,
        Some(_) => HomeTone::Muted,
    }
}

/// Compact duration for the session table and capture clock.
pub fn format_duration(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return "—".to_owned();
    }
    if seconds < 60.0 {
        format!("{seconds:.0} s")
    } else if seconds < 3_600.0 {
        format!("{:.1} min", seconds / 60.0)
    } else {
        format!("{:.1} h", seconds / 3_600.0)
    }
}

fn parse_totals(value: &Value) -> Result<HomeTotals, String> {
    let object = value
        .as_object()
        .ok_or_else(|| "totals is not an object".to_owned())?;
    let field = |name: &str| -> Result<i64, String> {
        object
            .get(name)
            .and_then(Value::as_i64)
            .filter(|value| *value >= 0)
            .ok_or_else(|| format!("totals.{name} is missing or invalid"))
    };
    Ok(HomeTotals {
        lifetime_units: field("lifetime_units")?,
        today_units: field("today_units")?,
        crafted: field("crafted")?,
        rare: field("rare")?,
        events: field("events")?,
    })
}

fn parse_milestones(value: &Value) -> Result<Vec<HomeMilestone>, String> {
    let rows = value
        .as_array()
        .ok_or_else(|| "milestones is not an array".to_owned())?;
    if rows.len() != 5 {
        return Err("milestones must have five entries".to_owned());
    }
    rows.iter()
        .enumerate()
        .map(|(index, row)| {
            let object = row
                .as_object()
                .ok_or_else(|| format!("milestone {index} is not an object"))?;
            let units = object
                .get("units")
                .and_then(Value::as_i64)
                .filter(|units| *units > 0)
                .ok_or_else(|| format!("milestone {index} units is invalid"))?;
            let unlocked = object
                .get("unlocked")
                .and_then(Value::as_bool)
                .ok_or_else(|| format!("milestone {index} unlocked is invalid"))?;
            Ok(HomeMilestone { units, unlocked })
        })
        .collect()
}

fn parse_sessions(value: &Value) -> Result<Vec<HomeSession>, String> {
    let rows = value
        .as_array()
        .ok_or_else(|| "sessions is not an array".to_owned())?;
    if rows.len() > 5 {
        return Err("sessions has more than five rows".to_owned());
    }
    rows.iter()
        .enumerate()
        .map(|(index, row)| {
            let object = row
                .as_object()
                .ok_or_else(|| format!("session {index} is not an object"))?;
            let id = object
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("session {index} id is missing"))?
                .to_owned();
            let spot = object
                .get("spot")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("session {index} spot is missing"))?
                .to_owned();
            let observed_seconds = object
                .get("observed_seconds")
                .and_then(Value::as_f64)
                .filter(|seconds| seconds.is_finite() && *seconds >= 0.0)
                .ok_or_else(|| format!("session {index} observed_seconds is invalid"))?;
            let units = object
                .get("units")
                .and_then(Value::as_i64)
                .filter(|units| *units >= 0)
                .ok_or_else(|| format!("session {index} units is invalid"))?;
            Ok(HomeSession {
                id,
                spot,
                observed_seconds,
                units,
            })
        })
        .collect()
}

fn parse_capture_clock(value: &Value) -> Result<HomeCaptureClock, String> {
    let object = value
        .as_object()
        .ok_or_else(|| "capture_clock is not an object".to_owned())?;
    let field = |name: &str| -> Result<f64, String> {
        object
            .get(name)
            .and_then(Value::as_f64)
            .filter(|value| value.is_finite() && *value >= 0.0)
            .ok_or_else(|| format!("capture_clock.{name} is invalid"))
    };
    Ok(HomeCaptureClock {
        observed_seconds: field("observed_seconds")?,
        paused_seconds: field("paused_seconds")?,
    })
}

fn parse_reader(value: &Value) -> Result<HomeReaderHealth, String> {
    let object = value
        .as_object()
        .ok_or_else(|| "reader is not an object".to_owned())?;
    let bool_field = |name: &str| optional_bool(object, name);
    let loot_feed = match object.get("loot_feed") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => {
            let trimmed = text.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        }
        Some(_) => None,
    };
    let loot_interval = object
        .get("loot_interval")
        .and_then(Value::as_f64)
        .filter(|seconds| seconds.is_finite() && *seconds >= 0.0);
    Ok(HomeReaderHealth {
        loot_enabled: bool_field("loot_enabled"),
        loot_feed,
        record_loot: bool_field("record_loot"),
        share_crafting_loot: bool_field("share_crafting_loot"),
        craft_tracking: bool_field("craft_tracking"),
        track_rare: bool_field("track_rare"),
        lite_use: bool_field("lite_use"),
        detailed_craft_tracking: bool_field("detailed_craft_tracking"),
        loot_auto_align: bool_field("loot_auto_align"),
        loot_interval,
    })
}

fn optional_bool(object: &Map<String, Value>, name: &str) -> Option<bool> {
    object.get(name).and_then(Value::as_bool)
}

fn required_text(object: &Map<String, Value>, field: &str) -> Result<String, String> {
    optional_text(object, field).ok_or_else(|| format!("{field} is missing"))
}

fn optional_text(object: &Map<String, Value>, field: &str) -> Option<String> {
    object
        .get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn snapshot() -> Value {
        json!({
            "schema": 1,
            "today": "2026-11-01",
            "ledger_state": "ready",
            "ledger_note": null,
            "settings_state": "saved",
            "settings_note": null,
            "totals": {
                "lifetime_units": 107,
                "today_units": 7,
                "crafted": 7,
                "rare": 1,
                "events": 3
            },
            "daily_goal": 500,
            "daily_goal_source": "saved",
            "milestones": [
                {"units": 100, "unlocked": true},
                {"units": 1000, "unlocked": false},
                {"units": 10000, "unlocked": false},
                {"units": 100000, "unlocked": false},
                {"units": 1000000, "unlocked": false}
            ],
            "sessions": [{
                "id": "done",
                "spot": "Crypt",
                "observed_seconds": 30.0,
                "units": 101
            }],
            "sessions_note": null,
            "latest_recorded_at": "2026-11-01T11:00:00+00:00",
            "uncertain_observations": 2,
            "capture_clock": {"observed_seconds": 3600.0, "paused_seconds": 120.0},
            "reader": {
                "loot_enabled": true,
                "loot_feed": "Text feed",
                "record_loot": true,
                "share_crafting_loot": false,
                "craft_tracking": true,
                "track_rare": false,
                "lite_use": false,
                "detailed_craft_tracking": false,
                "loot_auto_align": false,
                "loot_interval": 2.5
            },
            "basis": "Read-only snapshot · accepted loot, saved sessions and reader settings."
        })
    }

    #[test]
    fn parses_totals_goal_milestones_sessions_and_reader_health() {
        let page = HomePage::from_snapshot(&snapshot()).unwrap();
        assert!(page.state.is_ready());
        assert_eq!(page.today.as_deref(), Some("2026-11-01"));
        let totals = page.totals.unwrap();
        assert_eq!(totals.lifetime_units, 107);
        assert_eq!(totals.today_units, 7);
        assert_eq!(totals.crafted, 7);
        assert_eq!(totals.rare, 1);
        assert_eq!(totals.events, 3);
        assert_eq!(page.daily_goal, Some(500));
        assert_eq!(page.goal_percent(), Some(1));
        assert_eq!(page.goal_remaining(), Some(493));
        assert!(!page.goal_complete());
        assert_eq!(page.unlocked_milestones(), 1);
        let sessions = page.sessions.as_ref().unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].id, "done");
        assert_eq!(sessions[0].spot, "Crypt");
        assert_eq!(page.selected_session(Some(0)).unwrap().units, 101);
        assert_eq!(page.selected_session(Some(2)), None);
        let reader = page.reader.as_ref().unwrap();
        assert_eq!(reader.loot_enabled, Some(true));
        assert_eq!(reader.loot_feed.as_deref(), Some("Text feed"));
        assert_eq!(reader.share_crafting_loot, Some(false));
        assert_eq!(reader.loot_interval, Some(2.5));
        assert_eq!(
            page.capture_clock,
            Some(HomeCaptureClock {
                observed_seconds: 3600.0,
                paused_seconds: 120.0
            })
        );
        assert_eq!(page.uncertain_observations, Some(2));
    }

    #[test]
    fn formatting_keeps_missing_values_and_live_health_explicit() {
        let page = HomePage::from_snapshot(&snapshot()).unwrap();
        let lines = page.detail_lines(Some(0));
        let text = lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("DAILY GOAL"));
        assert!(text.contains("493 to go · 7 / 500 units"));
        assert!(text.contains("100 units unlocked"));
        assert!(text.contains("1,000 units — not reached"));
        assert!(text.contains("Id · done"));
        assert!(text.contains("Spot · Crypt"));
        assert!(text.contains("30 observed seconds · Units 101"));
        assert!(text.contains("READER HEALTH · SAVED SETTINGS"));
        assert!(text.contains("Live capture health is not persisted by Python."));
        assert!(text.contains("Tracking · ON"));
        assert!(text.contains("Feed · Text feed"));
        assert!(text.contains("Capture clock · 1.0 h observed · 2.0 min paused"));

        let mut missing = snapshot();
        missing["totals"] = Value::Null;
        missing["milestones"] = Value::Null;
        missing["daily_goal"] = Value::Null;
        missing["daily_goal_source"] = json!("unknown");
        missing["sessions"] = Value::Null;
        missing["sessions_note"] = json!("Insights schema is not present.");
        missing["reader"] = Value::Null;
        missing["settings_state"] = json!("invalid");
        missing["settings_note"] = json!("settings.json could not be read.");
        let page = HomePage::from_snapshot(&missing).unwrap();
        assert_eq!(page.goal_summary(), "Daily goal unknown");
        let text = page
            .detail_lines(None)
            .into_iter()
            .map(|line| line.text)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("Milestones unavailable"));
        assert!(text.contains("Insights schema is not present."));
        assert!(text.contains("settings.json could not be read."));
    }

    #[test]
    fn a_partial_or_malformed_snapshot_is_rejected_not_zero_filled() {
        let mut value = snapshot();
        value.as_object_mut().unwrap().remove("totals");
        value["schema"] = json!(2);
        assert!(HomePage::from_snapshot(&value).is_err());

        let mut value = snapshot();
        value["totals"]["lifetime_units"] = json!(-1);
        assert!(HomePage::from_snapshot(&value).is_err());

        let mut value = snapshot();
        value["sessions"] = Value::Null;
        value["sessions_note"] = Value::Null;
        assert!(
            HomePage::from_snapshot(&value).is_err(),
            "unavailable sessions need an explicit note"
        );

        let mut value = snapshot();
        value["sessions"] = json!([]);
        let page = HomePage::from_snapshot(&value).unwrap();
        assert_eq!(page.sessions.as_ref().unwrap().len(), 0);
        assert!(
            page.detail_lines(None)
                .iter()
                .any(|line| line.text == "No recent grind or treasure sessions.")
        );
    }

    #[test]
    fn goal_progress_reaches_completion_and_absent_totals_stay_unknown() {
        let mut value = snapshot();
        value["totals"]["today_units"] = json!(650);
        let page = HomePage::from_snapshot(&value).unwrap();
        assert_eq!(page.goal_percent(), Some(100));
        assert_eq!(page.goal_remaining(), Some(0));
        assert!(page.goal_complete());
        assert_eq!(page.goal_summary(), "Goal complete · 650 / 500 units");

        let mut value = snapshot();
        value["totals"] = Value::Null;
        let page = HomePage::from_snapshot(&value).unwrap();
        assert_eq!(page.goal_percent(), None);
        assert_eq!(page.goal_remaining(), None);
        assert_eq!(page.goal_summary(), "500 goal · today's units unknown");
    }

    #[test]
    fn a_partial_ledger_marks_activity_unknown_and_flags_lite_detailed_conflict() {
        let mut value = snapshot();
        value["ledger_state"] = json!("partial");
        value["ledger_note"] = json!("The ledger has no complete accepted loot table.");
        value["latest_recorded_at"] = Value::Null;
        value["uncertain_observations"] = Value::Null;
        value["capture_clock"] = Value::Null;
        value["reader"]["lite_use"] = json!(true);
        value["reader"]["detailed_craft_tracking"] = json!(true);
        let page = HomePage::from_snapshot(&value).unwrap();
        let lines = page.detail_lines(None);
        let text = lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("The ledger has no complete accepted loot table."));
        assert!(text.contains("Last accepted loot · Unknown (incomplete ledger)"));
        assert!(text.contains("Uncertain observations · Unknown (incomplete ledger)"));
        assert!(text.contains("Capture clock · Unknown (incomplete ledger)"));
        assert!(!text.contains("Last accepted loot · Not recorded"));
        assert!(
            text.contains("Lite Use pauses capture; saved Detailed craft loads OFF in Python.")
        );
        assert!(
            lines.iter().any(|line| line.tone == HomeTone::Warning
                && line.text.contains("Lite Use pauses capture"))
        );
    }

    #[test]
    fn duration_formatting_is_compact_and_unknown_safe() {
        assert_eq!(format_duration(30.0), "30 s");
        assert_eq!(format_duration(90.0), "1.5 min");
        assert_eq!(format_duration(3_600.0), "1.0 h");
        assert_eq!(format_duration(-1.0), "—");
        assert_eq!(format_duration(f64::NAN), "—");
        assert_eq!(format_count(None), "—");
    }
}
