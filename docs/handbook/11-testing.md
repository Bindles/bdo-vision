# 11 · Testing without risking history

## Fast feedback

Use `python dev.py test tool_reader guild_quest ocr_debug` while changing these readers. The wrapper accepts short names, full `test_` names or `.py` filenames. Unknown module names fail explicitly. Each selected module gets a temporary profile. A selected run is not a complete release qualification. For storage, bridge and release-hardening changes, run `python dev.py test hardening bridge_security capture_earnings` before the full check.

For the Rust preview, run `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` from `engine`. The `desktop` host tests (`cargo test -p vision-cli --test desktop`) cover start and stop without a game or tray, the native settings window and the first HUD hotkey. `vision-ui` unit tests cover settings normalization/atomic replacement, planner page rules and HUD text for verified, unknown, paused/historical and overlong readings. The separate `lifecycle` tests (`cargo test -p vision-cli --test lifecycle`) cover profile-lock ownership and listener release with real processes. These tests omit the tray and HUD for most cases; the visual HUD, tray interaction and multi-monitor/DPI behavior still need an interactive Windows check (or a synthetic game-named window) before claiming layout acceptance.

The WP1 desktop loot tests are ignored by default because they need local models and a desktop session: `cargo test -p vision-cli --test desktop_loot -- --ignored`. They cover chat, item-log and rare-log capture, exact ledger contents, a second-owner refusal and every existing frame fixture. The Windows OCR smoke test is `cargo test -p vision-ocr windows_ocr::tests -- --ignored`. These are path tests, not the 300+ labelled holdout or a live BDO run.

The bridge/desktop lifecycle tests use disposable profiles and run by default: `cargo test -p vision-cli --test lifecycle`. They prove the capture owner holds the profile lock while the bridge listens, a second desktop is refused, a clean exit releases the lock, a killed owner releases the lock, and a failed start releases it for the next owner. `cargo test -p vision-bridge --test bridge capture_is_locked_before_the_listener_starts` proves the lock check happens before the listener binds. These are process tests, not live BDO acceptance.

`python dev.py check` runs the complete Python suite, planner inline syntax, gear rules, untrusted-text rendering checks, compilation, Kanban JSON/generated-page sync validation and handbook generation/link validation. The isolated runner writes readable logs and a machine-readable result carrying the version, source commit, test scope and failures. Inspect the summary; do not infer success merely because a report file exists. The companion and Command Center integration modules have a larger module budget because they construct several real Tk/server fixtures; the budget is a timeout, not a reduced assertion.

## Layers of evidence

| Layer | What it proves | What it cannot prove |
| --- | --- | --- |
| Pure parser/state tests | Exact acceptance, rejection and lifecycle rules for supplied inputs | That OCR will produce those inputs on every game frame |
| Mocked OCR tests | Branches, timeouts, budgets, independent counter scoping | Real image recognition accuracy |
| Generated real-OCR fixtures | Tesseract integration on known text and layouts | Every BDO font/background/UI scale |
| Private annotated frame replay | Performance and extraction for those saved frames | The full live temporal pipeline |
| Native UI smoke | Widgets, initialization, state transitions and teardown | A good-looking layout at every monitor scale |
| Extracted Windows self-check | Package contents, runtime, bridge and synthetic OCR | A signed distribution or verified live grind recall |
| Live test | Behavior on one actual game/setup/session | Universal 100% accuracy or zero frame impact |

## OCR regression matrices

For tools include 0, full capacity, one/two decreases, equal neighboring values, multiple changing tools, refills, replacement, one/two missing frames, camera shifts, no anchor, ambiguous Place Mode geometry and delayed pairs. For quests include both wrapped heights, damaged separators versus damaged digits, adjacent Daily/Bonus counters, near/completion alerts and rollover after restart. For loot include repeated identical events, quantity formatting, scrolling overlap and unmatched names.

Every bug report should state the expected observation, actual result, capture availability, reader timing and whether the frame was live, generated or replayed. Save real captures privately. Public tests should use generated images or carefully minimized text fixtures without personal information.

## Visual and live checks

Open both Live OCR Reader windows and ensure images correspond to their labels, status is readable without color alone, and old images are marked as previous captures after a pause. Close and reopen during a worker to ensure stale callbacks are ignored. Check resizing and keyboard access. Then test actual game visibility, movement and quest progress; do not count a browser-covered frame as a successful game capture.

Current evidence includes automated regressions for all reader families. The saved Guild reference with a bright window behind `186/600` is still rejected rather than credited incorrectly. That limitation is explicit; neither the test count nor the documentation site changes it.

## Adding a regression

Write a small test expressing the user's behavior, not a copy of the implementation. Use deterministic clocks for elapsed-time rules and real temporary SQLite databases for persistence. Avoid brittle sleeps in unit tests. A useful rejection test proves that malformed input does not silently become a smaller valid value. Finish with the complete check when changing a shared module.
