//! `vision import-state`: validate a browser planner export and save the
//! sanitized snapshot for native views.
//!
//! The command never opens the loot ledger. It reads one bounded JSON file and
//! writes only `<profile>/planner-state.json`, atomically. `--dry-run` reports
//! what would be accepted without creating the file.

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::path::PathBuf;
use vision_planners::{browser_state, native_state};

const MAX_EXPORT_BYTES: u64 = 4 * 1_048_576;

pub struct ImportArgs {
    pub file: PathBuf,
    pub profile: PathBuf,
    pub dry_run: bool,
    pub json: bool,
}

pub fn run(args: ImportArgs) -> Result<()> {
    let size = std::fs::metadata(&args.file)
        .with_context(|| format!("read {}", args.file.display()))?
        .len();
    if size > MAX_EXPORT_BYTES {
        bail!(
            "{} is larger than 4 MiB; export planner state only",
            args.file.display()
        );
    }
    let text = std::fs::read_to_string(&args.file)
        .with_context(|| format!("read {}", args.file.display()))?;
    let value: Value = serde_json::from_str(&text)
        .with_context(|| format!("{} is not valid JSON", args.file.display()))?;
    let imported = browser_state::import_export(&value).map_err(anyhow::Error::msg)?;
    let accepted = imported.accepted_keys();
    if accepted.is_empty() {
        bail!(
            "{} has no usable planner state; expected one of: {}",
            args.file.display(),
            browser_state::PLANNER_STATE_KEYS.join(", ")
        );
    }

    let state_path = native_state::path(&args.profile);
    let payload = if args.dry_run {
        None
    } else {
        Some(native_state::save(&args.profile, &imported)?)
    };
    let imported_at = payload
        .as_ref()
        .and_then(|payload| payload.get("imported_at"))
        .and_then(Value::as_str);

    if args.json {
        let report = json!({
            "ok": true,
            "dry_run": args.dry_run,
            "file": args.file.display().to_string(),
            "state": if args.dry_run { Value::Null } else { json!(state_path.display().to_string()) },
            "accepted": accepted,
            "gear_builds": imported.gear_builds(),
            "imported_at": imported_at,
        });
        println!("{}", serde_json::to_string(&report)?);
    } else if args.dry_run {
        println!(
            "import-state: {} · {} gear build(s) · dry run, nothing written",
            accepted.join(", "),
            imported.gear_builds()
        );
    } else {
        println!(
            "import-state: {} · {} gear build(s) · wrote {}",
            accepted.join(", "),
            imported.gear_builds(),
            state_path.display()
        );
    }
    Ok(())
}
