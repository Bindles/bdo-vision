//! Read-only Workerman page model.
//!
//! The source supplies a bounded snapshot built from the cached public
//! reference and the imported CP plan. This module only parses and formats that
//! snapshot; it never reads a profile, fetches the network or writes a file.

use crate::planner::PageState;
use serde_json::Value;

/// One modeled output of a worker job. A missing price leaves `gross` unknown;
/// it never becomes zero.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkermanOutput {
    pub name: String,
    pub per_day: Option<f64>,
    pub gross: Option<f64>,
}

/// One cached Workerman job and its modeled values. Every numeric field is
/// optional so a missing or invalid value stays visibly unknown.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkermanRow {
    pub id: String,
    pub name: String,
    pub town: String,
    pub connection_cp: Option<i64>,
    pub distance: Option<f64>,
    pub workload: Option<f64>,
    pub outputs: Vec<WorkermanOutput>,
    pub cycle_minutes: Option<f64>,
    pub cycles_per_day: Option<f64>,
    pub gross_per_day: Option<f64>,
    pub net_per_day: Option<f64>,
    pub effective_per_day: Option<f64>,
    pub required_cp: Option<i64>,
    pub minimum_target: Option<i64>,
    pub eligible: bool,
    pub investment: Option<f64>,
    pub break_even_days: Option<f64>,
    pub status: String,
    pub error: Option<String>,
}

