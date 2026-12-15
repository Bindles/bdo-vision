# BDO Vision 3.0 — Command Center

**Release:** `3.0.1` · 2026-12-06 · hardening patch

3.0 turns the recorded ledger into an operable local command center. It is a
desktop release of the existing Python/Tk product: the same protected profile,
the same loot schema, the same capture controls and the same local planner
bridge. It adds no automated gameplay, no cloud upload and no new OCR loop.

## What is new

### Command Center

The workspace opens with a new **Command Center** page beside Home:

- today, seven-day and lifetime recorded units;
- a 14-day trend chart and a 24-hour capture heat strip;
- current and best daily streak;
- best day in the last seven days and active-day count;
- top recorded items for the week;
- daily and weekly unit goals plus a priced silver goal, with progress;
- recent timed sessions;
- reader health from the existing scan loop;
- explicit local weekly recap export and clipboard copy.

All analytics are SQLite aggregates over accepted rows. The page refreshes from
the existing Insights tick and only recomputes while visible.

### Keyboard command palette

Press **Ctrl+K** from the main window, workspace or dock. Search navigation,
workspace actions, recent sessions and every recorded item name in the accepted
ledger. Up/Down, Enter and Escape work without a mouse. The palette is local
only; it never starts OCR, capture, network work or a session.

Goals have one validated owner. Editing daily, weekly or silver goals in the
Command Center, Home or Grind immediately refreshes the other built editors, so
a stale field cannot overwrite a newer saved goal.

### Goals and streaks

Daily and weekly recorded-unit goals and the existing silver goal are stored in
`platform_preferences`. The current streak counts consecutive active local days
and keeps yesterday's streak visible until today's first recorded drop. A best
streak is retained across the complete history.

### Measured reader health

The existing reader now records its own reader duration and capture gap into a
bounded rolling window. The Command Center shows p95 reader and capture-gap
health with sample and accepted/uncertain counters. This is local timing
telemetry, not an OCR accuracy claim, and it does not add a pass.

### Private weekly recap

Export a Markdown or JSON recap from the Command Center, or copy the Markdown
directly. It contains aggregated accepted loot, top items, active days, streaks,
goal targets and recent sessions. It contains no captures, item icons, profile
paths, account names or automatic uploads. Report writes are atomic.

### Faster analytics

- two SQLite indexes: a day expression index and one covering date/item/quantity/kind index;
- removal of three old narrow indexes that were unused or slower;
- one distinct-day scan for current and best streak;
- SQL aggregation for daily totals, top items, hourly bins and lifetime units;
- a revision-aware 10-second overview cache;
- a lean five-row recent-session projection (about 13.6 ms instead of the 2.1 s full summary at 100k rows);
- a prepare-once palette index (about 40 ms build and 6 ms search on 5,000 commands);
- no extra polling loop or dashboard process.

The disposable 100k-row benchmark is in [V3-PERFORMANCE.md](V3-PERFORMANCE.md).
It runs with `python dev.py bench`.

## Hardening patch (3.0.1)

- Settings, runtime identity and reader-status exports use an atomic temporary
  file plus replace. A failed or interrupted save leaves the prior file intact.
- Startup backups are staged in a hidden directory and published only after a
  verified SQLite copy. A failed backup is reported without preventing the app
  from using the existing history. Only the newest eight automatic startup
  backups are retained; manual backups are never pruned.
- The bridge's `/health` response no longer includes the absolute profile path.
  Same-profile window restoration compares a stable profile fingerprint from
  `runtime-status.json` and the live bridge instead.
- The bridge adds `Cross-Origin-Opener-Policy`, cross-domain-policy, XSS and
  permissions headers. Existing exact-origin, Host, content-type, body-limit and
  frame-denial checks remain.
- Ledger and price-book connections use a five-second SQLite busy timeout.
- Regressions cover atomic failure, backup retention, profile identity,
  obsolete runtime-status files and the no-path health response.

## Verification

- New focused regressions cover analytics, report privacy/atomic writes, palette
  ranking and UI, performance windows, and Command Center app wiring.
- Existing workspace navigation and UI smoke tests pass with the new tab.
- `python dev.py check` passed **585 tests** with 0 failed modules at the 3.0.1 release; later releases report their own totals in the current test output.
- A Windows one-directory package was built at
  `dist/BDO-Vision-3.0.1-Windows.zip` (24 MB, 142 entries) with a
  `release-manifest.json` and SHA-256 sidecar. It contains no profile data and
  passes the extracted self-check from an isolated profile.
- `python dev.py doctor` should be run before packaging on a new machine.
- The real profile is never reset or used by the benchmark or tests.

## Known limits

- The reader remains English-only and observational; a missed read stays
  unknown. 3.0 does not claim a new live OCR accuracy percentage.
- The performance values are local timing measurements on this machine, not an
  FPS or latency guarantee on another PC.
- Live BDO acceptance remains manual. Automated tests cannot establish game
  readability, overlay behavior or every UI scale. The 3.0.1 package is checked
  from an isolated profile; live BDO acceptance remains manual.
- The Rust P1 engine remains a preview; Python remains the production reader.
