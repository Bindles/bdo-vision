# 2.0 engine (P1 preview) — December 15, 2026

The build-ready 2.0 scope and release gates are in [V2-SPEC.md](V2-SPEC.md).
The current execution board and 30-day plan are in [KANBAN.md](KANBAN.md)
(generated from `docs/kanban.json`); this file keeps the long evidence log.

- [x] One batched recognition per dirty row; a batch must decode exactly the
  same text as single-row calls, and `vision bench` fails otherwise.
- [x] Still frames no longer resize or copy rows: fingerprints come from the
  source pixels and a whole-scan memo returns before the parser, so a still
  frame costs **0.013 ms** in `bench` and **0.02 ms** in `replay` (0.091/0.39 ms
  before the 9 Dec pass).
- [x] `vision replay` reports p50/p95/p99 frame latency, abstentions, black
  frames and peak private memory, with one-object `--json` output.
- [x] `vision bench` measures model load, one row, a batch, cold/still/one-new
  frames and memory before and after the first inference.
- [x] Engine 0.2.0; 513 Rust tests passed with 0 failed modules and 8 ignored
  local-asset/desktop tests; clippy is clean with warnings denied; `--rows` is bounded to
  1–64 before any allocation and rechecked after a saved-layout move, so a
  too-large value is a clear error instead of a zero-height band or a panic. The
  recognizer caps each batch at three rows internally.
- [x] Speed pass: release `opt-level=3`, a two-pass CTC argmax and table-driven
  RGB→CHW normalization. Cold six-row frame 35.5 → 31.6 ms, one row 6.5 → 5.9
  ms, `replay` mean 14.4 → 11.9 ms; batch/single text equality is unchanged. The
  table, host-load caveat and binary size are in `engine/README.md`.
- [x] Still-frame pass (9 Dec): whole-scan memo, in-place row fingerprints,
  cached parse/catalog results, ink-band reuse and a four-wide CTC argmax cut a
  still `replay` frame 0.39 → 0.02 ms (≈19x) and a still ink frame 0.48–0.50 →
  0.02–0.03 ms (≈20x). Events, OCR passes
  and decoded text are identical; the CP fixture still reads 490 CP / 88.0 %.
  One-row and cold frames are unchanged: the ONNX graph is the floor.
- [x] Memory option: `vision bench --no-arena` and `--low-memory` on the app
  surfaces cut steady private memory 112 → 45 MB (−60 %) for about 40 % more
  per-row time. Peak private falls 24 %. The fast path stays the default.
- [x] P7 domain rules pass (9 Dec): Big Drops catalog/classify/heat/journal,
  Fairy Codex exact matching and receipts, Imperial box comparison against a
  compact Python-generated golden fixture (regenerate with
  `python engine/tools/imperial_golden.py`), and gear/craft/CP browser-state
  import.
  Shell hotkeys are configurable with per-action fallback. Workspace gate:
  513 Rust tests passed, 8 ignored local-asset/desktop tests.
- [x] P7-0 native planner host (`vision planner`): one shared Win32 host with
  navigation, table, detail rail, focus/DPI handling and a bounded loader
  thread. Its first and default view is the read-only Home snapshot; Big Drops
  is the read-only journal from the shared `vision_planners::profile`
  projection. A missing ledger or broken quote cache is unavailable, not zero.
  A disposable-profile window smoke test passes; the remaining planner views
  (Command Center, Sessions/Insights/History, Capture/OCR diagnostics,
  Screenshot Lab, inventory, Craft and Grind), the shell overlays and the P6
  cutover remain open.
- [x] P7 native Home view: the **Home** rail entry in `vision planner` is the
  first and default view. It reads one read-only snapshot from the existing
  profile ledger and `settings.json` through `vision_planners::home`; paint and
  input handlers only read the loaded page. Three cards show today's units,
  lifetime units and the saved daily goal (default 1,000 with an explicit note
  when unsaved or missing; an invalid goal stays unknown). The table lists up
  to five recent Grinding/Treasure hunt sessions with observed time and units,
  and the scrollable detail rail shows goal progress, derived lifetime
  milestones at 100 / 1,000 / 10,000 / 100,000 / 1,000,000 units (display only;
  no `platform_achievements` write), the selected session, saved reader health,
  last accepted loot, uncertain observation count and saved capture clock. A
  missing ledger, missing settings, invalid settings, partial ledger or missing
  insights schema stays explicit; totals are not zero-filled. Partial-ledger
  activity fields read as unknown, and saved reader keys are labelled as saved
  settings with a Lite Use/detailed-craft conflict warning. Live Python capture
  health is not persisted. Home painting, table, detail and wheel routing live
  in `planner_window/home.rs`. Six snapshot tests, six page-model tests, source
  tests and a disposable-profile window smoke test cover the totals, goal,
  sessions, reader state, missing data, no reward table and no created or
  changed files. The page was not visually reviewed; layout
  is covered by geometry tests.
