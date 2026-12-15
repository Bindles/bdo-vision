# BDO Vision 2.0 Kanban · 30-day plan

Updated `2026-12-15`. Horizon `2026-12-16` to `2027-01-14` (30 days).
The canonical data is `docs/kanban.json` in this checkout. Rebuild this page with `python dev.py kanban`; validate it with `python dev.py kanban --check`.

## How the board works

This board is the short-horizon execution plan. [ACTIVE-TASKS.md](ACTIVE-TASKS.md) keeps the long evidence log, [V2-SPEC.md](V2-SPEC.md) is the release contract and [REWRITE-PLAN.md](REWRITE-PLAN.md) keeps phase history.

| Column | Meaning | WIP limit |
| --- | --- | --- |
| `backlog` | Planned but not ready to start. | none |
| `ready` | Dependencies are done; an agent or person may claim it. | 3 |
| `in_progress` | Actively being worked with a clear owner. | 3 |
| `review` | Implementation and checks are done; evidence is being reviewed. | 3 |
| `done` | Merged with evidence; the acceptance text is satisfied. | none |
| `blocked` | Waiting on an external gate or a decision. | none |

### Rules for people

- Read the human board first. Pick the earliest `ready` task that matches your time and review capacity.
- Keep no more than the WIP limit in `ready`, `in_progress` and `review`. Finish or park a card before starting another.
- A task is done only after its acceptance text is met and its evidence is in the repository or linked from [ACTIVE-TASKS.md](ACTIVE-TASKS.md).
- Dates are planned focus days, not promises. Move a card back to `backlog` if a dependency or human gate is not ready.
- Update the JSON source, run `python dev.py kanban`, and commit the JSON and generated page together.

### Rules for agents

1. Parse `docs/kanban.json`, or the JSON block at the end of this page. Do not edit this generated page directly.
2. Claim the earliest `ready` task whose `depends_on` cards are `done`. Set its `status` to `in_progress` and regenerate. Respect all WIP limits.
3. Work only within the listed `paths` unless a real dependency requires a small related edit. Keep the project contract in [the handbook](handbook/01-start.md).
4. Run the smallest relevant checks while working, then the required project checks. Add evidence to the task or the appropriate evidence log.
5. Move the card to `review`, then to `done` only after checks pass and the acceptance text is met. Never mark a human-only gate as done.
6. Use `blocked` only when an external gate blocks progress; record the reason in the task evidence and leave the card visible.

### Current status

**Dated-task counts:** `backlog`: 27 · `ready`: 3 · `in_progress`: 0 · `review`: 0 · `done`: 0 · `blocked`: 0

