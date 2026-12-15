//! Read-only Workerman page model.
//!
//! The source supplies typed rows built from the cached public reference and
//! the imported CP plan. This module only formats those values; it never reads
//! a profile, fetches the network or writes a file.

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
    /// Build a row from the cached job and its compact modeled summary. The
    /// native planner uses this to avoid an intermediate JSON row and parse
    /// for every job in the reference.
    pub fn from_model(job: &Value, model: Option<&Value>, error: Option<String>) -> Self {
        let job = job.as_object();
        let model = model.and_then(Value::as_object);
        let outputs = model
            .and_then(|model| model.get("outputs"))
            .and_then(Value::as_array)
            .map(|rows| {
                rows.iter()
                    .filter_map(|row| {
                        let row = row.as_object()?;
                        Some(WorkermanOutput {
                            name: text(row.get("name"))
                                .unwrap_or_else(|| "Unknown output".to_owned()),
                            per_day: number(row.get("perDay")),
                            gross: number(row.get("gross")),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let field = |key: &str| model.and_then(|model| model.get(key));
        Self {
            id: text(job.and_then(|job| job.get("id"))).unwrap_or_default(),
            name: text(job.and_then(|job| job.get("name")))
                .unwrap_or_else(|| "Unknown job".to_owned()),
            town: text(job.and_then(|job| job.get("town"))).unwrap_or_default(),
            connection_cp: integer(job.and_then(|job| job.get("connectionCp"))),
            distance: number(job.and_then(|job| job.get("distance"))),
            workload: number(job.and_then(|job| job.get("workload"))),
            outputs,
            cycle_minutes: number(field("cycleMinutes")),
            cycles_per_day: number(field("cyclesPerDay")),
            gross_per_day: number(field("grossPerDay")),
            net_per_day: number(field("netPerDay")),
            effective_per_day: number(field("effectivePerDay")),
            required_cp: integer(field("requiredCp")),
            minimum_target: integer(field("minimumTarget")),
            eligible: field("eligible").and_then(Value::as_bool).unwrap_or(false),
            investment: number(field("investment")),
            break_even_days: number(field("breakEvenDays")),
            status: text(field("status")).unwrap_or_default(),
            error: error
                .map(|error| error.trim().to_owned())
                .filter(|error| !error.is_empty()),
        }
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

    /// Build a ready page from typed rows. The first row supplies the summary
    /// cards without a JSON round-trip. A missing numeric field stays `None`;
    /// it is never filled with a default or rounded into a plausible value.
    pub fn from_rows(
        rows: Vec<WorkermanRow>,
        cp: Option<i64>,
        target: Option<i64>,
        revision: String,
        fetched_at: Option<f64>,
        basis: String,
        note: Option<String>,
    ) -> Self {
        let first = rows.first();
        Self {
            state: PageState::Ready,
            payback: first.and_then(|row| row.break_even_days),
            daily: first.and_then(|row| row.effective_per_day),
            investment: first.and_then(|row| row.investment),
            eligible: first.is_some_and(|row| row.eligible),
            status: first
                .map(|row| row.status.clone())
                .unwrap_or_else(|| "No supported jobs in the cached reference.".to_owned()),
            rows,
            cp,
            target,
            revision,
            fetched_at,
            basis,
            note,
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

    fn job() -> Value {
        json!({
            "id": "1", "name": "Wheat · Wheat", "town": "Velia",
            "connectionCp": 2, "distance": 180.0, "workload": 200.0
        })
    }

    fn model() -> Value {
        json!({
            "outputs": [{"name": "Wheat", "perDay": 144.0, "gross": 1_440_000.0}],
            "cycleMinutes": 10.0, "cyclesPerDay": 144.0,
            "grossPerDay": 1_440_000.0, "netPerDay": 1_216_800.0,
            "effectivePerDay": 1_216_800.0, "requiredCp": 2, "minimumTarget": 492,
            "eligible": true, "investment": 8_000_000.0, "breakEvenDays": 12.5,
            "status": "Modeled extra income, not recorded loot or guaranteed sales."
        })
    }

    fn page() -> WorkermanPage {
        let row = WorkermanRow::from_model(&job(), Some(&model()), None);
        WorkermanPage::from_rows(
            vec![row],
            Some(490),
            Some(500),
            "0123456789abcdef0123456789abcdef01234567".to_owned(),
            Some(1_700_000_000.0),
            "Cached Workerman reference".to_owned(),
            None,
        )
    }

    #[test]
    fn builds_known_values_and_outputs() {
        let page = page();
        assert!(page.state.is_ready());
        assert_eq!(page.cp, Some(490));
        assert_eq!(page.target, Some(500));
        assert_eq!(page.payback, Some(12.5));
        assert_eq!(page.daily, Some(1_216_800.0));
        assert_eq!(page.rows.len(), 1);
        let row = &page.rows[0];
        assert_eq!(row.name, "Wheat · Wheat");
        assert_eq!(row.connection_cp, Some(2));
        assert_eq!(row.cycle_minutes, Some(10.0));
        assert_eq!(row.effective_per_day, Some(1_216_800.0));
        assert_eq!(row.outputs[0].name, "Wheat");
        assert_eq!(row.outputs[0].per_day, Some(144.0));
        assert_eq!(row.outputs[0].gross, Some(1_440_000.0));
        assert_eq!(page.priced_count(), 1);
    }

    #[test]
    fn missing_values_stay_unknown_not_zero() {
        let row = WorkermanRow::from_model(&json!({"id": "1", "name": "Wheat"}), None, None);
        let page = WorkermanPage::from_rows(
            vec![row],
            None,
            None,
            String::new(),
            None,
            String::new(),
            None,
        );
        let row = &page.rows[0];
        assert_eq!(row.connection_cp, None);
        assert_eq!(row.effective_per_day, None);
        assert_eq!(row.break_even_days, None);
        assert_eq!(row.outputs.len(), 0);
        assert_eq!(page.cp, None);
        assert_eq!(page.payback, None);
        assert_eq!(page.priced_count(), 0);
    }

    #[test]
    fn model_errors_leave_summary_unknown() {
        let row =
            WorkermanRow::from_model(&job(), None, Some("  invalid giant yield  ".to_owned()));
        assert_eq!(row.error.as_deref(), Some("invalid giant yield"));
        let page = WorkermanPage::from_rows(
            vec![row],
            None,
            None,
            String::new(),
            None,
            String::new(),
            None,
        );
        assert_eq!(page.cp, None);
        assert_eq!(page.target, None);
        assert_eq!(page.payback, None);
        assert_eq!(page.daily, None);
        assert_eq!(page.investment, None);
        assert!(!page.eligible);
        assert_eq!(page.rows[0].effective_per_day, None);
    }

    #[test]
    fn unavailable_state_keeps_the_message() {
        let page = WorkermanPage::unavailable("Workerman reference has not been cached");
        assert_eq!(
            page.state,
            PageState::Unavailable("Workerman reference has not been cached".to_owned())
        );
        assert!(page.rows.is_empty());
    }

    #[test]
    fn default_page_is_loading() {
        assert_eq!(WorkermanPage::default().state, PageState::Loading);
    }
}