- [x] P7 native Workerman view: the **Workerman** rail entry in `vision planner`
  reads the cached `<profile>/workerman-reference.json`, the imported CP plan
  and exact cached quotes through `vision_planners::workerman`. It shows job,
  town, connection CP, modeled net per day, required CP, minimum target,
  investment, payback and output yields. A missing cache, missing CP plan,
  missing quote or invalid value stays visibly unknown, never zero. The view
  never fetches the network, writes the profile, captures pixels or runs OCR.
  An unreadable planner state makes the page unavailable; a malformed or
  out-of-range CP plan shows an invalid-plan error instead of using defaults,
  and long output lists scroll in the detail rail with a line counter. Pure
  page tests, six source tests and a disposable-profile window smoke test cover
  the ready, missing and invalid states; the layout was not visually reviewed
  at other DPI sizes.
- [x] P7 planner performance polish: one Workerman refresh now builds the quote
  index and CP completion plan once, uses a compact job summary that skips the
  unused bridge payback timeline and builds typed rows without a JSON
  round-trip. The CP view caches its catalog products and exchange curve per
  process. The Imperial view now reports an unreadable planner state instead of
  silently ranking with missing CP, and the Gear view rejects a mixed valid and
  invalid build list. Parity tests compare the compact Workerman summary with
  the full bridge model; page tests cover typed rows, missing values and model
  errors, and window tests check detail scroll clamping.
- [x] P7 browser-state handoff: CP Intelligence exports the six saved planner
  keys as one `bdo-vision-planner-state/v1` file. `vision import-state` also
  accepts a raw key map, a gear build backup and a crafting-plans export, then
  writes a bounded, atomic `<profile>/planner-state.json`. It never opens the
  ledger; malformed values stay absent and an empty import writes nothing. The
  native CP, Imperial, Gear and Workerman views consume this file; the remaining
  native views remain open.
- [x] P7 native CP consumer view: the **CP Intelligence** rail entry in
  `vision planner` reads `<profile>/planner-state.json` on the loader thread. It
  shows the imported CP, progress, target and byproduct counts. A missing count,
  CP or target stays unknown, and the value column always says **Unpriced**
  because the state file has no quote table. The browser's `example: true`
  built-in plan is labelled EXAMPLE, not current CP. The CP read opens no
  ledger, quote cache or network connection. An end-to-end import-to-page test
  and pure view/source tests pass, and an automated window smoke test switches
  to CP and checks the imported target, counts and Unpriced state while the
  profile still holds no ledger. A disposable-profile window capture also
  confirmed the CP page at 1120 × 720. Live BDO and other DPI sizes were not
  reviewed.
- [x] P7-1 native CP inputs: the **CP Intelligence** view edits the target
  (numeric field plus 500/510/525/550/575/600 presets) and the three byproduct
  counts on top of the imported plan. A missing imported count shows `—`; its
  focused draft starts empty. An empty draft stays unknown, not zero. Market
  values stay **Unpriced**. Edits change only the loaded page and are not saved.
  A disposable-profile window smoke test starts from the browser example plan
  with no leaf count, clicks the 510 preset, edits the target and all three
  counts, checks that the example flag clears, compares the original imported
  values with the effective values, presses F5 and checks the imported   values return, and confirms the profile still holds only `planner-state.json`. The
  browser's mixed-byproduct allocation and market-valued route were later
  completed natively on the P7-7 market/prices card; sampled browser parity now
  covers 14 mixed plans.

  Visual review of the new input strip at 1120 × 720 and other DPI sizes remains
  open.
- [x] P7-1 required-quantity table: the CP table now shows OWNED, NEED, BUNDLES,
  SHORT / LEFT and Unpriced VALUE for each product. NEED and BUNDLES come from
  the single-product target route with whole 900-XP bundles; SHORT / LEFT
  compares the owned count with the required items. A missing curve, target,
  batch or count, or a non-900-XP product, shows `—`, never zero. Target and
  count edits update the plan live. Pure tests cover the exact remainder, whole
  bundles, missing counts and curve, and a reached target; the
  disposable-profile window test checks the edited page's required bundles and
  EXP against the CP domain. The mixed-byproduct allocation and quote-backed
  order were later completed on the P7-7 market/prices card; the six-column table
  is not visually reviewed.
- [x] P7-1 target progress and stock cover: the CP form now has a CP progress
  line and thin bar with the exact current/target CP, CP left, required EXP and
  whole bundles. The selected byproduct detail has a stock-cover pie built from
  that row's single-product route: used, short and spare items, with the
  covered share in the centre, rounded down so 100 % never hides a shortage. A
  missing CP, percent, count or plan shows a cause-specific hint or `—`, never a
  zero slice: read-only imported key, missing curve, missing plan or missing
  count. Pure tests cover the progress fraction, the partial stock split and
  each hint; the disposable-profile window test checks the imported and edited
  progress and stock-cover values against the CP domain.
  The form, progress bar and pie are not visually reviewed; layout is covered
  by geometry tests only.
