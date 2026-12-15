# BDO Vision 2.0 — Rust desktop specification

**Status:** build contract · December 14, 2026 · **Target:** 2.0.0-rc.1
**Companion plan:** [REWRITE-PLAN.md](REWRITE-PLAN.md) records the research and
phase decisions. This file is the definition of done for the 2.0 desktop
release. If the two disagree on scope or release gates, this file wins.

## 1. Outcome

BDO Vision 2.0 is one native Windows desktop application, `vision.exe`, written
in Rust from capture through recognition, storage, local bridge, planners and
UI. A player installs it, opens an existing profile in place, and gets the
Python 3.0 desktop product without Python, Tk or Tesseract installed.

"Complete except human testing" has one precise meaning: **every engineering
item and every automated gate in this specification passes, and the only open
items are observations that require a live Black Desert client, a human pair of
eyes and a human review of the accuracy corpus.** Synthetic tests do not stand
in for live-game acceptance, and no accuracy or placement claim is made until
the human checklist in section 9 is signed off.

The package handed to that human test is called **RC1**. It is a release
candidate, not a final accuracy claim.

## 2. Committed baseline

At this specification's date the workspace contains:

- **Production app:** Python/Tk 3.0.1 with the Command Center, Ctrl+K palette,
  private weekly recap, local planners, bridge and disposable benchmarks.
  `python dev.py check` passes **585 tests**.
- **Rust preview:** engine workspace version 0.2.0 with 15 crates.
  `cargo test --workspace` passes **471 tests, 0 failed, 8 ignored** (ignored
  tests require local model, Windows OCR or desktop-session assets), and
  `cargo clippy --workspace --all-targets -- -D warnings` is clean.
- **Rust surfaces already present:** verified-window capture, PP-OCRv6 row
  recognition, deterministic replay, profile lock and verified backups, the
  local bridge and security rules, `/durability`, the `/app` control center,
  the native session timer, the tray/HUD/settings shell, the tool-durability
  reader, the WP1 native loot producer behind `--loot-reader` and six native
  planner views (Big Drops, CP Intelligence, Imperial, Market, Fairy Codex and
  Gear Studio).
- **Still preview-only:** the app does not yet own the complete loot reader,
  the full shell overlays and panels, every native planner, or the final
  cutover. Tesseract is still used by some preview readers. Those gaps are the
  work packages in section 7.

## 3. Hard rules

These are release blockers, not preferences:

1. **Observational only.** Never send game input, drive gameplay, inject code
   or read game memory. Capture only a verified, visible BDO window. The user
   starts capture; the app may pause on its own but never plays the game.
2. **A miss stays unknown.** A rejected, damaged, ambiguous or unreadable read
   never becomes loot, currency, a quest completion or a durability value.
   Estimates are labelled as estimates and never enter the ledger.
3. **Existing profiles open in place.** `loot-history.sqlite3` and
   `settings.json` remain compatible. Schema changes are additive migrations.
   The first write after upgrade takes a verified SQLite backup.
4. **One owner.** A single process owns the profile lock, capture and the
   bridge. The lock conflicts with Python's `instance.lock`. Side-by-side work
   uses `--replay` with a separate disposable profile.
5. **Compatibility API.** `GET /durability` keeps its exact shape, including
   `signal`, `instance_id`, `session_id` and `observed_at`. Host/Origin,
   `Sec-Fetch-Site`, CSP, security headers and loopback-only binding remain.
6. **Local first.** No telemetry, cloud upload or automatic network fetch.
   Market refresh happens only when the user explicitly asks for it. Captures,
   profiles, logs and credentials never enter the repository or a share payload.
7. **Bounded work.** OCR runs below normal priority, with bounded queues,
   frame work, row batches (three dirty rows per recognizer call), memory and
   scan intervals. No OCR runs on the UI thread. Hidden or paused surfaces do
   no capture work.
