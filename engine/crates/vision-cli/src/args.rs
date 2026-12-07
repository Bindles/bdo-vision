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
    "--no-record-changes",
    "--gate",
    "--empty",
    "--clear",
    "--list",
    "--allow-nonempty",
    "--uncapped",
];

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