- [x] P7-1 route, stock and payback panels: the selected-row detail now has
  ROUTE, STOCK and PAYBACK panels. ROUTE shows the single-product whole-bundle
  count, item count and exchange EXP; STOCK keeps the USED / SHORT / SPARE pie.
  PAYBACK shows cash value **Unpriced** and says break-even needs a quote table
  and an income plan. No missing price or income becomes zero. Pure tests cover
  the route quantities, the unpriced payback state and the panel fit at
  1024 × 700; a sampled parity test compares route bundles, items and EXP with
  `vision_planners::cp::to_target`. The mixed allocation and quote-backed order
  were completed on P7-7; sampled browser parity now covers 14 mixed plans. The
  panels are not visually reviewed.
- [x] P7-7 mixed CP allocation and quote-backed order: the CP table now fills
  each owned complete-batch VALUE from the local market quote cache, and a
  MIXED PLAN panel spends whole batches from the lowest priced cash value per
  900 EXP first. The plan reads only cached market quote tables with the shipped
  84.5% sale retention, chooses the highest priced exact reward, and rejects
  vendor-only prices. A missing quote shows **Unpriced** and withholds the plan
  cash; unknown stock makes the cost and shortage unknown, not zero; an
  unreadable cache keeps the CP plan visible with prices unknown. PAYBACK shows
  the target-mix opportunity cost and still needs an income plan for break-even.
  Pure tests cover the order, unpriced and unknown states, panel fit and text; a
  source test reads a real quote cache without network access; a sampled test
  matches the CP domain `target_plan` allocation and cost. A 14-sample fixture
  from the shipped browser `cp-engine.js` now compares the full browser target
  plan with the native page's mixed allocation, required bundles, items and
  known cash; missing counts keep cash and the cheapest-order claim withheld.
  The fourth native **Market** page reads the NA/EU cached rows, keeps a catalog
  item with no quote visible as UNKNOWN, and pins a region without changing
  `market_context`. **RELOAD CACHE** and R re-read the SQLite cache; they do not
  fetch provider prices. **REFRESH QUOTES** and L fetch live Arsha base quotes
  for the visible cached IDs, write only positive quotes and provider details,
  and keep unknown prices unknown. A real-window test clicks EU, reloads and
  checks that EU survives while the saved region stays NA. A Python-generated fixture now
  pins the general cached row union, quote fields, unknown counts and region
  isolation against `PriceBook.all()` and the shipped browser quote parser; a
  detail under another ID does not
  decorate a row. The browser market workbench is a live search and is outside
  that cache comparison. The native live refresh is explicit and never
  automatic; the Python planner and browser keep their live paths. The Market
  table, region controls and detail rail were visually reviewed at 1120 × 720
  with a disposable cache, including an unknown row and a live refresh. Other
  DPI sizes remain unreviewed. The fourth CP detail panel is not visually
  reviewed.
- [x] P7-8 native Big Drops heat and personal rarity: the first summary card now
  shows the retrospective heat title, 0–100 score, short note and bar. The
  detail rail adds **PERSONAL RARITY · H / EVENT** with owned trophies first.
  The source reads the existing `insight_sessions`, `insight_members` and
  `grind_details` tables read-only, uses the newest saved grind as the current
  run, and measures coverage against saved active time and wall time. It never
  creates or migrates those tables. Prior same-spot runs need 300 observed
  seconds and 80% coverage; the heat baseline keeps its 3-run, 2-hour and
  5-event gates. Without a measured grind, a recorded trophy shows **TROPHY
  SECURED**; a pace needs 3 runs, 2 hours and 3 events. No global odds or price
  rank is shown. `BigDropsBook` caches the snapshot in memory behind a
  fingerprint of loot, quotes, session totals, memberships and moments, so a
  new loot row invalidates it. A synthetic SQLite profile with three prior runs
  and two current events measured 0.60 observed hours per event and temperature
  **INFERNO**; the cache test saw one event, then two after a new row. The same
  synthetic database was run through the shipped Python `BigDropBook`: heat
  title/score/ratio, baseline, lifetime totals and 0.60 hours per event matched
  the native snapshot exactly. This is a Python fixture parity check, not a live
  BDO or browser review. The heat card and rarity shelf were not visually
  reviewed; their values come from the page model, which has pure tests, but the
  painted shelf has no geometry test. Other DPI sizes and live BDO remain
  unreviewed.
- [x] P7-4 native Imperial page: the **Imperial** rail entry has Cooking/Alchemy,
  a 0–3,000 mastery field, Guru-only filter, buy/craft sort and four
  recommendations (best buy, best buy in stock, best craft, best craft in
  stock). It reads the imported CP and exact cached item IDs, uses `CP ÷ 2`
  possible daily boxes, and shows the full ranking table with per-box values.
  Unknown stock, unknown price, short stock and whole-run states stay distinct;
  the selected box shows turn-in, costs, profits, actions, surplus and priced
  ingredients. Potential daily profit is separate from **Actual: Not recorded**;
  no delivery ledger is invented. The page creates no table, quote, settings
  write or network request. Pure tests cover filters, picks, unknown states,
  potential totals, mastery editing and layout fit; two source tests cover a real cached quote and a no-ledger profile; a disposable window test clicks