8. **Runtime assets are pinned.** The PP-OCRv6 model, dictionary and ONNX
   Runtime DLL are vendored, checksummed and licensed. Nothing is downloaded at
   build time or run time.

## 4. Final architecture

```text
vision.exe  (Rust, one process; UI thread plus bounded workers)
├─ capture   Windows.Graphics.Capture/DXGI on a verified BDO HWND
├─ ocr       PP-OCRv6-small (ort) + Windows.Media.Ocr escalation
├─ catalog   exact map + length-bucketed fuzzy margin; pinned to the model
├─ evidence  the only accept / abstain / hold / ledger-eligibility owner
├─ store     SQLite ledger, settings, backups and single-instance lock
├─ bridge    loopback HTTP, compatibility routes, SSE and security headers
├─ planners  native CP, crafting, gear, imperial, workerman, grind, market
├─ readers   tools, quests, CP snapshot, gear sweep and tooltip OCR
├─ ui        Win32 tray, HUD, overlays, panels, settings and native planners
└─ app       wiring, scheduling, budgets, shutdown and package self-check
```

### Crate ownership

The existing workspace names remain valid. `vision-app` is the planned split
from the current `vision-cli` entry; it is a release requirement in WP5, not a
new home for domain rules. No planner rule moves into `vision-ui`.

| Crate | Owns | Must not do |
| --- | --- | --- |
| `vision-core` | Event type, quantity grammar | Touch Windows or OCR |
| `vision-catalog` | Exact map, fuzzy margins, model pairing | Invent a name |
| `vision-evidence` | Accept/abstain, slots, popup snapshots, pending holds | Accept a rejected candidate |
| `vision-receipt` | Receipt gate, wraps, quantity grammar | Invent a number |
| `vision-frame` | Fingerprints, row cache, memo | Skip a row whose pixels changed |
| `vision-ocr` | Normalization, CTC decode, PP-OCRv6, Windows OCR escalation | Accept events or write SQLite |
| `vision-capture` | HWND verification, WGC frames, DPI, timestamps, stale/black rejection | Read game memory or send input |
| `vision-pipeline` | Frame → OCR → receipts → exactly-once events; explicit feed policy | Guess a feed kind or clear a chat baseline |
| `vision-store` | Ledger, settings, verified backups, lock, CSV/recap export | Copy a live database with a file copy |
| `vision-bridge` | Loopback routes, headers, SSE, `/durability`, `/app` | Capture or render UI state |
| `vision-planners` | Pure local-domain calculations and imported state validation | Contain OCR |
| `vision-readers` | Bounded CP, equipment, quest, tooltip and tool readers | Return a value without independent verification |
| `vision-tools` | Durability parsing and tracker verification | Publish a static full-scene counter as live use |
| `vision-ui` | Tray, HUD, overlays, panels, settings, tables, charts | Recognize on the UI thread |
| `vision-app` | Lifecycle, scheduling, worker ownership, budgets, shutdown and package self-check | Contain planner rules |
| `vision-cli` | Thin binary entry and argument parsing; calls `vision-app` | Contain domain rules or own surface lifecycle |

`vision-ui` keeps the native Win32 host for tray, hotkeys, HUD, overlays and
planner tables for 2.0. Do not add a second UI toolkit for RC1. Split the
planner host into `vision-ui/src/planner/` modules per view and keep each view
module under roughly 1,200 lines; shared focus, scrolling and paint helpers stay
in a small common module. A file that mixes several views is a review blocker.

### Threading and lifecycle

- The Win32 UI thread only creates windows, applies snapshots and handles input.
- Capture, OCR, catalog and reader work run on bounded workers below normal
  priority. Workers publish immutable snapshots through the existing bridge/UI
  contract; they never block the UI thread on OCR.
- The app starts with readers paused unless explicitly enabled. Capture pauses
  when BDO is hidden, minimized, replaced by another foreground window or when
  the user enables Lite Use.
