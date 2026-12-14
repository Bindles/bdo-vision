//! The two-frame durability gate.
//!
//! A single OCR read is not a tool update. The tracker requires two independent
//! frames captured about 1.5 seconds apart, with one agreed tool family and
//! capacity, and a plausible non-increasing durability. An established tool can
//! then publish later agreed readings; a different tool or refill must show
//! fresh use before it replaces the session. Any miss returns [`ScanDecision::Unknown`]
//! and leaves the last verified value untouched.

use crate::parse::{FrameObservation, ToolCandidate};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// The comparison window the production reader uses. Two frames outside it are
/// not independent evidence of one craft step.
pub const CONFIRM_MIN_SECONDS: f64 = 1.25;
pub const CONFIRM_MAX_SECONDS: f64 = 3.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedReading {
    pub candidate: ToolCandidate,
    pub session_id: String,
    /// At least one use occurred between the two frames.
    pub use_confirmed: bool,
    /// This is a different tool or capacity from the previous session.
    pub new_session: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScanDecision {
    Verified(VerifiedReading),
    Unknown { stage: &'static str, detail: String },
}

impl ScanDecision {
    pub fn unknown(stage: &'static str, detail: impl Into<String>) -> Self {
        Self::Unknown {
            stage,
            detail: detail.into(),
        }
    }
}

#[derive(Debug, Clone)]
struct Accepted {
    candidate: ToolCandidate,
    session_id: String,
    confirmed_use: bool,
}

#[derive(Debug, Default)]
pub struct ToolTracker {
    accepted: Option<Accepted>,
    sequence: u64,
}

impl ToolTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn last_verified(&self) -> Option<&ToolCandidate> {
        self.accepted.as_ref().map(|accepted| &accepted.candidate)
    }

    pub fn last_session(&self) -> Option<&str> {
        self.accepted
            .as_ref()
            .map(|accepted| accepted.session_id.as_str())
    }

    /// Decide whether a two-frame scan may publish.
    ///
    /// `scoped` is true only when the user configured a capture region around
    /// the intended label. Without that scope, an unchanged counter does not
    /// identify which of several visible tools is active, so it is reported as
    /// `found` rather than published.
    pub fn evaluate(
        &mut self,
        before: &FrameObservation,
        after: &FrameObservation,
        elapsed_seconds: f64,
        scoped: bool,
    ) -> ScanDecision {
        if before.truncated || after.truncated {
            return ScanDecision::unknown(
                "unreadable",
                "The scan reached its safety limit; no durability was accepted.",
            );
        }
        if before.unreadable_labels > 0 || after.unreadable_labels > 0 {
            return ScanDecision::unknown(
                "unreadable",
                "A visible tool label could not be read completely; no durability was accepted.",
            );
        }

        let before_candidates = distinct(&before.candidates);
        let after_candidates = distinct(&after.candidates);
        let Some(current) = after_candidates.first().cloned() else {
            return if after.labelled_lines > 0 {
                ScanDecision::unknown(
                    "unreadable",
                    "Tool labels were visible, but no complete durability counter was found.",
                )
            } else {
                ScanDecision::unknown(
                    "absent",
                    "No tool labels were detected in this scan. Show the cooking or alchemy labels in BDO.",
                )
            };
        };
        if after_candidates.len() > 1 {
            return ScanDecision::unknown(
                "ambiguous",
                "Several readable tool counters are visible; the active tool is uncertain.",
            );
        }
        if before_candidates.len() > 1 {
            return ScanDecision::unknown(
                "ambiguous",
                "Several readable tool counters were visible in the first frame; retrying.",
            );
        }
        let Some(previous_frame) = before_candidates.first() else {
            return ScanDecision::unknown(
                "confirming",
                "The first frame did not verify the same tool; waiting for a clean pair.",
            );
        };
        if previous_frame.family != current.family
            || previous_frame.label != current.label
            || previous_frame.maximum != current.maximum
        {
            return ScanDecision::unknown(
                "unreadable",
                "The tool title, family or capacity changed between frames; no durability was accepted.",
            );
        }
        if !(CONFIRM_MIN_SECONDS..=CONFIRM_MAX_SECONDS).contains(&elapsed_seconds) {
            return ScanDecision::unknown(
                "confirming",
                "The two reads were not inside the 1.5-second confirmation window; retrying.",
            );
        }

        let decrease = previous_frame.current - current.current;
        if decrease < 0 {
            // A refill or a different tool is not negative consumption. Drop
            // the old session so the next decrease starts a fresh one.
            self.accepted = None;
            return ScanDecision::unknown(
                "confirming",
                "Durability increased; waiting for fresh verified use before replacing the reading.",
            );
        }
        let plausible = elapsed_seconds * 20.0 + 4.0;
        if decrease as f64 > plausible {
            return ScanDecision::unknown(
                "unreadable",
                "Durability changed too far between frames; no reading was accepted.",
            );
        }

        let same_tool = self.accepted.as_ref().is_some_and(|accepted| {
            accepted.candidate.family == current.family
                && accepted.candidate.label == current.label
                && accepted.candidate.maximum == current.maximum
        });
        let use_confirmed = decrease > 0;
        if !same_tool && decrease == 0 && !scoped {
            return ScanDecision::unknown(
                "found",
                "A tool counter was verified, but no durability use identifies the active tool yet.",
            );
        }
        if self.accepted.is_some() && !same_tool && !use_confirmed {
            return ScanDecision::unknown(
                "found",
                format!(
                    "A different tool is visible ({}); waiting for verified use before switching.",
                    current.family.label()
                ),
            );
        }

        let new_session = !same_tool;
        let session_id = if let Some(accepted) = &self.accepted
            && same_tool
        {
            accepted.session_id.clone()
        } else {
            self.sequence += 1;
            new_session_id(self.sequence)
        };
        let confirmed_use = if same_tool {
            self.accepted
                .as_ref()
                .is_some_and(|accepted| accepted.confirmed_use)
                || use_confirmed
        } else {
            use_confirmed
        };
        self.accepted = Some(Accepted {
            candidate: current.clone(),
            session_id: session_id.clone(),
            confirmed_use,
        });
        ScanDecision::Verified(VerifiedReading {
            candidate: current,
            session_id,
            use_confirmed,
            new_session,
        })
    }
}

fn distinct(candidates: &[ToolCandidate]) -> Vec<ToolCandidate> {
    let mut distinct: Vec<ToolCandidate> = Vec::new();
    for candidate in candidates {
        if !distinct.iter().any(|seen| {
            seen.family == candidate.family
                && seen.label == candidate.label
                && seen.current == candidate.current
                && seen.maximum == candidate.maximum
        }) {
            distinct.push(candidate.clone());
        }
    }
    distinct
}

fn new_session_id(sequence: u64) -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    format!("tool-{}-{nanos:x}-{sequence}-{count}", std::process::id())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::ToolFamily;

    fn candidate(family: ToolFamily, current: i64, maximum: i64) -> ToolCandidate {
        ToolCandidate {
            family,
            label: String::new(),
            current,
            maximum,
            evidence: String::new(),
        }
    }

    fn frame(family: ToolFamily, current: i64, maximum: i64) -> FrameObservation {
        FrameObservation {
            candidates: vec![candidate(family, current, maximum)],
            labelled_lines: 1,
            unreadable_labels: 0,
            truncated: false,
        }
    }

    fn verified(decision: ScanDecision) -> VerifiedReading {
        match decision {
            ScanDecision::Verified(reading) => reading,
            ScanDecision::Unknown { stage, detail } => {
                panic!("expected verified reading, got {stage}: {detail}")
            }
        }
    }

    fn unknown_stage(decision: ScanDecision) -> &'static str {
        match decision {
            ScanDecision::Unknown { stage, .. } => stage,
            ScanDecision::Verified(reading) => {
                panic!("expected unknown, got {:?}", reading.candidate)
            }
        }
    }

    #[test]
    fn two_frames_with_one_use_publish_the_new_value() {
        let mut tracker = ToolTracker::new();
        let reading = verified(tracker.evaluate(
            &frame(ToolFamily::Alchemy, 2_500, 3_000),
            &frame(ToolFamily::Alchemy, 2_499, 3_000),
            1.5,
            false,
        ));
        assert!(reading.use_confirmed);
        assert!(reading.new_session);
        assert_eq!(reading.candidate.current, 2_499);
        assert!(!reading.session_id.is_empty());
        assert_eq!(tracker.last_verified().unwrap().current, 2_499);
    }

    #[test]
    fn an_unchanged_full_scene_counter_does_not_pick_a_tool() {
        let mut tracker = ToolTracker::new();
        let decision = tracker.evaluate(
            &frame(ToolFamily::Alchemy, 2_500, 3_000),
            &frame(ToolFamily::Alchemy, 2_500, 3_000),
            1.5,
            false,
        );
        assert_eq!(unknown_stage(decision), "found");
        assert!(tracker.last_verified().is_none());
    }

    #[test]
    fn an_explicit_region_may_publish_a_static_reading() {
        let mut tracker = ToolTracker::new();
        let reading = verified(tracker.evaluate(
            &frame(ToolFamily::Cooking, 95, 3_000),
            &frame(ToolFamily::Cooking, 95, 3_000),
            1.5,
            true,
        ));
        assert!(!reading.use_confirmed);
        assert!(reading.new_session);
        assert_eq!(reading.candidate.current, 95);
    }

    #[test]
    fn an_established_tool_can_refresh_without_another_use() {
        let mut tracker = ToolTracker::new();
        let first = verified(tracker.evaluate(
            &frame(ToolFamily::Alchemy, 2_500, 3_000),
            &frame(ToolFamily::Alchemy, 2_500, 3_000),
            1.5,
            true,
        ));
        let second = verified(tracker.evaluate(
            &frame(ToolFamily::Alchemy, 2_500, 3_000),
            &frame(ToolFamily::Alchemy, 2_500, 3_000),
            1.5,
            false,
        ));
        assert_eq!(first.session_id, second.session_id);
        assert!(!second.new_session);
        assert!(!second.use_confirmed);
    }

    #[test]
    fn a_missed_frame_keeps_the_last_value_and_reports_unknown() {
        let mut tracker = ToolTracker::new();
        let first = verified(tracker.evaluate(
            &frame(ToolFamily::Alchemy, 2_500, 3_000),
            &frame(ToolFamily::Alchemy, 2_499, 3_000),
            1.5,
            false,
        ));
        let missed = tracker.evaluate(
            &FrameObservation::default(),
            &FrameObservation::default(),
            1.5,
            false,
        );
        assert_eq!(unknown_stage(missed), "absent");
        assert_eq!(tracker.last_verified().unwrap().current, 2_499);
        assert_eq!(tracker.last_session(), Some(first.session_id.as_str()));
    }

    #[test]
    fn several_visible_tools_are_ambiguous() {
        let mut before = frame(ToolFamily::Alchemy, 2_500, 3_000);
        let mut after = frame(ToolFamily::Alchemy, 2_499, 3_000);
        before
            .candidates
            .push(candidate(ToolFamily::Cooking, 95, 3_000));
        after
            .candidates
            .push(candidate(ToolFamily::Cooking, 94, 3_000));
        let mut tracker = ToolTracker::new();
        assert_eq!(
            unknown_stage(tracker.evaluate(&before, &after, 1.5, false)),
            "ambiguous"
        );
    }

    #[test]
    fn an_unreadable_label_blocks_a_neighboring_valid_one() {
        let mut after = frame(ToolFamily::Alchemy, 2_499, 3_000);
        after.labelled_lines = 2;
        after.unreadable_labels = 1;
        let mut tracker = ToolTracker::new();
        assert_eq!(
            unknown_stage(tracker.evaluate(
                &frame(ToolFamily::Alchemy, 2_500, 3_000),
                &after,
                1.5,
                false
            )),
            "unreadable"
        );
    }

    #[test]
    fn two_frames_with_different_titles_are_unknown() {
        let mut before = frame(ToolFamily::Alchemy, 2_500, 3_000);
        let mut after = frame(ToolFamily::Alchemy, 2_499, 3_000);
        before.candidates[0].label = "morninglightalchemytool".to_owned();
        after.candidates[0].label = "traditionalalchemytool".to_owned();
        let mut tracker = ToolTracker::new();
        assert_eq!(
            unknown_stage(tracker.evaluate(&before, &after, 1.5, false)),
            "unreadable"
        );
        assert!(tracker.last_verified().is_none());
    }

    #[test]
    fn a_different_title_with_the_same_capacity_is_a_new_session() {
        let mut first_before = frame(ToolFamily::Alchemy, 2_500, 3_000);
        let mut first_after = frame(ToolFamily::Alchemy, 2_499, 3_000);
        first_before.candidates[0].label = "morninglightalchemytool".to_owned();
        first_after.candidates[0].label = "morninglightalchemytool".to_owned();
        let mut tracker = ToolTracker::new();
        let first = verified(tracker.evaluate(&first_before, &first_after, 1.5, false));

        let mut second_before = frame(ToolFamily::Alchemy, 2_499, 3_000);
        let mut second_after = frame(ToolFamily::Alchemy, 2_498, 3_000);
        second_before.candidates[0].label = "traditionalalchemytool".to_owned();
        second_after.candidates[0].label = "traditionalalchemytool".to_owned();
        let second = verified(tracker.evaluate(&second_before, &second_after, 1.5, false));
        assert!(second.new_session);
        assert_ne!(first.session_id, second.session_id);
        assert_eq!(second.candidate.label, "traditionalalchemytool");
    }

    #[test]
    fn a_capacity_change_does_not_carry_the_session() {
        let mut tracker = ToolTracker::new();
        let first = verified(tracker.evaluate(
            &frame(ToolFamily::Cooking, 95, 3_000),
            &frame(ToolFamily::Cooking, 94, 3_000),
            1.5,
            false,
        ));
        let next = verified(tracker.evaluate(
            &frame(ToolFamily::Cooking, 1_000, 5_000),
            &frame(ToolFamily::Cooking, 999, 5_000),
            1.5,
            false,
        ));
        assert_ne!(first.session_id, next.session_id);
        assert!(next.new_session);
    }

    #[test]
    fn an_increase_requires_fresh_use_before_replacing_the_session() {
        let mut tracker = ToolTracker::new();
        let first = verified(tracker.evaluate(
            &frame(ToolFamily::Alchemy, 2_500, 3_000),
            &frame(ToolFamily::Alchemy, 2_499, 3_000),
            1.5,
            false,
        ));
        let increased = tracker.evaluate(
            &frame(ToolFamily::Alchemy, 2_499, 3_000),
            &frame(ToolFamily::Alchemy, 3_000, 3_000),
            1.5,
            false,
        );
        assert_eq!(unknown_stage(increased), "confirming");
        let fresh = verified(tracker.evaluate(
            &frame(ToolFamily::Alchemy, 3_000, 3_000),
            &frame(ToolFamily::Alchemy, 2_999, 3_000),
            1.5,
            false,
        ));
        assert_ne!(first.session_id, fresh.session_id);
        assert!(fresh.use_confirmed);
    }

    #[test]
    fn a_damaged_or_implausible_jump_is_unknown() {
        let mut tracker = ToolTracker::new();
        assert_eq!(
            unknown_stage(tracker.evaluate(
                &frame(ToolFamily::Alchemy, 2_500, 3_000),
                &frame(ToolFamily::Alchemy, 2_000, 3_000),
                1.5,
                false
            )),
            "unreadable"
        );
    }

    #[test]
    fn a_slow_pair_outside_the_window_is_unknown() {
        let mut tracker = ToolTracker::new();
        assert_eq!(
            unknown_stage(tracker.evaluate(
                &frame(ToolFamily::Alchemy, 2_500, 3_000),
                &frame(ToolFamily::Alchemy, 2_499, 3_000),
                5.0,
                false
            )),
            "confirming"
        );
    }

    #[test]
    fn truncation_is_not_evidence() {
        let mut after = frame(ToolFamily::Alchemy, 2_499, 3_000);
        after.truncated = true;
        let mut tracker = ToolTracker::new();
        assert_eq!(
            unknown_stage(tracker.evaluate(
                &frame(ToolFamily::Alchemy, 2_500, 3_000),
                &after,
                1.5,
                false
            )),
            "unreadable"
        );
    }

    #[test]
    fn a_zero_durability_tool_is_a_real_reading() {
        let mut tracker = ToolTracker::new();
        let reading = verified(tracker.evaluate(
            &frame(ToolFamily::Cooking, 1, 3_000),
            &frame(ToolFamily::Cooking, 0, 3_000),
            1.5,
            false,
        ));
        assert_eq!(reading.candidate.current, 0);
    }
}