the mastery field with a real mouse message, types 1500 and applies it, toggles
Guru-only and Alchemy with real key messages, presses F5 and checks that the
  filters survive while prices stay unknown. An unreadable planner-state file
  shows the page unavailable. The table, cards and selected-box rail were
  reviewed at 1120 × 720 with synthetic cached quotes. Live BDO, other DPI
  sizes and an actual in-game delivery count were not reviewed; the Python
  daily-total verification remains separate.
- [x] P7-9 native Gear Studio page: the **Gear Studio** rail entry in
  `vision planner` reads the imported `vision-gear-v1` state from
  `<profile>/planner-state.json` on the loader thread. It shows builds, the
  active build, current and target slots, enhancement, Caphras and the sheet
  AP/AAP/DP. Missing state, empty builds, missing slots and invalid items stay
  explicit unknown/unavailable states, never zero or a starter build. It opens
  no ledger, quote cache, network connection or OCR reader and writes nothing.
  Pure tests cover parsing, active fallback, unknown sheet values and invalid
  items; a disposable-profile window test switches to Gear with real key
  messages and checks the trace and that no ledger was created. The view was not
  visually reviewed; other DPI sizes remain unreviewed.
- [x] Reader wall time: the two CP HUD passes and the two focused gear crops
  run side by side; the tooltip sweep recognizes up to four frames at once,
  bounded by core count. A synthetic CP pair measured 0.269 → 0.160 s (−40 %).
  Inputs, pass order, agreement and merge rules are unchanged.
- [x] One flag table now feeds every CLI family (15 families; 41 CLI unit
  tests, 513 workspace tests passed, 8 ignored).
- [ ] A 6× row gain over this engine is not reachable with the pinned model: the
  ONNX graph alone is 5.3–5.7 ms/row (P0). It needs a smaller or quantized model
  and a new accuracy gate; dynamic int8 changed decoded text and failed batch
  parity, so it stays unshipped.
- [x] WP1 native loot producer (`vision desktop --loot-reader`): the bridge
  owns the profile lock before listening; Start/Pause/Stop change scheduling
  only. Chat, item-log and rare-log use the existing capture → pipeline →
  evidence → SQLite path. Ignored desktop tests cover all three feeds, exact
  ledger contents, a second-owner refusal and every existing frame fixture with
  its own feed and expected events.
- [x] WP1 tier 2: bounded Windows.Media.Ocr second reader (three rows per scan,
  300 ms per call), two-frame slot hold inside 900 ms, first-sighting timestamp,
  extra-receipt rejection and expiry without a late write. The reader lives in
  `vision-ocr`; a real-row smoke test passes.
- [x] WP5 lifecycle evidence: real-process tests prove the bridge holds the
  profile lock while it listens, a second desktop is refused, a clean exit
  releases the lock, and a failed start releases it for the next owner. A
  bridge test proves the lock is checked before the listener binds. No new
  polling loop or protocol change was added.
- [ ] P1's 300-drop labelled corpus and live BDO acceptance; no accuracy claim yet.
  The desktop E2E uses `--no-tier2`; a live tier-2 run remains part of this check.
- [x] Peak private memory is 113 MB with the shipped three-row batch (77 MB
  after one row, 43 MB after model load), inside the ≤120 MB target. Batch 4
  peaks near 180 MB and batch 8 near 313 MB, so the pipeline cap is three.
- [ ] The batch-3 cap and 113 MB peak are measured on this host/model/runtime;
  a different export must be re-measured before any wider claim.
- [x] Windows OCR escalation (tier 2) is wired into the pipeline and bounded;
  see the WP1 tier-2 entry above.
- [x] P2 bridge transport (`vision-bridge`, `vision bridge`): paired
  Host/Origin + CSP, `/durability`, `/health`, planner/Fairy, snapshots,
  acks/show, SSE takeover, eight-worker and framing/timeout limits;
  40 HTTP regressions
  plus a CLI smoke test.
- [x] P4 first surface (`vision app`): compiled `/app` control center over the
  same bridge, live `/app-state` for the verified tool row, recent loot and
  bridge identity, compiled CSS/JS, optional browser launch. It is read-only; it
  is not the native tray/HUD shell.
- [x] Native session owner (`vision app`, `vision bridge`, `vision desktop`):
  publishes a no-run/live `/stream-state` snapshot, publishes an empty-loot
  `crafting_loot` snapshot and consumes start/pause/finish commands. It remains
  a timer only; the separate `--loot-reader` producer writes accepted ledger
  rows and never invents values.
- [x] P4 native shell preview (`vision desktop`): Win32 notification-area icon,
  click-through status HUD anchored to the verified BDO client, global
  hotkeys, native settings window, bounded atomic preferences, Start/Pause/Stop
  for the optional loot producer and clean bridge/tool-reader shutdown. A hidden-window smoke test, a native settings
  test and a synthetic game-window HUD check pass; paused/closed readers stay
  visibly historical, and the settings/tray paths handle keyboard traversal
  and Explorer restart. Full reveal/craft overlays, live panels and live BDO
  placement/DPI acceptance remain open.
- [x] P5 tool-durability producer (`vision bridge --tool-reader`): verified
  visible cooking/alchemy labels through WGC + PP-OCRv6, two-frame confirmation,
  legacy `/durability` publish and explicit unknown `/tool-reader` states. The
  bridge holds the profile capture lock; a missed read does not advance the
  signal or replace the last verified value.
