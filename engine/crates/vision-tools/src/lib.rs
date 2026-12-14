//! Visible cooking/alchemy tool durability, without capture or OCR.
//!
//! The production reader is deliberately conservative: a line must contain a
//! recognised tool label and a complete `current / maximum` counter, and two
//! independently captured frames must agree before a reading exists. A missed,
//! damaged or ambiguous frame returns no reading, so callers cannot turn it
//! into a durability update.

mod parse;
mod segments;
mod tracker;

pub use parse::{FrameObservation, ToolCandidate, ToolFamily, parse_counters};
pub use segments::{SegmentSet, segment_band};
pub use tracker::{ScanDecision, ToolTracker, VerifiedReading};