impl WorkermanRow {
    fn from_value(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let outputs = object
            .get("outputs")
            .and_then(Value::as_array)
            .map(|rows| {
                rows.iter()
                    .filter_map(|row| {
                        let row = row.as_object()?;
                        Some(WorkermanOutput {
                            name: text(row.get("name"))
                                .unwrap_or_else(|| "Unknown output".to_owned()),
                            per_day: number(row.get("per_day")),
                            gross: number(row.get("gross")),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Some(Self {
            id: text(object.get("id")).unwrap_or_default(),
            name: text(object.get("name")).unwrap_or_else(|| "Unknown job".to_owned()),
            town: text(object.get("town")).unwrap_or_default(),
            connection_cp: integer(object.get("connection_cp")),
            distance: number(object.get("distance")),
            workload: number(object.get("workload")),
            outputs,
            cycle_minutes: number(object.get("cycle_minutes")),
            cycles_per_day: number(object.get("cycles_per_day")),
            gross_per_day: number(object.get("gross_per_day")),
            net_per_day: number(object.get("net_per_day")),
            effective_per_day: number(object.get("effective_per_day")),
            required_cp: integer(object.get("required_cp")),
            minimum_target: integer(object.get("minimum_target")),
            eligible: object
                .get("eligible")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            investment: number(object.get("investment")),
            break_even_days: number(object.get("break_even_days")),
            status: text(object.get("status")).unwrap_or_default(),
            error: text(object.get("error")),
        })
    }
}

/// The read-only Workerman page. The host owns selection; this page owns the
/// cached rows and the summary values supplied by the source.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkermanPage {
    pub state: PageState,
    pub rows: Vec<WorkermanRow>,
    pub cp: Option<i64>,
    pub target: Option<i64>,
    pub payback: Option<f64>,
    pub daily: Option<f64>,
    pub investment: Option<f64>,
    pub eligible: bool,
    pub status: String,
    pub revision: String,
    pub fetched_at: Option<f64>,
    pub basis: String,
    pub note: Option<String>,
}

impl Default for WorkermanPage {
    fn default() -> Self {
        Self {
            state: PageState::Loading,
            rows: Vec::new(),
            cp: None,
            target: None,
            payback: None,
            daily: None,
            investment: None,
            eligible: false,
            status: String::new(),
            revision: String::new(),
            fetched_at: None,
            basis: String::new(),
            note: None,
        }
    }
}

impl WorkermanPage {
    pub fn unavailable(message: impl Into<String>) -> Self {
        Self {
            state: PageState::Unavailable(message.into()),
            ..Self::default()
        }
    }

    /// Parse the source snapshot. A missing numeric field stays `None`; it is
    /// never filled with a default or rounded into a plausible value.
    pub fn from_snapshot(snapshot: &Value) -> Self {
        let state = match snapshot.get("state").and_then(Value::as_str) {
            Some("unavailable") => PageState::Unavailable(
                text(snapshot.get("message"))
                    .unwrap_or_else(|| "Workerman cache unavailable".to_owned()),
            ),
            _ => PageState::Ready,
        };
        let rows = snapshot
            .get("rows")
            .and_then(Value::as_array)
            .map(|rows| rows.iter().filter_map(WorkermanRow::from_value).collect())
            .unwrap_or_default();
        Self {
            state,
            rows,
            cp: integer(snapshot.get("cp")),
            target: integer(snapshot.get("target")),
            payback: number(snapshot.get("payback")),
            daily: number(snapshot.get("daily")),
            investment: number(snapshot.get("investment")),
            eligible: snapshot
                .get("eligible")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            status: text(snapshot.get("status")).unwrap_or_default(),
            revision: text(snapshot.get("revision")).unwrap_or_default(),
            fetched_at: number(snapshot.get("fetched_at")),
            basis: text(snapshot.get("basis")).unwrap_or_default(),
            note: text(snapshot.get("note")),
        }
    }

    pub fn selected_row(&self, index: Option<usize>) -> Option<&WorkermanRow> {
        index
            .and_then(|index| self.rows.get(index))
            .or_else(|| self.rows.first())
    }

    pub fn priced_count(&self) -> usize {
        self.rows
            .iter()
            .filter(|row| row.gross_per_day.is_some())
            .count()
    }
}

fn text(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

fn number(value: Option<&Value>) -> Option<f64> {
    value
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
}

fn integer(value: Option<&Value>) -> Option<i64> {
    value.and_then(Value::as_i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn snapshot() -> Value {
        json!({
            "state": "ready",
            "cp": 490,
            "target": 500,
            "payback": 12.5,
            "daily": 1_250_000.0,
            "investment": 8_000_000.0,
            "eligible": true,
            "status": "Modeled extra income, not recorded loot or guaranteed sales.",
            "revision": "0123456789abcdef0123456789abcdef01234567",
            "fetched_at": 1_700_000_000.0,
            "basis": "Cached Workerman reference",
            "rows": [{
                "id": "1",
                "name": "Wheat · Wheat",
                "town": "Velia",
                "connection_cp": 2,
                "distance": 180.0,
                "workload": 200.0,
                "outputs": [{"name": "Wheat", "per_day": 144.0, "gross": 1_440_000.0}],
                "cycle_minutes": 10.0,
                "cycles_per_day": 144.0,
                "gross_per_day": 1_440_000.0,
                "net_per_day": 1_216_800.0,
                "effective_per_day": 1_216_800.0,
                "required_cp": 2,
                "minimum_target": 492,
                "eligible": true,
                "investment": 8_000_000.0,
                "break_even_days": 12.5,
                "status": "Modeled extra income, not recorded loot or guaranteed sales."
            }]
        })
    }

    #[test]
    fn parses_known_values_and_outputs() {
        let page = WorkermanPage::from_snapshot(&snapshot());
        assert!(page.state.is_ready());
        assert_eq!(page.cp, Some(490));
        assert_eq!(page.target, Some(500));
        assert_eq!(page.rows.len(), 1);
        let row = &page.rows[0];
        assert_eq!(row.name, "Wheat · Wheat");
        assert_eq!(row.connection_cp, Some(2));
        assert_eq!(row.effective_per_day, Some(1_216_800.0));
        assert_eq!(row.outputs[0].name, "Wheat");
        assert_eq!(row.outputs[0].gross, Some(1_440_000.0));
        assert_eq!(page.priced_count(), 1);
    }

    #[test]
    fn missing_values_stay_unknown_not_zero() {
        let page = WorkermanPage::from_snapshot(&json!({
            "state": "ready",
            "rows": [{"id": "1", "name": "Wheat"}]
        }));
        let row = &page.rows[0];
        assert_eq!(row.connection_cp, None);
        assert_eq!(row.effective_per_day, None);
        assert_eq!(row.break_even_days, None);
        assert_eq!(page.cp, None);
        assert_eq!(page.payback, None);
        assert_eq!(page.priced_count(), 0);
    }

    #[test]
    fn unavailable_state_keeps_the_message() {
        let page = WorkermanPage::from_snapshot(&json!({
            "state": "unavailable",
            "message": "Workerman reference has not been cached"
        }));
        assert_eq!(
            page.state,
            PageState::Unavailable("Workerman reference has not been cached".to_owned())
        );
    }

    #[test]
    fn default_page_is_loading() {
        assert_eq!(WorkermanPage::default().state, PageState::Loading);
    }
}