- [ ] P5 live BDO acceptance: UI scales, overlap, camera movement, multiple
  nearby tools, refills and real font variation. The producer was exercised end
  to end on a synthetic BDO-named window, not on a running client.
- [x] P5 explicit readers behind the last six bridge routes: native `/stream`,
  the Python-compatible `/grind-command` queue, a one-shot CP worker that
  publishes only two-pass agreement, image/catalog-validated `/gear/ocr`, and
  bounded sweep jobs with `review`/`cancelled`/`error`. All 37 registry routes
  are served; a miss is `rejected`/unknown with no values.
- [ ] The P5 app loop beyond the standalone bridge (native shell scheduling,
  Lite Use/detailed-craft policy, guild/loot coordination) remains P4/P6 work.
  The native session controller consumes `/grind-command` and publishes
  timer-only stream/loot snapshots; the separate WP1 producer now supplies
  native loot capture. The CP/equipment readers still need live-BDO/Tesseract
  acceptance.
- [x] P3 local domain contracts (`vision-planners` + bridge): price cache and
  market writes, timer/grind valuation, craft model/panel validation, CP and
  target plan, cached Workerman modeling, gear backup save/load. A Python
  golden fixture from a synthetic temporary database pins the same numbers.
- [ ] Native P4 shell (tray/HUD/overlays), P6 cutover and the remaining P7
  planner views remain open. `/craft-quotes` and `/craft-market` serve cached details or
  bridge-written base quotes and mark missing craft IDs. The new CP/equipment
  readers have route/parser regressions but no real BDO acceptance run yet.

## 3.0.1 hardening follow-up — December 15, 2026

- [x] Startup backup refresh now includes the SQLite header change counter in
  its source signature. A same-size database write inside one timestamp tick
  triggers a fresh verified backup instead of returning the stale copy. The
  hardening regression passes.

# 3.0.1 hardening — December 6, 2026

- [x] Atomic settings, runtime identity and reader-status writes.
- [x] Staged, verified startup backups; non-fatal startup failure, eight-copy
  automatic retention, manual backups preserved, unsafe links rejected.
- [x] Profile-fingerprint window restoration; `/health` no longer exposes the
  absolute profile path; exact loopback/app-ID checks and userinfo/path rejection.
- [x] SQLite busy timeouts and controlled 503 responses for bridge database
  failures; isolated shutdown steps and centralized atomic-write helper.
- [x] `python dev.py check` 574 tests, 0 failed modules; 3.0.1 extracted package
  self-check.

# 3.0 Command Center — December 6, 2026

- [x] Native Command Center with today, 14-day trend, hourly heat, streaks,
  goals, top items and recent sessions.
- [x] Ctrl+K local command palette for pages, actions, sessions and recorded items.
- [x] Private weekly recap (Markdown/JSON/clipboard) with accepted rows only and
  atomic local writes.
- [x] Reader performance monitor fed by the existing scan loop; no extra OCR.
- [x] Two used analytics indexes (day and covering date/item/quantity/kind),
  removal of three slower or unused narrow indexes, one-pass streak aggregation,
  SQLite aggregates, a revision-aware overview cache, a prepared palette index
  and a lean recent-session projection. 100k cold overview 50 → 13.5 ms; 5k
  palette search 53 → 6 ms; 100k active-session summary 2.1 s → 13.6–19.1 ms.
- [x] 100k-row disposable benchmark and focused regressions; full `dev.py check`
  remains the release gate.
- [x] `python dev.py profile-center` Tk main-thread profile on a live synthetic
  grind. Realistic one-hour session (3,010 members): warm refresh 5.8 ms, cold
  25.0 ms, session query 1.0 ms, charts 1.3 ms, both trees 2.0 ms. Stress
  session (100,020 members): warm 24.6 ms, session query 19.1 ms. The 2-second
  refresh uses 0.29% of the main thread when warm and realistic, 1.23% at the
  stress case.
- [ ] Live BDO acceptance of the new page at the user's UI scale and mixed-DPI
  docking. Automated construction is not live-game acceptance.
- [ ] The long-running 300-event OCR gate remains separate; 3.0 adds no accuracy
  claim.

# rc.29 tonight test checklist — November 3, 2026

- [x] Put last-seen guild progress next to native tool durability, in the live
  overlay, and in Current Craft automatic. Completion is explicit; no inferred
  quest progress or completion has been added.
- [x] Existing-timer conflicts open the Timers workspace and focus the existing
  card, with its Cancel action. Recorded loot history is not removed.
- [x] Separate Reach my target CP from the default Routes & break-even section.
- [x] Fixed live status strip occupying a recipe column: full-width grid span
  and recipe-panel selectors that survive insertion of the strip. Bound shrinking grid children and form widths; collapse the recipe desk
  before narrow columns displace the crafting controls.
- [x] Expose seconds per craft and pause/resume on the compact timer. Settle
  elapsed time at the old pace before changing future timing. Resume preserves
  fractional remaining uses and the tool session.