- Shutdown stops new work, drains bounded queues, closes SQLite cleanly and
  releases the profile lock. A crash must not leave a lock that blocks the next
  verified start.

## 5. Required product surfaces

Every row is part of 2.0. The Python/Tk app and shipped planner are the behavior
reference; the Rust implementation must match their numbers and unknown states.

| Surface | Required behavior | Acceptance source |
| --- | --- | --- |
| Capture and loot | Verified BDO HWND, chat/item-log/rare-log policies, headless baseline rules, scroll overlap, wrapped names, damaged quantities abstain, exact-once ledger, visible-row timing | Rust replay fixtures + 300-drop human corpus gate |
| Tool durability | Two-frame whole-label verification, explicit live-use confirmation, stale `signal` preserved, Lite Use stops OCR | `vision-tools` tests + synthetic two-frame test + live human check |
| Quests and CP/equipment readers | Bounded two-pass readers; agreement required; explicit rejected/unknown states; no Tesseract in the shipped binary | Reader tests + synthetic strips + live human check |
| Command Center | Today, 7-day and lifetime totals, trend, heat strip, streaks, top items, daily/weekly/silver goals, recent sessions, reader health, weekly recap export/copy, Ctrl+K palette | Parity against Python queries on copied synthetic profiles + UI smoke |
| Grind/session owner | Start, pause, finish, timer-only ownership, observed/excluded time, label and goal handling, no invented loot; the separate `--loot-reader` producer writes accepted rows | Session lifecycle tests + bridge command tests |
| Native shell | Tray, click-through HUD, global hotkeys, settings, startup/backup/restore, single-instance lock, keyboard focus, DPI and multi-monitor behavior | Win32 UI tests + synthetic-window capture + human DPI/placement check |
| Overlays and live panels | Big Drop reveal, crafting status, live dock/panels, timer feedback, optional sound, saved snapping, snooze/lock, OBS stream page | Geometry/model tests + human live placement check |
| Crafting suite | Recipe planner, chain simulator, production workshop/line, weight planner, economy/costs, timers, detailed craft tracking, saved state import/export | Golden parity against shipped planner formulas + JSON fixtures |
| CP Intelligence | Target, byproducts, routes, stock cover, mixed allocation, payback and Workerman modeling, local quote handling | Python golden fixture + browser engine 14-sample parity |
| Imperial | Cooking/alchemy, mastery, Guru filter, buy/craft ranking, stock/price unknowns, no invented delivery totals | Python golden fixture + native UI tests |
| Market | NA/EU cached rows, explicit reload, explicit quote refresh, price history, unknown-price row, detail rail | Python cache/parser parity fixture + live-refresh test |
| Gear Studio | Equipment/builds, imports, slot and enhancement validation, backups, catalog lookup | Gear rule and backup tests + planner state import tests |
| Big Drops / Fairy Codex | Accepted-drop journal, heat and rarity shelf; Fairy matching and observations; missing data unavailable, never zero | Python parity tests + native view tests |
| Sessions, Insights and History | Recorded loot/history rows, grind sessions, insight charts, CSV exports and weekly recap; accepted rows only, no invented values | Python parity on a copied synthetic profile + UI smoke |
| Capture setup and OCR reader | Capture regions, saved UI map, preview, diagnostics, uncertain rows and last decision evidence; explicit on-demand only | Reader tests + synthetic window + human live check |
| Screenshot Lab and inventory reader | On-demand screenshot review and inventory/tool reads; memory released on close; every import needs review | Synthetic image tests + human live check |
| Tool, quest, CP and equipment readers | Bounded two-frame CP HUD, quest and equipment/tooltip readers; reviewed candidates; explicit unavailable/unknown states | Reader tests + synthetic strips + human live check |
| Bridge compatibility | Every shipped route and security rule, `/durability`, `/health`, `/stream-state`, SSE, planner/Fairy serving and bounded writes | Real loopback socket suite + CLI bridge tests |
| Packaging | One Rust binary with pinned model/runtime, open-in-place profile, verified backup, rollback path, source manifest | Extracted package self-check on an isolated profile |

