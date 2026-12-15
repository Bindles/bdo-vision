//! Small, strict argument reader. Unknown flags are rejected by each command,
//! never silently ignored.

use anyhow::{Context, Result, bail};

/// Every flag the CLI accepts without a value. One table, so adding a boolean
/// option cannot silently weaken `reject_unknown`.
const BOOLEAN_FLAGS: &[&str] = &[
    "--help",
    "-h",
    "--verbose",
    "--dry-run",
    "--json",
    "--check",
    "--background",
    "--gate",
    "--empty",
    "--clear",
    "--list",
    "--allow-nonempty",
    "--uncapped",
    "--no-arena",
    "--text",
    "--tier2",
    "--no-tier2",
    "--loot-reader",
    "--low-memory",
    "--tool-reader",
    "--tool-background",
    "--no-tool-reader",
    "--no-open",
    "--no-tray",
    "--no-hud",
    "--open-settings",
];

/// The option set a command family accepts. The dispatch arms name a family;
/// the lists live only in this table, so a flag cannot be accepted in one arm
/// and rejected in another by accident.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Doctor,
    Capture,
    Record,
    Replay,
    Bench,
    Label,
    Bridge,
    App,
    Desktop,
    Planner,
    ImportState,
    ToolReader,
    Backup,
    Export,
    Selftest,
}

/// `--help` and `-h` are handled before dispatch, but every command family
/// lists them so the table matches what the parser accepts.
const HELP: &[&str] = &["--help", "-h"];

/// The live tool-reader block shared by `bridge`, `app` and `desktop`.
const TOOL_READER: &[&str] = &[
    "--tool-reader",
    "--tool-region",
    "--tool-interval-ms",
    "--tool-confirm-ms",
    "--tool-background",
    "--low-memory",
    "--models",
    "--model",
    "--dict",
    "--runtime",
];

const BRIDGE_COMMON: &[&str] = &[
    "--planner",
    "--profile",
    "--current",
    "--maximum",
    "--seconds",
    "--port",
];

const APP_COMMON: &[&str] = &["--no-tool-reader", "--no-open"];

const DESKTOP_ONLY: &[&str] = &[
    "--settings",
    "--no-tray",
    "--no-hud",
    "--open-settings",
    "--run-for-ms",
];

/// Flags that only configure the desktop loot producer. Without
/// `--loot-reader` they would be silently ignored, so the desktop arm rejects
/// them unless the producer is enabled.
pub const LOOT_OPTIONS: &[&str] = &[
    "--loot-reader",
    "--background",
    "--feed",
    "--region",
    "--bands",
    "--rows",
    "--scan-ms",
    "--session",
    "--catalog",
    "--verbose",
    "--no-tier2",
];