- [ ] Live acceptance: reproduce the reported early alarm over an extended
  covered-capture interval, compare configured pace against actual durability
  consumption, and check the guild completion and new-quest transition in BDO.
  Tests cannot establish game progress while no capture is possible. No universal
  early-alarm fix is claimed: a forecast assumes uninterrupted crafting at the
  configured seconds per use; processing overhead, game pauses and wrong pace
  remain sources of error. No extra continuous tool scans have been added.
- [x] Browser sample preview confirms aligned recipe and planner panels and CP
  section switching.
- [ ] Live acceptance: confirm readable layout at the tester's Windows scaling
  and browser zoom. Automated markup tests are not visual acceptance.

# rc.28 companion test scope - November 3, 2026

Implemented: shared-engine native crafting sidecar and explicit timers; event-driven
website link; optional cross-engine weight snapshots with debug view; gap forecasts
and opt-in captured-unit milestones; dated grind labels with two exact trash
signatures; compact read-only Fairy treasure desk; additional native CP pies.
See [the test guide](COMPANION-TEST.md) and [developer contract](handbook/35-connected-craft-companion.md).

Open acceptance: actual I-key opening and weights at the user's UI scale; live
craft timing and background browser behavior; mixed-DPI docking. Full inventory
icon/stack recognition, broad spot coverage and native Fairy vault ownership sync
remain explicit future work. Existing full website functionality is preserved.

# Current UI and reader work - November 3, 2026

See [the normalized brief and ordered checklist](UX-RELEASE-PLAN.md). rc.27 adds the
visible crafting desk, accessible native destinations, shared live context, passive
snapping overlays, quest-reminder repair and bounded missing-row recovery. No
legacy feature or history was removed. Live known-count drops and quest-screen
acceptance remain to be checked; the older P0 reader matrix below is not superseded
by a UI test count or one successful frame replay.

# Active product checklist — November 2, 2026

Statuses describe evidence, not promises. A test pass is not a live-game acceptance
pass. The latest user direction puts the three core reader tasks ahead of all
other features. Size measurement and dependency work are paused. Under 7 MB remains
an aspirational complete-download goal; no feature removal or hidden extra download.

## P0 — Current tool: acquire once, verify, run the timer

- [x] Reproduce a failed saved frame; 2491/3000 was missed while a neighboring empty
  tool was returned. A scoped recovery now reads the correct tool; this does not
  establish overall accuracy.
- [x] Build a separate persistent Windows OCR engine transport and test its English
  engine availability locally. New frames travel through RAM/pipes, not disk.
- [x] Use positioned OS-recognized words and Place Mode to locate complete numeric
  fields. Text damage may locate a field; it must never manufacture its digits.
- [x] Check the complete number with independent recognition and existing context
  checks; retain the compatibility locator for overlapping labels.
- [ ] Associate tool identity with its current scene/window/scale; invalidate on
  camera movement, overlapping labels, tool swap and window movement.
- [ ] Start the countdown immediately after a verified positional acquisition;
  confirm actual decreasing use on the next bounded acquisition.
- [ ] Preserve the 1.5-second comparison as a scheduled second observation; exclude
  the wait from recognition work and reject ambiguous simultaneous changes.
- [ ] Stop tool scans once active crafting is confirmed. Preserve the countdown
  through covered/minimized game windows; label it an estimate.
- [ ] Preserve Lite Use: initial tool acquisition and optional paired quest
  snapshot, then all OCR stops. No hidden health polling or new capture loop.
- [ ] Reader Debug must show actual input, crop bounds, engine results, rejected
  alternatives, selection reason and stage timings. Unknown is actionable.
- [ ] Compare labeled failed captures, held-out recordings and a live decreasing
  counter. Measure exact value precision, acquisition success and false selections
  separately, plus latency/capture count/process launches. No 100% accuracy claim.

## P0 — Guild quest: scoped progress, both wrapped heights, honest state

- [ ] Locate the guild card before reading numbers; keep Daily/Bonus cards separate.
- [ ] Read the whole counter area including both possible wrapped rows. Cover
  `49/` above `600`, `50/600`, and `101/600` shifted onto the second row.
- [ ] Support cooking and alchemy mission identity, including damaged headings,
  with strong mission context; never borrow a personal quest's matching fraction.
- [ ] Compare independent evidence for the same objective and target. Preserve
  last-seen progress through unreadable/covered frames and scene changes.
- [ ] Keep completed, active, explicitly absent, disabled and unreadable distinct.
- [ ] Preserve confirmed completion and safe new-mission rollover, 95% warning,
  Daily/Bonus tracking and last-seen planner receipts.
- [ ] Keep paired tool/quest acquisition by default. Smart watch stays opt-in;
  Lite Use stops it. Reuse a single capture where possible.
- [ ] Verify Quest Debug input, raw output, boundaries and precise rejection reason.
- [ ] Replay both wrapped heights, completed cards, overlapping objectives, no
  mission and negative frames, then verify installed live progress.

## P0 — No active guild quest alert while crafting