Planner state import must consume the browser's `bdo-vision-planner-state/v1`
file plus raw key maps, gear backups and crafting plans. Missing or malformed
values stay absent/unknown. Provider price fetches remain explicit only.

### Remaining native view inventory

The native planner currently has six views. These Python/browser surfaces still
need a native view or an explicit compatibility route before RC1:

- Home / live overview.
- Command Center: totals, trend, heat, streaks, goals, recent sessions, reader
  health, weekly recap and goals editors.
- Sessions, Insights and History: recorded loot, grind history, details and
  CSV/report export.
- Capture Setup, OCR reader preview, uncertain observations and saved local
  diagnostics.
- Screenshot Lab and the inventory reader, with review before import and memory
  released on close.
- The complete Craft suite: recipe planner, chain simulator, production
  workshop/line, weight planner, economy, timers and detailed craft tracking.
- CP Intelligence and its Workerman model; Gear Studio and saved builds.
- Existing tray, HUD, overlays, live panels, dock, settings, palette and OBS
  stream page.

A surface is covered only when its values, unknown states, writes and keyboard
behavior have a native test or a golden parity fixture. "Not ported yet" is not
an acceptable RC1 state for a surface listed here.

## 6. Scope boundary

**In 2.0:** the complete Rust Windows desktop app, its local bridge, native
planner views, shell/overlays, readers, packaging, migration and automated
verification.

**Not in 2.0:** public hosting, accounts, saved-build sync, share links and the
hosted planner site (phase P8 in the rewrite plan). The existing browser planner
remains available through the local compatibility route during migration and as
a reference demo. It is not required at runtime once the native views pass
parity. Other UI languages, game automation and a claim of zero FPS impact are
also out of scope.

### Fixed build decisions

These choices close the alternatives left by the earlier plan:

- **Version:** RC1 is `2.0.0-rc.1` on the Rust line. The shipped Python app stays
  `3.0.1` and remains the documented rollback until the Rust cutover. No
  `3.0.1` artifact is renamed or overwritten.
- **Package shape:** a portable, one-directory ZIP with `vision.exe`, the pinned
  ONNX Runtime DLL, model/dictionary, licences and a source manifest. Do not
  attempt a single-file executable in 2.0. An installer wrapper is optional and
  must not change the extracted layout or trust boundary.
- **Platform:** Windows 10 22H2 and Windows 11, 64-bit, on x86-64-v3
  (Haswell/Ryzen or newer). No ARM64 build in 2.0. The minimum machine is listed
  with the download and tested before RC1.
- **Signing and updates:** RC1 is unsigned and ships with SHA-256 checksums; do
  not describe it as signed. There is no auto-update in 2.0. Install and rollback
  are manual replacement after the verified backup. Code signing needs a real
  certificate and is not a fake checkbox.
- **UI:** current Win32 shell for all 2.0 surfaces; no second toolkit for RC1.
  The planner module split in section 7 is part of the build.
- **App boundary:** create `vision-app` for lifecycle and scheduling; keep
  `vision-cli` as the argument parser and thin entry point.

## 7. Work packages to RC1

Each package ends in a commit with tests and updated contracts. Work packages
may overlap, but none is "done" on an unverified claim.

### WP1 — Loot producer inside the app (P1)

- Wire the existing capture → pipeline → evidence → store path into `vision
  desktop` for chat, item-log and rare-log feeds, with start/stop/pause controls
  and the single profile lock.
- Add the bounded Windows.Media.Ocr escalation tier (tier 2) and the two-frame
  hold path without changing the abstain rule.
- Add a synthetic end-to-end app capture test and replay every existing fixture.
- Leave only the 300+ labelled drop holdout and live client checks to the human.