fn joined(blocks: &[&[&'static str]]) -> Vec<&'static str> {
    blocks
        .iter()
        .flat_map(|block| block.iter().copied())
        .collect()
}

impl Family {
    /// The exact set `reject_unknown_for` accepts for this family.
    pub fn flags(self) -> Vec<&'static str> {
        match self {
            Family::ToolReader => TOOL_READER.to_vec(),
            Family::Bridge => joined(&[BRIDGE_COMMON, TOOL_READER, HELP]),
            Family::App => joined(&[BRIDGE_COMMON, TOOL_READER, APP_COMMON, HELP]),
            Family::Desktop => joined(&[
                BRIDGE_COMMON,
                TOOL_READER,
                APP_COMMON,
                DESKTOP_ONLY,
                LOOT_OPTIONS,
                HELP,
            ]),
            Family::Planner => joined(&[&["--profile", "--run-for-ms"], HELP]),
            Family::ImportState => joined(&[&["--file", "--profile", "--dry-run", "--json"], HELP]),
            Family::Doctor => joined(&[&["--profile", "--json", "--check"], HELP]),
            Family::Capture => joined(&[
                &[
                    "--profile",
                    "--feed",
                    "--region",
                    "--bands",
                    "--rows",
                    "--seconds",
                    "--scan-ms",
                    "--background",
                    "--record",
                    "--record-ms",
                    "--allow-nonempty",
                    "--session",
                    "--dry-run",
                    "--models",
                    "--model",
                    "--dict",
                    "--runtime",
                    "--catalog",
                    "--verbose",
                    "--json",
                    "--tier2",
                ],
                HELP,
            ]),
            Family::Record => joined(&[
                &[
                    "--profile",
                    "--feed",
                    "--region",
                    "--out",
                    "--seconds",
                    "--scan-ms",
                    "--interval-ms",
                    "--background",
                    "--allow-nonempty",
                ],
                HELP,
            ]),
            Family::Replay => joined(&[
                &[
                    "--frames",
                    "--model",
                    "--dict",
                    "--runtime",
                    "--rows",
                    "--feed",
                    "--bands",
                    "--catalog",
                    "--db",
                    "--session",
                    "--labels",
                    "--gate",
                    "--verbose",
                    "--json",
                ],
                HELP,
            ]),
            Family::Bench => joined(&[
                &[
                    "--frames",
                    "--model",
                    "--dict",
                    "--runtime",
                    "--catalog",
                    "--rows",
                    "--bands",
                    "--batch",
                    "--runs",
                    "--uncapped",
                    "--no-arena",
                    "--text",
                    "--json",
                ],
                HELP,
            ]),
            Family::Label => joined(&[
                &[
                    "--recording",
                    "--frame",
                    "--events",
                    "--empty",
                    "--clear",
                    "--list",
                    "--json",
                ],
                HELP,
            ]),
            Family::Backup => joined(&[&["--profile"], HELP]),
            Family::Export => joined(&[&["--profile", "--out"], HELP]),
            Family::Selftest => HELP.to_vec(),
        }
    }
}

pub struct Args {
    values: Vec<String>,
}

impl Args {
    pub fn new(values: Vec<String>) -> Self {
        Self { values }
    }

    pub fn has(&self, name: &str) -> bool {
        self.values.iter().any(|value| value == name)
    }

    pub fn flag(&self, name: &str) -> Option<String> {
        self.values
            .iter()
            .position(|value| value == name)
            .and_then(|index| self.values.get(index + 1))
            .cloned()
    }

    pub fn required(&self, name: &str, what: &str) -> Result<String> {
        self.flag(name)
            .with_context(|| format!("{name} is required ({what})"))
    }

    pub fn parse<T>(&self, name: &str, default: T) -> Result<T>
    where
        T: std::str::FromStr,
        T::Err: std::fmt::Display,
    {
        match self.flag(name) {
            None => Ok(default),
            Some(raw) => raw
                .parse()
                .map_err(|error| anyhow::anyhow!("{name}: {error}")),
        }
    }

    pub fn duration_secs(&self, name: &str) -> Result<Option<std::time::Duration>> {
        let Some(raw) = self.flag(name) else {
            return Ok(None);
        };
        let seconds: f64 = raw
            .parse()
            .map_err(|_| anyhow::anyhow!("{name} must be a number of seconds"))?;
        if !(0.0..=86_400.0).contains(&seconds) {
            bail!("{name} must be between 0 and 86400 seconds");
        }
        Ok(Some(std::time::Duration::from_secs_f64(seconds)))
    }

    /// Reject a flag outside the command family's table.
    pub fn reject_unknown_for(&self, family: Family) -> Result<()> {
        self.reject_unknown(&family.flags())
    }

    /// Reject a flag that no command in this mode understands.
    pub fn reject_unknown(&self, allowed: &[&str]) -> Result<()> {
        let mut index = 0;
        while index < self.values.len() {
            let value = &self.values[index];
            if value.starts_with('-') {
                if !allowed.contains(&value.as_str()) {
                    bail!("unknown option {value}");
                }
                // A boolean flag has no value, so the next token is checked on
                // its own. Missing a flag from this table would make an unknown
                // option after it look like that flag's value and pass.
                let takes_value = !BOOLEAN_FLAGS.contains(&value.as_str());
                index += if takes_value { 2 } else { 1 };
            } else {
                index += 1;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Args {
        Args::new(values.iter().map(|value| value.to_string()).collect())
    }

    #[test]
    fn reads_values_and_booleans() {
        let args = args(&["--rows", "6", "--verbose"]);
        assert_eq!(args.flag("--rows").as_deref(), Some("6"));
        assert!(args.has("--verbose"));
        assert!(!args.has("--dry-run"));
        assert_eq!(args.parse::<usize>("--rows", 8).unwrap(), 6);
        assert_eq!(args.parse::<usize>("--cols", 8).unwrap(), 8);
    }

    #[test]
    fn rejects_junk_and_unknown_options() {
        assert!(
            args(&["--rows", "six"])
                .parse::<usize>("--rows", 8)
                .is_err()
        );
        assert!(args(&["--wat"]).reject_unknown(&["--rows"]).is_err());
        assert!(args(&["--rows", "6"]).reject_unknown(&["--rows"]).is_ok());
        assert!(args(&["--dry-run"]).reject_unknown(&["--dry-run"]).is_ok());
    }

    #[test]
    fn an_unknown_flag_after_a_boolean_is_still_rejected() {
        assert!(
            args(&["--uncapped", "--bogus"])
                .reject_unknown(&["--uncapped"])
                .is_err(),
            "a boolean flag must not swallow the next option"
        );
        assert!(
            args(&["--uncapped", "--rows", "6"])
                .reject_unknown(&["--uncapped", "--rows"])
                .is_ok()
        );
        assert!(
            args(&["--verbose", "--bogus"])
                .reject_unknown(&["--verbose"])
                .is_err()
        );
    }

    const ALL_FAMILIES: [Family; 15] = [
        Family::Doctor,
        Family::Capture,
        Family::Record,
        Family::Replay,
        Family::Bench,
        Family::Label,
        Family::Bridge,
        Family::App,
        Family::Desktop,
        Family::Planner,
        Family::ImportState,
        Family::ToolReader,
        Family::Backup,
        Family::Export,
        Family::Selftest,
    ];

    fn family_args(family: Family) -> Args {
        let mut values = Vec::new();
        for flag in family.flags() {
            values.push(flag.to_owned());
            if !BOOLEAN_FLAGS.contains(&flag) {
                values.push("1".to_owned());
            }
        }
        Args::new(values)
    }

    fn sorted(mut flags: Vec<&str>) -> Vec<&str> {
        flags.sort_unstable();
        flags.dedup();
        flags
    }

    #[test]
    fn every_family_accepts_every_flag_in_its_table() {
        for family in ALL_FAMILIES {
            assert!(
                family_args(family).reject_unknown_for(family).is_ok(),
                "{family:?} rejected one of its own flags"
            );
        }
    }

    #[test]
    fn every_family_table_is_exact() {
        let cases: [(Family, &[&str]); 15] = [
            (
                Family::Doctor,
                &["--profile", "--json", "--check", "--help", "-h"],
            ),
            (
                Family::Capture,
                &[
                    "--profile",
                    "--feed",
                    "--region",
                    "--bands",
                    "--rows",
                    "--seconds",
                    "--scan-ms",
                    "--background",
                    "--record",
                    "--record-ms",
                    "--allow-nonempty",
                    "--session",
                    "--dry-run",
                    "--models",
                    "--model",
                    "--dict",
                    "--runtime",
                    "--catalog",
                    "--verbose",
                    "--json",
                    "--tier2",
                    "--help",
                    "-h",
                ],
            ),
            (
                Family::Record,
                &[
                    "--profile",
                    "--feed",
                    "--region",
                    "--out",
                    "--seconds",
                    "--scan-ms",
                    "--interval-ms",
                    "--background",
                    "--allow-nonempty",
                    "--help",
                    "-h",
                ],
            ),
            (
                Family::Replay,
                &[
                    "--frames",
                    "--model",
                    "--dict",
                    "--runtime",
                    "--rows",
                    "--feed",
                    "--bands",
                    "--catalog",
                    "--db",
                    "--session",
                    "--labels",
                    "--gate",
                    "--verbose",
                    "--json",
                    "--help",
                    "-h",
                ],
            ),
            (
                Family::Bench,
                &[
                    "--frames",
                    "--model",
                    "--dict",
                    "--runtime",
                    "--catalog",
                    "--rows",
                    "--bands",
                    "--batch",
                    "--runs",
                    "--uncapped",
                    "--no-arena",
                    "--text",
                    "--json",
                    "--help",
                    "-h",
                ],
            ),
            (
                Family::Label,
                &[
                    "--recording",
                    "--frame",
                    "--events",
                    "--empty",
                    "--clear",
                    "--list",
                    "--json",
                    "--help",
                    "-h",
                ],
            ),
            (
                Family::Bridge,
                &[
                    "--planner",
                    "--profile",
                    "--current",
                    "--maximum",
                    "--seconds",
                    "--port",
                    "--tool-reader",
                    "--tool-region",
                    "--tool-interval-ms",
                    "--tool-confirm-ms",
                    "--tool-background",
                    "--low-memory",
                    "--models",
                    "--model",
                    "--dict",
                    "--runtime",
                    "--help",
                    "-h",
                ],
            ),
            (
                Family::App,
                &[
                    "--planner",
                    "--profile",
                    "--current",
                    "--maximum",
                    "--seconds",
                    "--port",
                    "--tool-reader",
                    "--tool-region",
                    "--tool-interval-ms",
                    "--tool-confirm-ms",
                    "--tool-background",
                    "--low-memory",
                    "--models",
                    "--model",
                    "--dict",
                    "--runtime",
                    "--no-tool-reader",
                    "--no-open",
                    "--help",
                    "-h",
                ],
            ),
            (
                Family::Desktop,
                &[
                    "--planner",
                    "--profile",
                    "--current",
                    "--maximum",
                    "--seconds",
                    "--port",
                    "--tool-reader",
                    "--tool-region",
                    "--tool-interval-ms",
                    "--tool-confirm-ms",
                    "--tool-background",
                    "--low-memory",
                    "--models",
                    "--model",
                    "--dict",
                    "--runtime",
                    "--no-tool-reader",
                    "--no-open",
                    "--settings",
                    "--no-tray",
                    "--no-hud",
                    "--open-settings",
                    "--run-for-ms",
                    "--loot-reader",
                    "--background",
                    "--feed",
                    "--region",
                    "--bands",
                    "--rows",
                    "--scan-ms",
                    "--session",
                    "--catalog",
                    "--verbose",
                    "--no-tier2",
                    "--help",
                    "-h",
                ],
            ),
            (
                Family::Planner,
                &["--profile", "--run-for-ms", "--help", "-h"],
            ),
            (
                Family::ImportState,
                &["--file", "--profile", "--dry-run", "--json", "--help", "-h"],
            ),
            (
                Family::ToolReader,
                &[
                    "--tool-reader",
                    "--tool-region",
                    "--tool-interval-ms",
                    "--tool-confirm-ms",
                    "--tool-background",
                    "--low-memory",
                    "--models",
                    "--model",
                    "--dict",
                    "--runtime",
                ],
            ),
            (Family::Backup, &["--profile", "--help", "-h"]),
            (Family::Export, &["--profile", "--out", "--help", "-h"]),
            (Family::Selftest, &["--help", "-h"]),
        ];
        for (family, expected) in cases {
            assert_eq!(
                sorted(family.flags()),
                sorted(expected.to_vec()),
                "{family:?}"
            );
        }
    }

    #[test]
    fn every_family_rejects_a_foreign_flag() {
        let cases = [
            (Family::Doctor, "--frames"),
            (Family::Capture, "--labels"),
            (Family::Record, "--rows"),
            (Family::Replay, "--record"),
            (Family::Bench, "--session"),
            (Family::Label, "--rows"),
            (Family::Bridge, "--no-tool-reader"),
            (Family::App, "--settings"),
            (Family::Desktop, "--labels"),
            (Family::Planner, "--settings"),
            (Family::ImportState, "--out"),
            (Family::ToolReader, "--planner"),
            (Family::Backup, "--out"),
            (Family::Export, "--json"),
            (Family::Selftest, "--profile"),
        ];
        for (family, flag) in cases {
            let error = args(&[flag])
                .reject_unknown_for(family)
                .unwrap_err()
                .to_string();
            assert_eq!(error, format!("unknown option {flag}"), "{family:?}");
        }
    }

    #[test]
    fn no_family_lists_a_flag_twice() {
        for family in ALL_FAMILIES {
            let flags = family.flags();
            let unique = sorted(flags.clone());
            assert_eq!(flags.len(), unique.len(), "{family:?}");
        }
    }

    #[test]
    fn durations_are_bounded() {
        assert_eq!(
            args(&["--seconds", "2.5"])
                .duration_secs("--seconds")
                .unwrap(),
            Some(std::time::Duration::from_millis(2500))
        );
        assert!(
            args(&["--seconds", "-1"])
                .duration_secs("--seconds")
                .is_err()
        );
        assert!(
            args(&["--seconds", "999999"])
                .duration_secs("--seconds")
                .is_err()
        );
    }
}