- [x] Add an optional reminder for active cooking/alchemy with no confirmed matching
  mission, shown separately from positive evidence of no active mission.
- [x] Confirm absence only from an explicit readable game statement/state; a hidden
  right-side card is not proof that no mission exists.
- [x] Use existing acquisitions; no additional OCR merely to run this alert.
- [x] If status is unreadable, show a quiet 'quest not verified' action instead of
  an authoritative absent-quest alarm.
- [x] Deduplicate by crafting run and quest status; ten-minute snooze; reset when a new
  matching quest is confirmed. No repeated alarm every timer tick.
- [ ] Completed missions point to claiming/accepting the next quest. Never accept
  quests or send game inputs automatically.
- [ ] Test active matching/mismatching quests, complete, absent, disabled, stale,
  occluded, Lite Use, restarts and changing tools.

## P1 — CP Info, complete in the desktop app

- [x] Existing native calculator, target CP input, market-first exchanges, payback
  model and browser graphs exist. These are the starting point, not a reason to
  call the requested desktop feature set complete.
- [x] Add a clear target selector linked to the existing target calculation.
- [x] Calculate required quantity of **each** supported byproduct from current CP
  and progress %, including complete exchange bundles and leftovers.
- [x] Provide a distinct **Reach my target CP** inverse-planning section: target in,
  exact single-byproduct and mixed-byproduct exchange plans out. The existing
  stock-to-result calculator does not satisfy this request by itself.
- [x] Mixed plans include owned-only feasibility, shortages, bundle-rounded
  quantities, overshoot/leftovers and modeled silver opportunity cost. Explain
  the optimization objective; do not call an unpriced combination most profitable.
- [x] Show owned amount, shortage, resulting CP, EXP to target and silver opportunity
  cost for each route. Never value the same byproducts as both spent and retained.
- [x] Plot one target-progress line per byproduct with visible units and shared
  endpoints; support a text/table equivalent.
- [x] Add a pie breakdown with explicit meaning: owned contribution EXP versus
  remaining target EXP, plus quantities/percentages and an unknown-data state.
- [x] Bring the existing payback comparisons, route simulations, controls,
  graphs and detailed explanations into the desktop workflow.
- [x] Share the existing calculation data/contracts; test browser/native parity and
  retained settings. Keep optional one-shot CP OCR frugal.

## P1 — Imperial, complete in the desktop app

- [x] Browser comparison: buy/craft costs and profit, payout/items per box, sorting,
  mastery and CP allowance, potential daily totals, stock-aware recommendations.
- [x] Advanced disclosure: bounded profit graphs, ingredient quantities/stock,
  expected surplus and return on input cost. Built only when opened.
- [x] Add 'Guru boxes only' checkbox; filter both recommendations and the table.
- [x] Bring those controls, rankings, four recommendations and advanced details
  into the desktop app, with shared calculation/data contracts.
- [x] Preserve exact market IDs, unknown prices, whole-run costs and stock checks
  for the full CP allowance. Reuse caches; no new background market/OCR loops.
- [ ] Clarify potential daily totals versus actual deliveries; verify both
  cooking/alchemy, taxes excluded from delivery, region and saved-state behavior.

## P2 — Previously requested grind/live-window features

- [x] Big Drops, Huge Drops, treasure exceptions and retrospective heat implemented.
- [x] Race Your Best: same-spot best-run pace and projection, comparable price basis,
  excluded pauses/capture gaps; existing median benchmark is only partial.
- [ ] Boss/night timers: regional schedule, day/night countdown, optional alerts.
- [x] OBS browser source for the live grind session; independent opt-in, clock/loot widgets.
- [ ] Twilight reserves and boss sources; draggable widget layout.
- [ ] F9 start/finish and F10 pause/resume; rebind/disable; handle conflicts.
- [ ] Optional first-confirmed-drop session start and conservative spot suggestion.
- [x] Manual pauses and known capture gaps excluded from rates.
- [ ] Optional inactivity pause/resume; distinguish no drops from blocked capture.

## P2 — Workerman and account intelligence

- [x] Integrate optional public Workerman worker-job models into native CP Info
  and the paired browser: exact-ID market prices, CP opportunity cost, break-even
  days, uptime/cost/delay/ramp assumptions and bounded recovery graphs. Require
  full job funding; distinguish existing CP, shortages and unknown prices.
- [x] Keep reference loads explicit, pinned to one revision and weekly cached;
  no extra OCR/polling, no account-data claims or bundled upstream datasets.

- [x] Investigate upstream public Workerman data/source. It contains static item,
  node, house/storage-capacity, worker and production data; no authenticated
  character-account feed has been verified. Do not promise private inventory via it.
- [ ] Document and version a small attributed adapter for useful static metadata:
  worker output origins, production materials, node/CP cost and storage capacity.
- [ ] Verify license/redistribution terms before bundling upstream data/assets.
- [ ] Define reviewed inventory/storage snapshots by character/town, item ID,
  quantity, observed time and completeness; imports never equal captured loot.
- [ ] Add explicit on-demand import/OCR for visible inventory/storage information;
  do not imply that unseen items are known or that absent rows mean zero stock.