**Status (15 Dec 2026):** the automated WP1 path is implemented and committed.
`vision desktop --loot-reader` starts the native producer, the bridge takes the
profile lock before listening, and the tray/settings controls change scheduling
without releasing it. Tier 2 is bounded to three rows per scan and 300 ms per
Windows OCR call; a candidate is accepted only when the same item and quantity
appear at the same slot on two frames inside 900 ms, with the first sighting
timestamp. The ignored desktop tests cover chat, item-log and rare-log capture,
exact ledger contents, a second-owner refusal and every existing frame fixture
with its own feed and expected events. The Windows OCR smoke test reads one real
row. The 300+ labelled holdout and live client checks remain human-only; the
desktop E2E uses `--no-tier2`, so a live tier-2 run is part of that human check.

### WP2 — Finish readers without Tesseract (P5)

- Replace Tesseract child processes in `vision-readers` with PP-OCRv6 and the
  explicit Windows OCR escalation/unavailable state.
- Complete tool, guild quest, CP HUD and equipment/tooltip sweep coverage,
  including Lite Use cancellation and bounded parallelism.
- Keep Tesseract only as a development/CI test oracle, never in the shipped
  package or normal runtime.
- Add deterministic fixtures for every reader and an explicit unknown result
  test for every damaged/ambiguous path.

### WP3 — Full native shell and overlays (P4)

- Finish the Python shell's reveal/craft overlays, live panels, dock, saved
  snapping, optional sound, snooze/lock and settings.
- Split `vision-ui` planner code into per-view modules before adding the
  remaining views; keep shared interaction helpers small and tested.
- Match keyboard traversal, focus restoration, DPI scaling, multi-monitor
  movement, tray restart behavior and clean shutdown.
- Keep every visible update on the Tk/Win32 UI thread equivalent: render from
  snapshots, never start OCR inside a paint or input handler.
- Add synthetic-window geometry/pixel tests for each surface and a headless
  smoke path for CI.

### WP4 — Complete native planners and Command Center (P7)

- Finish every surface in the remaining native view inventory: Home, Command
  Center, Sessions/Insights/History, Capture/OCR diagnostics, Screenshot Lab and
  inventory reader, the full Craft suite, CP/Workerman, Gear Studio and all
  shell surfaces. The five existing planner views stay the reference for data
  and unknown-state handling.
- Split each new planner view into its own module; no new view is added to the
  two existing multi-thousand-line files unchanged.
- Share one planner-state loader and one calculation layer; never duplicate a
  formula in UI code. Reuse `vision-planners` and expose the same unknown
  states as Python/browser.
- Add golden parity fixtures generated from the Python modules and shipped
  JavaScript engine, plus layout/focus tests for every new view.
- Keep charts/tables lazy and bounded so a large ledger does not freeze the UI.

### WP5 — Bridge, lifecycle and hardening (P2/P3)

- Create `vision-app` and move lifecycle, worker ownership, scheduling and
  shutdown out of the CLI entry. Keep `vision-cli` to arguments and one call.
- Finish every route and write path, including explicit quote refresh and
  bounded profile writes, with no `501` placeholders.
- Keep the security header/origin/Host/framing suite and path-redaction checks
  green. Add a lifecycle test for lock acquisition, crash recovery, shutdown
  and a second instance.
- Make all background tasks bounded and observable through existing status
  snapshots; add no new polling loop.

### WP6 — Cutover, migration and packaging (P6)

- Make Rust the default app entry while keeping `vision-legacy` available for
  one release. The Python reference stays runnable for rollback and parity
  generation, but is not required for normal use.
- Prove open-in-place profiles: read an existing profile copy, take a verified
  backup before the first write, apply only additive migrations, and restore the
  copy after failure.
- Build the fixed one-directory Windows package with pinned PP-OCRv6 model,
  dictionary and ONNX Runtime DLL; include licence notices and a source
  manifest. Never overwrite a published package version; bump the version.