**Done cards (separate from the dated tasks):** 7, listed under [Done](#done) below.

## Human-readable board

### Done

| ID | Completed | Task | Stream | Evidence |
| --- | --- | --- | --- | --- |
| D01 | 2026-12-15 | Native Gear Studio planner view | WP4 | Gear page model, seven-view rail, mixed valid/invalid build guard and disposable-profile window test. |
| D02 | 2026-12-15 | Native Workerman planner view | WP4 | Cached reference model, unknown-state errors, detail scrolling and disposable-profile window test. |
| D03 | 2026-12-15 | WP5 real-process lifecycle tests | WP5 | Four tests cover lock ownership while listening, second-owner refusal, clean exit, killed owner and failed start. |
| D04 | 2026-12-15 | Planner and Workerman performance polish | WP4/WP7 | Shared Workerman quote index and CP completion context, compact job summary without chart data, typed rows, one typed modeled-job builder for summary and full bridge response, cached CP catalog and curve, and malformed planner-state errors for Imperial with parity tests. |
| D05 | 2026-12-15 | Kanban board system and 30-day plan | WP7 | Canonical docs/kanban.json, generated human and agent sections in docs/KANBAN.md, and validation in dev.py check and CI. |
| D06 | 2026-12-15 | Reliable startup backup refresh for same-size database writes | WP5 | The startup backup signature includes the SQLite header change counter, so a same-size write inside one timestamp tick still triggers a fresh verified backup. The hardening regression passes. |
| D07 | 2026-12-15 | Native Home planner view | WP4 | Read-only Home snapshot with accepted totals, derived milestones, saved daily goal, recent sessions and saved reader settings; live reader health is labeled as not persisted, missing data stays explicit, no paint or input handler reads SQLite, and a disposable-profile window smoke test checks the page without writes. |

### Ready

| ID | Planned | Task | Stream | Priority | Effort | Depends on |
| --- | --- | --- | --- | --- | --- | --- |
| K01 | 2026-12-16 | Record planner performance baselines and budgets | WP7 | P1 | S | none |
| K02 | 2026-12-17 | Split planner page models into per-view modules | WP4 | P0 | M | none |
| K04 | 2026-12-19 | Port the tool reader to PP-OCRv6 with bounded escalation | WP2 | P0 | L | none |

### In progress

No cards in this column.

### Review

No cards in this column.

### Blocked

No cards in this column.

### Backlog

| ID | Planned | Task | Stream | Priority | Effort | Depends on |
| --- | --- | --- | --- | --- | --- | --- |
| K03 | 2026-12-18 | Split planner window rendering by view | WP4 | P0 | M | `K02` |
| K05 | 2026-12-20 | Port the guild quest reader and rollover rules | WP2 | P0 | L | none |
| K06 | 2026-12-21 | Port CP HUD and gear/tooltip sweep readers | WP2 | P0 | L | `K04` |
| K07 | 2026-12-22 | Remove Tesseract from the packaged runtime path | WP2 | P1 | M | `K04`, `K05`, `K06` |
| K08 | 2026-12-23 | Create the vision-app crate for lifecycle and scheduling | WP5 | P0 | M | none |
| K09 | 2026-12-24 | Route desktop and app commands through vision-app | WP5 | P0 | M | `K08` |
| K10 | 2026-12-25 | Add an in-flight request and SSE shutdown lifecycle test | WP5 | P1 | S | `K09` |
| K11 | 2026-12-26 | Expose bounded background task status | WP5 | P1 | S | `K08` |
| K12 | 2026-12-27 | Prove open-in-place profile migration on a copy | WP6 | P0 | M | `K09` |
| K13 | 2026-12-28 | Define the vision-legacy rollback entry | WP6 | P1 | S | `K12` |
| K14 | 2026-12-29 | Add the package manifest and pinned-asset gate | WP6 | P0 | M | `K13` |
| K15 | 2026-12-30 | Add the native Home overview view | WP4 | P0 | M | `K02`, `K03` |
| K16 | 2026-12-31 | Add the native Command Center view | WP4 | P0 | M | `K15` |
| K17 | 2027-01-01 | Add the native Sessions, Insights and History view | WP4 | P0 | M | `K15` |
| K18 | 2027-01-02 | Add the native Capture and OCR diagnostics view | WP4 | P1 | M | `K15` |
| K19 | 2027-01-03 | Add the native Screenshot Lab view | WP4 | P1 | S | `K18` |
| K20 | 2027-01-04 | Add the native inventory reader view | WP4 | P1 | M | `K18` |
| K21 | 2027-01-05 | Add Craft suite 1: recipe planner and chain simulator | WP4 | P0 | L | `K02`, `K03` |
| K22 | 2027-01-06 | Add Craft suite 2: production line and weight planner | WP4 | P0 | L | `K21` |
| K23 | 2027-01-07 | Add Craft suite 3: economy, timers and craft tracking | WP4 | P0 | M | `K21` |
| K24 | 2027-01-08 | Add the native Grind view | WP4 | P1 | M | `K15` |
| K25 | 2027-01-09 | Add native reveal and craft overlays | WP3 | P0 | M | `K03` |
| K26 | 2027-01-10 | Add native dock, snapping, sound, snooze and lock settings | WP3 | P1 | M | `K25` |
| K27 | 2027-01-11 | Run the shell DPI, multi-monitor and tray-restart matrix | WP3 | P1 | M | `K25`, `K26` |
| K28 | 2027-01-12 | Unify the planner-state loader and view contracts | WP4 | P0 | S | `K15`, `K21`, `K24` |
| K29 | 2027-01-13 | Run the full automated RC gate and package self-check | WP7 | P0 | M | `K07`, `K14`, `K28` |
| K30 | 2027-01-14 | Rehearse the RC1 cutover and sync evidence | WP6 | P0 | M | `K29` |

## Next 30 days

### Week 1 (2026-12-16 to 2026-12-22)

- [ ] **K01 · 2026-12-16 · Record planner performance baselines and budgets**
  - Stream `WP7` · priority `P1` · effort `S` · status `ready` · depends on: none
  - Acceptance: Record release timings for loading and painting all eight views on a disposable profile. Add host, load and fixture notes to engine/README.md. Do not add a noisy wall-clock gate.
  - Paths: `engine/crates/vision-ui/src/planner.rs`, `engine/README.md`
- [ ] **K02 · 2026-12-17 · Split planner page models into per-view modules**
  - Stream `WP4` · priority `P0` · effort `M` · status `ready` · depends on: none
  - Acceptance: Move Big Drops, CP, Imperial, Market and Fairy page models behind per-view modules. Keep public behavior and tests unchanged. No view writes a profile.
  - Paths: `engine/crates/vision-ui/src/planner.rs`, `engine/crates/vision-ui/src/planner/`
- [ ] **K03 · 2026-12-18 · Split planner window rendering by view**
  - Stream `WP4` · priority `P0` · effort `M` · status `backlog` · depends on: `K02`
  - Acceptance: Give each view its own paint and input boundary. Keep navigation, focus, DPI and wheel behavior unchanged. Planner geometry and disposable window smoke tests pass.
  - Paths: `engine/crates/vision-ui/src/planner_window.rs`
- [ ] **K04 · 2026-12-19 · Port the tool reader to PP-OCRv6 with bounded escalation**
  - Stream `WP2` · priority `P0` · effort `L` · status `ready` · depends on: none
  - Acceptance: Replace the Tesseract child process in the native tool path with PP-OCRv6 and the explicit Windows OCR escalation. Add deterministic fixtures and unknown-result tests for damaged, ambiguous and full-capacity values.
  - Paths: `engine/crates/vision-readers/`, `engine/crates/vision-ocr/`
- [ ] **K05 · 2026-12-20 · Port the guild quest reader and rollover rules**
  - Stream `WP2` · priority `P0` · effort `L` · status `backlog` · depends on: none
  - Acceptance: Port wrapped heights, separate Daily and Bonus cards, mission identity and confirmed completion rollover. Reject ambiguous fractions instead of borrowing a personal quest value.
  - Paths: `engine/crates/vision-readers/`, `engine/crates/vision-receipt/`
- [ ] **K06 · 2026-12-21 · Port CP HUD and gear/tooltip sweep readers**
  - Stream `WP2` · priority `P0` · effort `L` · status `backlog` · depends on: `K04`
  - Acceptance: Port two-pass CP agreement and bounded gear/tooltip sweep jobs. Cancel work on Lite Use and keep every damaged or missing read unknown.
  - Paths: `engine/crates/vision-readers/`, `engine/crates/vision-ocr/`
- [ ] **K07 · 2026-12-22 · Remove Tesseract from the packaged runtime path**
  - Stream `WP2` · priority `P1` · effort `M` · status `backlog` · depends on: `K04`, `K05`, `K06`
  - Acceptance: Keep Tesseract only as a development and CI test oracle. The packaged runtime must contain no Tesseract dependency, Python interpreter or personal capture. Missing models show an explicit unavailable state.
  - Paths: `engine/crates/vision-cli/`, `scripts/build_windows.py`, `scripts/check_windows.py`

### Week 2 (2026-12-23 to 2026-12-29)

- [ ] **K08 · 2026-12-23 · Create the vision-app crate for lifecycle and scheduling**
  - Stream `WP5` · priority `P0` · effort `M` · status `backlog` · depends on: none
  - Acceptance: Move lifecycle, worker ownership, scheduling and shutdown out of the CLI entry. Keep vision-cli as argument parsing and one call into vision-app. Existing lifecycle tests pass.
  - Paths: `engine/crates/vision-app/`, `engine/crates/vision-cli/src/main.rs`
- [ ] **K09 · 2026-12-24 · Route desktop and app commands through vision-app**
  - Stream `WP5` · priority `P0` · effort `M` · status `backlog` · depends on: `K08`
  - Acceptance: Wire vision desktop, vision app and vision bridge through vision-app. Keep error messages, exit codes and the single profile lock contract unchanged.
  - Paths: `engine/crates/vision-app/`, `engine/crates/vision-cli/src/main.rs`
- [ ] **K10 · 2026-12-25 · Add an in-flight request and SSE shutdown lifecycle test**
  - Stream `WP5` · priority `P1` · effort `S` · status `backlog` · depends on: `K09`
  - Acceptance: Prove clean shutdown while an HTTP request or SSE stream is active. The process exits without a hang and releases the profile lock for the next owner.
  - Paths: `engine/crates/vision-cli/tests/lifecycle.rs`, `engine/crates/vision-bridge/`
- [ ] **K11 · 2026-12-26 · Expose bounded background task status**
  - Stream `WP5` · priority `P1` · effort `S` · status `backlog` · depends on: `K08`
  - Acceptance: Report existing worker state through the status snapshot without a new polling loop. Idle and hidden states show no capture or OCR work.
  - Paths: `engine/crates/vision-app/`, `engine/crates/vision-bridge/`
- [ ] **K12 · 2026-12-27 · Prove open-in-place profile migration on a copy**
  - Stream `WP6` · priority `P0` · effort `M` · status `backlog` · depends on: `K09`
  - Acceptance: Use a copied profile only. Verify the pre-write backup, additive migrations, failed-write restore and unchanged history. Never touch a live profile in tests.
  - Paths: `engine/crates/vision-store/`, `engine/crates/vision-cli/`
- [ ] **K13 · 2026-12-28 · Define the vision-legacy rollback entry**
  - Stream `WP6` · priority `P1` · effort `S` · status `backlog` · depends on: `K12`
  - Acceptance: Document and smoke-test the vision-legacy rollback path for one release. Rollback opens the same profile without overwriting published packages or user history.
  - Paths: `engine/crates/vision-cli/`, `docs/handbook/14-release.md`
- [ ] **K14 · 2026-12-29 · Add the package manifest and pinned-asset gate**
  - Stream `WP6` · priority `P0` · effort `M` · status `backlog` · depends on: `K13`
  - Acceptance: Validate the model, dictionary, ONNX Runtime DLL, licence notices and source manifest. Reject missing or extra runtime files and never overwrite an existing package version.
  - Paths: `scripts/build_windows.py`, `scripts/check_windows.py`, `scripts/package_release.py`

### Week 3 (2026-12-30 to 2027-01-05)

- [ ] **K15 · 2026-12-30 · Add the native Home overview view**
  - Stream `WP4` · priority `P0` · effort `M` · status `backlog` · depends on: `K02`, `K03`
  - Acceptance: Show a read-only Home snapshot with totals, reader health and recent sessions. Missing data stays explicit and no paint or input handler reads SQLite.
  - Paths: `engine/crates/vision-ui/src/`, `engine/crates/vision-cli/src/planner.rs`
- [ ] **K16 · 2026-12-31 · Add the native Command Center view**
  - Stream `WP4` · priority `P0` · effort `M` · status `backlog` · depends on: `K15`
  - Acceptance: Show today, 14-day trend, hourly heat, streaks, goals and recent sessions. Match the Python analytics projection with a golden fixture and keep tables bounded.
  - Paths: `engine/crates/vision-ui/src/`, `engine/crates/vision-planners/src/`
- [ ] **K17 · 2027-01-01 · Add the native Sessions, Insights and History view**
  - Stream `WP4` · priority `P0` · effort `M` · status `backlog` · depends on: `K15`
  - Acceptance: Show recorded loot, grind history, session details and CSV or report export. Keep large histories lazy and bounded; absent values stay unknown.
  - Paths: `engine/crates/vision-ui/src/`, `engine/crates/vision-planners/src/`
- [ ] **K18 · 2027-01-02 · Add the native Capture and OCR diagnostics view**
  - Stream `WP4` · priority `P1` · effort `M` · status `backlog` · depends on: `K15`
  - Acceptance: Show reader preview, uncertain observations and saved local diagnostics read-only. The view never starts OCR from paint or input handlers.
  - Paths: `engine/crates/vision-ui/src/`, `engine/crates/vision-cli/src/planner.rs`
- [ ] **K19 · 2027-01-03 · Add the native Screenshot Lab view**
  - Stream `WP4` · priority `P1` · effort `S` · status `backlog` · depends on: `K18`
  - Acceptance: Load bounded local images, require review before import and release image memory on close. Damaged images show an error, not a blank capture.
  - Paths: `engine/crates/vision-ui/src/`, `engine/crates/vision-cli/src/`
- [ ] **K20 · 2027-01-04 · Add the native inventory reader view**
  - Stream `WP4` · priority `P1` · effort `M` · status `backlog` · depends on: `K18`
  - Acceptance: Import visible inventory or storage rows only after review. Unseen items are unknown, not zero stock, and imports stay separate from accepted loot.
  - Paths: `engine/crates/vision-ui/src/`, `engine/crates/vision-planners/src/`
- [ ] **K21 · 2027-01-05 · Add Craft suite 1: recipe planner and chain simulator**
  - Stream `WP4` · priority `P0` · effort `L` · status `backlog` · depends on: `K02`, `K03`
  - Acceptance: Port recipe planning and starting-stock simulation with golden parity against the shipped Python and JavaScript rules. Unknown prices and cycle guards stay explicit; charts are lazy.
  - Paths: `engine/crates/vision-ui/src/`, `engine/crates/vision-planners/src/`

### Week 4 (2027-01-06 to 2027-01-12)

- [ ] **K22 · 2027-01-06 · Add Craft suite 2: production line and weight planner**
  - Stream `WP4` · priority `P0` · effort `L` · status `backlog` · depends on: `K21`
  - Acceptance: Port production workshop, ordered line and weight packing. Keep starting stock isolated and preserve unknown-item and slot-limit states.
  - Paths: `engine/crates/vision-ui/src/`, `engine/crates/vision-planners/src/`
- [ ] **K23 · 2027-01-07 · Add Craft suite 3: economy, timers and craft tracking**
  - Stream `WP4` · priority `P0` · effort `M` · status `backlog` · depends on: `K21`
  - Acceptance: Port economy views, timer linkage and craft tracking. Unknown prices stay unknown, charts are lazy, and a timer action never sends game input.
  - Paths: `engine/crates/vision-ui/src/`, `engine/crates/vision-planners/src/`
- [ ] **K24 · 2027-01-08 · Add the native Grind view**
  - Stream `WP4` · priority `P1` · effort `M` · status `backlog` · depends on: `K15`
  - Acceptance: Show grind sessions, spots, goals and snapshot controls with Python parity fixtures. Pauses and capture gaps stay excluded from rates.
  - Paths: `engine/crates/vision-ui/src/`, `engine/crates/vision-planners/src/`
- [ ] **K25 · 2027-01-09 · Add native reveal and craft overlays**
  - Stream `WP3` · priority `P0` · effort `M` · status `backlog` · depends on: `K03`
  - Acceptance: Render reveal and craft overlays from host snapshots on the UI thread. Paint and input handlers never start OCR or capture. Add geometry and focus tests.
  - Paths: `engine/crates/vision-ui/src/`
- [ ] **K26 · 2027-01-10 · Add native dock, snapping, sound, snooze and lock settings**
  - Stream `WP3` · priority `P1` · effort `M` · status `backlog` · depends on: `K25`
  - Acceptance: Port the remaining shell preferences with bounded atomic settings. Preserve keyboard focus restoration and optional behavior; disabled options stay visibly off.
  - Paths: `engine/crates/vision-ui/src/`
- [ ] **K27 · 2027-01-11 · Run the shell DPI, multi-monitor and tray-restart matrix**
  - Stream `WP3` · priority `P1` · effort `M` · status `backlog` · depends on: `K25`, `K26`
  - Acceptance: Verify synthetic-window geometry, DPI scaling, multi-monitor movement and Explorer tray restart. Record limits and do not claim live-game layout acceptance.
  - Paths: `engine/crates/vision-ui/src/`, `docs/handbook/37-native-planner.md`
- [ ] **K28 · 2027-01-12 · Unify the planner-state loader and view contracts**
  - Stream `WP4` · priority `P0` · effort `S` · status `backlog` · depends on: `K15`, `K21`, `K24`
  - Acceptance: Use one planner-state loader and shared unknown-state contract across all views. Malformed state fails visibly, no view writes the profile, and duplicate loaders are removed.
  - Paths: `engine/crates/vision-cli/src/planner.rs`, `engine/crates/vision-planners/src/native_state.rs`

### Week 5 (2027-01-13 to 2027-01-14)

- [ ] **K29 · 2027-01-13 · Run the full automated RC gate and package self-check**
  - Stream `WP7` · priority `P0` · effort `M` · status `backlog` · depends on: `K07`, `K14`, `K28`
  - Acceptance: Run python dev.py check, cargo test --workspace, clippy with warnings denied, local-model ignored tests and the extracted package self-check on a disposable profile. Record host, load and results.
  - Paths: `engine/README.md`, `docs/ACTIVE-TASKS.md`
- [ ] **K30 · 2027-01-14 · Rehearse the RC1 cutover and sync evidence**
  - Stream `WP6` · priority `P0` · effort `M` · status `backlog` · depends on: `K29`
  - Acceptance: Build a candidate package from a versioned tag, verify vision-legacy rollback on a copied profile and update the evidence log and board. Do not claim RC1 cutover until the human-only gates pass.
  - Paths: `docs/V2-SPEC.md`, `docs/ACTIVE-TASKS.md`, `docs/kanban.json`

## Human-only gates

These gates need a person or private data. They are not agent tasks and do not block code work unless a card lists them.

| ID | Gate | Owner | Blocks | Acceptance |
| --- | --- | --- | --- | --- |
| H01 | 300+ labelled loot holdout | human with private frames | WP1 accuracy claim, K29, K30 | Review private labelled frames and record recall, precision, abstentions and host/model/version. No accuracy claim before this. |
| H02 | Live BDO acceptance | human with the game client | WP1 tier-2, WP2 readers, WP3 layout, WP5 readers, K30 | Check verified visibility, UI scale, overlap, camera movement, refills, quest rollover and actual capture on the live client. Automated tests do not replace this. |
| H03 | Code signing certificate | human release owner | Signed release packaging | Provide a real certificate if a signed package is wanted. Do not describe an unsigned package as signed. |

## Agent-readable board

The JSON block below is generated from `docs/kanban.json` and contains the same board. Agents may parse this block or the canonical file. Keep both in sync by editing only `docs/kanban.json` and running `python dev.py kanban`.

```json
{
  "schema": 1,
  "title": "BDO Vision 2.0 Kanban",
  "updated": "2026-12-15",
  "horizon": {
    "start": "2026-12-16",
    "end": "2027-01-14",
    "days": 30
  },
  "wip_limits": {
    "ready": 3,
    "in_progress": 3,
    "review": 3
  },
  "workflow": [
    "backlog",
    "ready",
    "in_progress",
    "review",
    "done",
    "blocked"
  ],
  "done": [
    {
      "id": "D01",
      "title": "Native Gear Studio planner view",
      "completed": "2026-12-15",
      "stream": "WP4",
      "evidence": "Gear page model, seven-view rail, mixed valid/invalid build guard and disposable-profile window test."
    },
    {
      "id": "D02",
      "title": "Native Workerman planner view",
      "completed": "2026-12-15",
      "stream": "WP4",
      "evidence": "Cached reference model, unknown-state errors, detail scrolling and disposable-profile window test."
    },
    {
      "id": "D03",
      "title": "WP5 real-process lifecycle tests",
      "completed": "2026-12-15",
      "stream": "WP5",
      "evidence": "Four tests cover lock ownership while listening, second-owner refusal, clean exit, killed owner and failed start."
    },
    {
      "id": "D04",
      "title": "Planner and Workerman performance polish",
      "completed": "2026-12-15",
      "stream": "WP4/WP7",
      "evidence": "Shared Workerman quote index and CP completion context, compact job summary without chart data, typed rows, one typed modeled-job builder for summary and full bridge response, cached CP catalog and curve, and malformed planner-state errors for Imperial with parity tests."
    },
    {
      "id": "D05",
      "title": "Kanban board system and 30-day plan",
      "completed": "2026-12-15",
      "stream": "WP7",
      "evidence": "Canonical docs/kanban.json, generated human and agent sections in docs/KANBAN.md, and validation in dev.py check and CI."
    },
    {
      "id": "D06",
      "title": "Reliable startup backup refresh for same-size database writes",
      "completed": "2026-12-15",
      "stream": "WP5",
      "evidence": "The startup backup signature includes the SQLite header change counter, so a same-size write inside one timestamp tick still triggers a fresh verified backup. The hardening regression passes."
    },
    {
      "id": "D07",
      "title": "Native Home planner view",
      "completed": "2026-12-15",
      "stream": "WP4",
      "evidence": "Read-only Home snapshot with accepted totals, derived milestones, saved daily goal, recent sessions and saved reader settings; live reader health is labeled as not persisted, missing data stays explicit, no paint or input handler reads SQLite, and a disposable-profile window smoke test checks the page without writes."
    }
  ],
  "tasks": [
    {
      "id": "K01",
      "title": "Record planner performance baselines and budgets",
      "date": "2026-12-16",
      "stream": "WP7",
      "priority": "P1",
      "effort": "S",
      "status": "ready",
      "depends_on": [],
      "paths": [
        "engine/crates/vision-ui/src/planner.rs",
        "engine/README.md"
      ],
      "acceptance": "Record release timings for loading and painting all eight views on a disposable profile. Add host, load and fixture notes to engine/README.md. Do not add a noisy wall-clock gate."
    },
    {
      "id": "K02",
      "title": "Split planner page models into per-view modules",
      "date": "2026-12-17",
      "stream": "WP4",
      "priority": "P0",
      "effort": "M",
      "status": "ready",
      "depends_on": [],
      "paths": [
        "engine/crates/vision-ui/src/planner.rs",
        "engine/crates/vision-ui/src/planner/"
      ],
      "acceptance": "Move Big Drops, CP, Imperial, Market and Fairy page models behind per-view modules. Keep public behavior and tests unchanged. No view writes a profile."
    },
    {
      "id": "K03",
      "title": "Split planner window rendering by view",
      "date": "2026-12-18",
      "stream": "WP4",
      "priority": "P0",
      "effort": "M",
      "status": "backlog",
      "depends_on": [
        "K02"
      ],
      "paths": [
        "engine/crates/vision-ui/src/planner_window.rs"
      ],
      "acceptance": "Give each view its own paint and input boundary. Keep navigation, focus, DPI and wheel behavior unchanged. Planner geometry and disposable window smoke tests pass."
    },
    {
      "id": "K04",
      "title": "Port the tool reader to PP-OCRv6 with bounded escalation",
      "date": "2026-12-19",
      "stream": "WP2",
      "priority": "P0",
      "effort": "L",
      "status": "ready",
      "depends_on": [],
      "paths": [
        "engine/crates/vision-readers/",
        "engine/crates/vision-ocr/"
      ],
      "acceptance": "Replace the Tesseract child process in the native tool path with PP-OCRv6 and the explicit Windows OCR escalation. Add deterministic fixtures and unknown-result tests for damaged, ambiguous and full-capacity values."
    },
    {
      "id": "K05",
      "title": "Port the guild quest reader and rollover rules",
      "date": "2026-12-20",
      "stream": "WP2",
      "priority": "P0",
      "effort": "L",
      "status": "backlog",
      "depends_on": [],
      "paths": [
        "engine/crates/vision-readers/",
        "engine/crates/vision-receipt/"
      ],
      "acceptance": "Port wrapped heights, separate Daily and Bonus cards, mission identity and confirmed completion rollover. Reject ambiguous fractions instead of borrowing a personal quest value."
    },
    {
      "id": "K06",
      "title": "Port CP HUD and gear/tooltip sweep readers",
      "date": "2026-12-21",
      "stream": "WP2",
      "priority": "P0",
      "effort": "L",
      "status": "backlog",
      "depends_on": [
        "K04"
      ],
      "paths": [
        "engine/crates/vision-readers/",
        "engine/crates/vision-ocr/"
      ],
      "acceptance": "Port two-pass CP agreement and bounded gear/tooltip sweep jobs. Cancel work on Lite Use and keep every damaged or missing read unknown."
    },
    {
      "id": "K07",
      "title": "Remove Tesseract from the packaged runtime path",
      "date": "2026-12-22",
      "stream": "WP2",
      "priority": "P1",
      "effort": "M",
      "status": "backlog",
      "depends_on": [
        "K04",
        "K05",
        "K06"
      ],
      "paths": [
        "engine/crates/vision-cli/",
        "scripts/build_windows.py",
        "scripts/check_windows.py"
      ],
      "acceptance": "Keep Tesseract only as a development and CI test oracle. The packaged runtime must contain no Tesseract dependency, Python interpreter or personal capture. Missing models show an explicit unavailable state."
    },
    {
      "id": "K08",
      "title": "Create the vision-app crate for lifecycle and scheduling",
      "date": "2026-12-23",
      "stream": "WP5",
      "priority": "P0",
      "effort": "M",
      "status": "backlog",
      "depends_on": [],
      "paths": [
        "engine/crates/vision-app/",
        "engine/crates/vision-cli/src/main.rs"
      ],
      "acceptance": "Move lifecycle, worker ownership, scheduling and shutdown out of the CLI entry. Keep vision-cli as argument parsing and one call into vision-app. Existing lifecycle tests pass."
    },
    {
      "id": "K09",
      "title": "Route desktop and app commands through vision-app",
      "date": "2026-12-24",
      "stream": "WP5",
      "priority": "P0",
      "effort": "M",
      "status": "backlog",
      "depends_on": [
        "K08"
      ],
      "paths": [
        "engine/crates/vision-app/",
        "engine/crates/vision-cli/src/main.rs"
      ],
      "acceptance": "Wire vision desktop, vision app and vision bridge through vision-app. Keep error messages, exit codes and the single profile lock contract unchanged."
    },
    {
      "id": "K10",
      "title": "Add an in-flight request and SSE shutdown lifecycle test",
      "date": "2026-12-25",
      "stream": "WP5",
      "priority": "P1",
      "effort": "S",
      "status": "backlog",
      "depends_on": [
        "K09"
      ],
      "paths": [
        "engine/crates/vision-cli/tests/lifecycle.rs",
        "engine/crates/vision-bridge/"
      ],
      "acceptance": "Prove clean shutdown while an HTTP request or SSE stream is active. The process exits without a hang and releases the profile lock for the next owner."
    },
    {
      "id": "K11",
      "title": "Expose bounded background task status",
      "date": "2026-12-26",
      "stream": "WP5",
      "priority": "P1",
      "effort": "S",
      "status": "backlog",
      "depends_on": [
        "K08"
      ],
      "paths": [
        "engine/crates/vision-app/",
        "engine/crates/vision-bridge/"
      ],
      "acceptance": "Report existing worker state through the status snapshot without a new polling loop. Idle and hidden states show no capture or OCR work."
    },
    {
      "id": "K12",
      "title": "Prove open-in-place profile migration on a copy",
      "date": "2026-12-27",
      "stream": "WP6",
      "priority": "P0",
      "effort": "M",
      "status": "backlog",
      "depends_on": [
        "K09"
      ],
      "paths": [
        "engine/crates/vision-store/",
        "engine/crates/vision-cli/"
      ],
      "acceptance": "Use a copied profile only. Verify the pre-write backup, additive migrations, failed-write restore and unchanged history. Never touch a live profile in tests."
    },
    {
      "id": "K13",
      "title": "Define the vision-legacy rollback entry",
      "date": "2026-12-28",
      "stream": "WP6",
      "priority": "P1",
      "effort": "S",
      "status": "backlog",
      "depends_on": [
        "K12"
      ],
      "paths": [
        "engine/crates/vision-cli/",
        "docs/handbook/14-release.md"
      ],
      "acceptance": "Document and smoke-test the vision-legacy rollback path for one release. Rollback opens the same profile without overwriting published packages or user history."
    },
    {
      "id": "K14",
      "title": "Add the package manifest and pinned-asset gate",
      "date": "2026-12-29",
      "stream": "WP6",
      "priority": "P0",
      "effort": "M",
      "status": "backlog",
      "depends_on": [
        "K13"
      ],
      "paths": [
        "scripts/build_windows.py",
        "scripts/check_windows.py",
        "scripts/package_release.py"
      ],
      "acceptance": "Validate the model, dictionary, ONNX Runtime DLL, licence notices and source manifest. Reject missing or extra runtime files and never overwrite an existing package version."
    },
    {
      "id": "K15",
      "title": "Add the native Home overview view",
      "date": "2026-12-30",
      "stream": "WP4",
      "priority": "P0",
      "effort": "M",
      "status": "backlog",
      "depends_on": [
        "K02",
        "K03"
      ],
      "paths": [
        "engine/crates/vision-ui/src/",
        "engine/crates/vision-cli/src/planner.rs"
      ],
      "acceptance": "Show a read-only Home snapshot with totals, reader health and recent sessions. Missing data stays explicit and no paint or input handler reads SQLite."
    },
    {
      "id": "K16",
      "title": "Add the native Command Center view",
      "date": "2026-12-31",
      "stream": "WP4",
      "priority": "P0",
      "effort": "M",
      "status": "backlog",
      "depends_on": [
        "K15"
      ],
      "paths": [
        "engine/crates/vision-ui/src/",
        "engine/crates/vision-planners/src/"
      ],
      "acceptance": "Show today, 14-day trend, hourly heat, streaks, goals and recent sessions. Match the Python analytics projection with a golden fixture and keep tables bounded."
    },
    {
      "id": "K17",
      "title": "Add the native Sessions, Insights and History view",
      "date": "2027-01-01",
      "stream": "WP4",
      "priority": "P0",
      "effort": "M",
      "status": "backlog",
      "depends_on": [
        "K15"
      ],
      "paths": [
        "engine/crates/vision-ui/src/",
        "engine/crates/vision-planners/src/"
      ],
      "acceptance": "Show recorded loot, grind history, session details and CSV or report export. Keep large histories lazy and bounded; absent values stay unknown."
    },
    {
      "id": "K18",
      "title": "Add the native Capture and OCR diagnostics view",
      "date": "2027-01-02",
      "stream": "WP4",
      "priority": "P1",
      "effort": "M",
      "status": "backlog",
      "depends_on": [
        "K15"
      ],
      "paths": [
        "engine/crates/vision-ui/src/",
        "engine/crates/vision-cli/src/planner.rs"
      ],
      "acceptance": "Show reader preview, uncertain observations and saved local diagnostics read-only. The view never starts OCR from paint or input handlers."
    },
    {
      "id": "K19",
      "title": "Add the native Screenshot Lab view",
      "date": "2027-01-03",
      "stream": "WP4",
      "priority": "P1",
      "effort": "S",
      "status": "backlog",
      "depends_on": [
        "K18"
      ],
      "paths": [
        "engine/crates/vision-ui/src/",
        "engine/crates/vision-cli/src/"
      ],
      "acceptance": "Load bounded local images, require review before import and release image memory on close. Damaged images show an error, not a blank capture."
    },
    {
      "id": "K20",
      "title": "Add the native inventory reader view",
      "date": "2027-01-04",
      "stream": "WP4",
      "priority": "P1",
      "effort": "M",
      "status": "backlog",
      "depends_on": [
        "K18"
      ],
      "paths": [
        "engine/crates/vision-ui/src/",
        "engine/crates/vision-planners/src/"
      ],
      "acceptance": "Import visible inventory or storage rows only after review. Unseen items are unknown, not zero stock, and imports stay separate from accepted loot."
    },
    {
      "id": "K21",
      "title": "Add Craft suite 1: recipe planner and chain simulator",
      "date": "2027-01-05",
      "stream": "WP4",
      "priority": "P0",
      "effort": "L",
      "status": "backlog",
      "depends_on": [
        "K02",
        "K03"
      ],
      "paths": [
        "engine/crates/vision-ui/src/",
        "engine/crates/vision-planners/src/"
      ],
      "acceptance": "Port recipe planning and starting-stock simulation with golden parity against the shipped Python and JavaScript rules. Unknown prices and cycle guards stay explicit; charts are lazy."
    },
    {
      "id": "K22",
      "title": "Add Craft suite 2: production line and weight planner",
      "date": "2027-01-06",
      "stream": "WP4",
      "priority": "P0",
      "effort": "L",
      "status": "backlog",
      "depends_on": [
        "K21"
      ],
      "paths": [
        "engine/crates/vision-ui/src/",
        "engine/crates/vision-planners/src/"
      ],
      "acceptance": "Port production workshop, ordered line and weight packing. Keep starting stock isolated and preserve unknown-item and slot-limit states."
    },
    {
      "id": "K23",
      "title": "Add Craft suite 3: economy, timers and craft tracking",
      "date": "2027-01-07",
      "stream": "WP4",
      "priority": "P0",
      "effort": "M",
      "status": "backlog",
      "depends_on": [
        "K21"
      ],
      "paths": [
        "engine/crates/vision-ui/src/",
        "engine/crates/vision-planners/src/"
      ],
      "acceptance": "Port economy views, timer linkage and craft tracking. Unknown prices stay unknown, charts are lazy, and a timer action never sends game input."
    },
    {
      "id": "K24",
      "title": "Add the native Grind view",
      "date": "2027-01-08",
      "stream": "WP4",
      "priority": "P1",
      "effort": "M",
      "status": "backlog",
      "depends_on": [
        "K15"
      ],
      "paths": [
        "engine/crates/vision-ui/src/",
        "engine/crates/vision-planners/src/"
      ],
      "acceptance": "Show grind sessions, spots, goals and snapshot controls with Python parity fixtures. Pauses and capture gaps stay excluded from rates."
    },
    {
      "id": "K25",
      "title": "Add native reveal and craft overlays",
      "date": "2027-01-09",
      "stream": "WP3",
      "priority": "P0",
      "effort": "M",
      "status": "backlog",
      "depends_on": [
        "K03"
      ],
      "paths": [
        "engine/crates/vision-ui/src/"
      ],
      "acceptance": "Render reveal and craft overlays from host snapshots on the UI thread. Paint and input handlers never start OCR or capture. Add geometry and focus tests."
    },
    {
      "id": "K26",
      "title": "Add native dock, snapping, sound, snooze and lock settings",
      "date": "2027-01-10",
      "stream": "WP3",
      "priority": "P1",
      "effort": "M",
      "status": "backlog",
      "depends_on": [
        "K25"
      ],
      "paths": [
        "engine/crates/vision-ui/src/"
      ],
      "acceptance": "Port the remaining shell preferences with bounded atomic settings. Preserve keyboard focus restoration and optional behavior; disabled options stay visibly off."
    },
    {
      "id": "K27",
      "title": "Run the shell DPI, multi-monitor and tray-restart matrix",
      "date": "2027-01-11",
      "stream": "WP3",
      "priority": "P1",
      "effort": "M",
      "status": "backlog",
      "depends_on": [
        "K25",
        "K26"
      ],
      "paths": [
        "engine/crates/vision-ui/src/",
        "docs/handbook/37-native-planner.md"
      ],
      "acceptance": "Verify synthetic-window geometry, DPI scaling, multi-monitor movement and Explorer tray restart. Record limits and do not claim live-game layout acceptance."
    },
    {
      "id": "K28",
      "title": "Unify the planner-state loader and view contracts",
      "date": "2027-01-12",
      "stream": "WP4",
      "priority": "P0",
      "effort": "S",
      "status": "backlog",
      "depends_on": [
        "K15",
        "K21",
        "K24"
      ],
      "paths": [
        "engine/crates/vision-cli/src/planner.rs",
        "engine/crates/vision-planners/src/native_state.rs"
      ],
      "acceptance": "Use one planner-state loader and shared unknown-state contract across all views. Malformed state fails visibly, no view writes the profile, and duplicate loaders are removed."
    },
    {
      "id": "K29",
      "title": "Run the full automated RC gate and package self-check",
      "date": "2027-01-13",
      "stream": "WP7",
      "priority": "P0",
      "effort": "M",
      "status": "backlog",
      "depends_on": [
        "K07",
        "K14",
        "K28"
      ],
      "paths": [
        "engine/README.md",
        "docs/ACTIVE-TASKS.md"
      ],
      "acceptance": "Run python dev.py check, cargo test --workspace, clippy with warnings denied, local-model ignored tests and the extracted package self-check on a disposable profile. Record host, load and results."
    },
    {
      "id": "K30",
      "title": "Rehearse the RC1 cutover and sync evidence",
      "date": "2027-01-14",
      "stream": "WP6",
      "priority": "P0",
      "effort": "M",
      "status": "backlog",
      "depends_on": [
        "K29"
      ],
      "paths": [
        "docs/V2-SPEC.md",
        "docs/ACTIVE-TASKS.md",
        "docs/kanban.json"
      ],
      "acceptance": "Build a candidate package from a versioned tag, verify vision-legacy rollback on a copied profile and update the evidence log and board. Do not claim RC1 cutover until the human-only gates pass."
    }
  ],
  "human_gates": [
    {
      "id": "H01",
      "title": "300+ labelled loot holdout",
      "owner": "human with private frames",
      "blocks": "WP1 accuracy claim, K29, K30",
      "acceptance": "Review private labelled frames and record recall, precision, abstentions and host/model/version. No accuracy claim before this."
    },
    {
      "id": "H02",
      "title": "Live BDO acceptance",
      "owner": "human with the game client",
      "blocks": "WP1 tier-2, WP2 readers, WP3 layout, WP5 readers, K30",
      "acceptance": "Check verified visibility, UI scale, overlap, camera movement, refills, quest rollover and actual capture on the live client. Automated tests do not replace this."
    },
    {
      "id": "H03",
      "title": "Code signing certificate",
      "owner": "human release owner",
      "blocks": "Signed release packaging",
      "acceptance": "Provide a real certificate if a signed package is wanted. Do not describe an unsigned package as signed."
    }
  ]
}
```