- [ ] Track life-skill levels/mastery with source/time and character identity.
- [ ] Add optional HP/stamina snapshots after core readers pass; no continuous HUD
  scan by default and no stale value presented as current health.
- [ ] Asset views: priced/unpriced value, location distribution, useful stock,
  recipe readiness/shortfalls, change history, bars and pies. Avoid double counting
  transfers, owned inventory, worker forecasts and accepted loot.

## P3 — Integration and release acceptance

- [ ] Compact UI consistency/accessibility and recovery walkthrough for each view.
- [ ] Preserve sessions, real history, explicit estimates, exports, Fairy links,
  gear/planner controls, tray restoration and one-shot Lite Use.
- [ ] Run required regressions and isolated packaged checks; obtain live acceptance
  for the three core features before making a reliability claim.
- [ ] Commit source, publish the current default branch/release, preserve previous
  packages and verify a history backup before replacing an installed app.

Dependency order: reliable observations → trusted quest state/alerts → owned account
snapshots → shared economics → comparisons/graphs → optional rewards and overlays.

## Cooking/alchemy workshop · rc.19

- [x] Bounded recursive make/buy routes with deeper variant editing.
- [x] Ordered stage batches, per-batch and total inputs, expected output/surplus.
- [x] Cash versus economic input value, time and profit route comparison.
- [x] Stage-time and purchase-cost graphs, manual milestones and runbook export.
- [x] Real cooking/alchemy chain regressions; preserve ledger/timer separation.
- [ ] Exhaustive external competitor feature-parity audit remains unverified.
- [ ] Core live accuracy acceptance remains required; no 100% OCR claim.

## rc.20 · cooking execution and presentation

- [x] Organic Feed and 20-plus-stage meal planning and explicit next-stage timers.
- [x] Cached chain-wide substitutions, pie charts and teal accent.
- [x] Compact live window, opt-in OBS, silver goals and comparable personal-best pacing.
- [ ] Remaining competitor gaps: see [app audit](GARMOTH-APP-COMPARISON.md).

## rc.21 · layout review

- [x] Compact root shortcuts, grouped workspace navigation, Home default and page preservation.
- [x] Next-stage cooking card, collapsed comparisons/full stage list, guarded primary action.
- [x] CP graph disclosure, grouped Grind settings, retained readers/history/calculators.
- [x] Reuse one visible Grind history calculation and existing pulse bins.

## rc.22 · automatic current craft

- [x] Repeated normal/rare output plus verified tool detects recipe family automatically.
- [x] Captured value/hour, scanned-tool and remaining forecasts, modeled profit ranges.
- [x] Bounded graphs/pies, captured milestones, optional paired-site data.
- [x] Derived activity membership without rewriting accepted loot; blocked-time/Lite guards.
- [ ] Installed live acceptance for this inference feature; no perfect-OCR claim.

## rc.23 - weight and forward production

- [x] Exact extra-ingredient packing from entered maximum/current LT and bag counts.
- [x] Reserve, expected/max-normal-rare output allowance, tool cap and round-down.
- [x] Longest-time, most-crafts and lightest-input category rankings.
- [x] Intermediate recipe load cards and guarded per-load planner timers.
- [x] Bounded downstream consumers, rare root choice and whole-batch routes.
- [x] Ordered queue with kept-output reuse, no double sale/cost and remaining stock.
- [x] Shipped UI and conservation regressions, weight demo and developer contracts.
- [ ] Live validation of carried LT, slot limits and actual yield remains user-owned.

## rc.24 - simple complete production line

- [x] Normalized item/recipe graph with exact variant/substitution relationships.
- [x] Visible full upstream line, branch feed labels and capacity on each step.
- [x] Linked ingredient totals, whole-craft leftovers and selected-load fit checks.
- [x] One-click maximum packing, guarded selected-load timers, compact large chains.
- [x] Exact Sungnyung chain, ratio, graph/cycle and actual shipped input regressions.

## rc.25 - separate starting-stock simulation

- [x] Isolated whole-chain simulation from raw or intermediate starting stock.
- [x] Companion-buy/stock-only modes, single stock pool, leftovers and limits.
- [x] Expected side-output totals, lazy graphs, quantity-first unpriced results/export.
- [x] Separate Planner, Simulator, Imperial and Timers workspaces with timer count.
- [x] No planner/inventory/queue/timer mutations; state-isolation regressions.
- [x] Dedicated sample preview and linked developer documentation.
- [x] Optional complete card grid, expandable dependency sidebar and full-make
  cost/time summary matching the large-meal reference; focused mode preserved.

## rc.26 - map-first product architecture

- [x] Shared exact-ID producer/consumer network across all 990 variants and groups.
- [x] Visible future uses, goal selection and a full connected dependency map.
- [x] Prerequisite-first timeline with stage inputs, quantities and relative times.
- [x] Explicit stage timer/export actions; old packing/economics retained underneath.
- [x] Route/stock isolation, invalid-connection and actual shipped interaction tests.

- [x] Cooking/alchemy default to tool-run limits; independent ingredient/hybrid/manual
  settings, unknown/zero guards and whole-run projections from the selected product.