- Run the extracted package self-check from an isolated profile on a clean
  Windows user account.

### WP7 — Automated evidence and release gates (all phases)

Run and record these before RC1:

```powershell
python dev.py check
cd engine; cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo test -p vision-cli --test model_batch -- --ignored   # with local models
cargo test -p vision-cli tool_reader -- --ignored          # with local models
```

Required evidence:

- Rust tests pass with 0 failed; ignored tests run on the model-equipped release
  machine and their results are recorded.
- Python and JS gates stay green while the Python reference ships.
- Golden parity fixtures for every planner/domain route, including unknown and
  missing-data cases.
- Real loopback bridge security tests and packaged-binary smoke pass.
- Deterministic replay, still-frame, cold-frame, memory and UI timing budgets in
  section 8 are measured and recorded with host load notes.
- No `tesseract`, Python interpreter, profile path or personal capture in the
  packaged runtime.

## 8. Performance and evidence budgets

These budgets come from the measured P0/P1 passes; remeasure after any model,
runtime, compiler or UI change.

| Path | Gate |
| --- | --- |
| Still frame | ≤ 0.1 ms in bench/replay; measured ≈ 0.013–0.02 ms |
| One changed row | ≤ 8 ms on the reference host; measured ≈ 5.9–6.4 ms |
| Cold six-row frame | p95 ≤ 60 ms on the reference host; measured p50 31.6 ms |
| Peak private memory, model loaded + three-row batch | ≤ 120 MB; measured 114 MB |
| Palette/analytics on a disposable 100k-row profile | Keep the 3.0 targets: cold overview ≈ 13.5 ms, warm ≈ 0.1 ms, lean recent sessions ≈ 13.6 ms, prepared 5k palette ≈ 6 ms after build |
| Idle/hidden app | No capture/OCR loop; measured idle CPU and memory reported with the package, no polling beyond existing status/UI ticks |

Every timing report states host, load, model/runtime version and whether it is a
synthetic fixture or live capture. No FPS guarantee follows from these numbers.

## 9. Human-only acceptance checklist

These checks stay open after RC1 and cannot be replaced by synthetic tests:

1. Verify BDO identity and visibility on a real borderless/windowed client at
   the intended resolutions (at least 1920×1080 and one other scale) and DPI
   levels (100–200%).
2. Review 300+ labelled drops across two or three UI scales and both wrap
   heights: exact-event accuracy ≥ 99.7%, zero false accepts on the holdout, and
   reported precision/recall/abstention counts.
3. Run a real grinding session with capture start/stop, scroll, popup, stream
   overlay and grind session finish; check ledger totals, observed/excluded
   time and one-owner lock.
4. Check tool durability, guild quest, CP snapshot and equipment/tooltip sweep
   on the live client; confirm misses show unknown and stale values stay stale.
5. Place HUD/overlays on each monitor, restart Explorer, change DPI and verify
   click-through, focus, hotkeys, snapping and shutdown.
6. Open a copied real profile with the packaged Rust app, confirm backup and
   additive migration, then roll back to the Python app on another copy.
7. Confirm the Windows package runs without Python or Tesseract installed and
   shows licence/source notices.

## 10. Release checklist

- [ ] WP1–WP6 committed; worktree clean and all local branches/tags synced.
- [ ] `python dev.py check`, Rust tests, clippy and ignored model tests pass.
- [ ] Every surface in section 5 has a native view or explicit compatibility
      route and a parity test where a Python/JS reference exists.
- [ ] No shipped runtime dependency on Python or Tesseract.
- [ ] Extracted package self-check and open-in-place backup/rollback pass on a
      disposable profile.
- [ ] Performance table refreshed with host/load notes.
- [ ] RC1 package built with a new version and preserved alongside older ZIPs.
- [ ] Human-only checklist in section 9 handed to the user with the build.
