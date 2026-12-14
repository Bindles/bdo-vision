# 06 · Current tool and durability

## Rust P5 producer preview

`vision bridge --tool-reader` is the in-progress Rust producer. It is a separate
implementation from the production Python reader and does not replace it; the
same safety contract applies.

The engine captures the verified visible BDO client with Windows.Graphics.Capture
and runs the pinned PP-OCRv6 recognizer over bounded text bands. A frame is only
accepted when a line contains whole-word `Alchemy Tool` or `Cooking Utensil`
titles (a recognised prefix is allowed) and one complete literal
`current / maximum` counter with a plausible capacity (100–100,000). Grouped
thousands must have exactly three digits per group; ungrouped values cannot have
leading zeros. One malformed, out-of-range or damaged counter-like token taints
the whole label, even if another pair on the same OCR line read cleanly. A line
with more than one tool title is unreadable rather than being assigned to the
first family. Two independently captured frames 1.25–3.0 seconds apart must
agree on the family, title and capacity, with a plausible non-increasing
current value. Without an explicit `--tool-region`, an unchanged counter is
reported as `found` rather than published: a visible tool
is not proof of the active tool. A decrease within the pair confirms use; the
first verified pair starts a session and later use keeps it. An established tool
can refresh later agreed values; a different title, capacity or family needs
fresh use, and an increase resets the session.

Only a verified reading calls `Bridge::publish_reading`, so `/durability` keeps
its legacy shape (`source: "ocr"`, capture-time `observed_at`, signal,
session id, `bridge_version: 12` on a send). `crafting_loot` and `guild_quest`
stay absent rather than being fabricated. `/tool-reader` receives the status on
every attempt. Damaged digits, missing separators, several distinct counters, an
unreadable neighbouring label, two titles on one line, a safety-limit scan, a
blank frame, lost focus or a closed window update that status to `unreadable`,
`ambiguous`, `absent`, `paused`, `waiting` or `error` and never publish. The
status `unreadable` count covers damage in either frame of the pair. The last verified row remains
visible as `Last verified · awaiting refresh`; `/durability` and `signal` stay
unchanged. A stale value is not an estimate and does not imply the tool is still
active.

The producer takes the profile's single-instance capture lock before the bridge
listener starts, so an early domain request cannot take the profile first. Its
own P3 domain writes use that ownership instead of trying to take the same lock
again. Python cannot own capture at the same time. `--tool-background` is an
explicit unsafe opt-in for a covered client; normal use requires BDO in front.
The reader runs at below-normal process priority, caps each frame's OCR work at a
time budget as well as a line count, sends no input and persists no screenshots.
A scan that reaches a bound is truncated and therefore unknown, never partially
trusted.

Live BDO acceptance for this preview is still open. The synthetic
`window-stage --tool` test verifies the real capture/OCR/publish path, not the
real HUD, UI scales, overlap or camera behavior. Keep 3.0.1/Python as the
fallback until the P5 live checklist passes.

## Rust app preview

`vision app` is the short path through the Rust preview. It starts the same
loopback bridge, enables the verified tool reader by default when the model
assets exist, and opens `/app` in the default browser. The page is a compiled,
read-only control center: it polls `/app-state` once a second for the active
tool row, recent loot from the profile ledger and bridge identity. It has no
settings editor, tray, overlay or native planner surface, and it never sends
input. `--no-tool-reader` keeps the dashboard and local domain routes available
without live capture; `--no-open` prints the URL without launching a browser.

The control center is not a replacement for the production Command Center and
does not change the P1/P5 acceptance rules. A missing tool read is shown as
idle/stale, never as a zero; only `/durability` published by the verified
producer is authoritative.

## Native desktop shell preview

`vision desktop` starts the same bridge and verified tool reader as `vision
app`, then owns a native Win32 message loop instead of opening `/app`. It creates
a notification-area icon, a click-through status HUD anchored over the verified
BDO client, a settings window and these global hotkeys:

| Shortcut | Action |
| --- | --- |
| Ctrl+Alt+H | Show or hide the status HUD |
| Ctrl+Alt+S | Open settings |
| Ctrl+Alt+B | Open the browser dashboard |
| Ctrl+Alt+Q | Quit the shell and stop the reader/bridge cleanly |

The HUD is presentation only: it polls a bridge snapshot twice a second and
never captures, recognizes or writes on the UI thread. Only a row marked active
by the producer is displayed as current durability; a paused, closed or
unreadable reader replaces the counts with its stage and reason, so the last
verified row stays visibly historical. Settings contain only HUD visibility,
hotkey enablement and HUD opacity; they are written atomically to
`<profile>/shell-settings.json` unless `--settings FILE` is supplied. The
settings controls support Tab traversal. The tray menu exposes the same
controls, the dashboard/planner and a graceful Exit, and re-adds its icon after
an Explorer restart. A browser `POST /show` opens the dashboard through the
shell. `--no-tool-reader` keeps the shell offline, `--no-tray`/`--no-hud` are
diagnostic omissions, and `--run-for-ms N` is only for the lifecycle smoke
test.

This is a P4 preview, not the full Command Center: reveal/craft overlays, live
panels, native planners, configurable shortcuts, full settings DPI reflow and
live BDO multi-monitor validation are still open. Python remains the production
app.

## Discovery and first selection

The current fast path reads Place Mode, then at most three nearby gold-bar label crops before a wide OCR band. A damaged title may identify only a generic tool family through `anchored_title_family`; this fallback is limited to anchored bar candidates and never edits numbers. Both literal numeric passes, capacity checks and fresh bar evidence still apply. If the fast candidate cannot verify and budget remains, discovery falls back to the broader existing path.

Anchored regions include the bar as well as the label. `current_bar_fill` recomputes its fill from **each capture**; the first frame's fill is not carried forward as truth. After a successful per-digit read, discard those glyph-sized boxes. Reusing boxes from a previous numeral shape clipped the saved `2491` into `241`. Later observations read the complete counter area and can switch contrast only after two full-field reads agree with current bar evidence. The trusted-fill tolerance is 4 percentage points; partial/untrusted bars do not veto text. A saved 2-frame replay now returns 2492 then 2491, rather than accepting the damaged value.

`AutomaticToolReader` prefers a small high-resolution header search for Place Mode. It uses that button as an anchor for nearby tool labels, with character-bar and broader scene fallbacks. Gold durability bars and OCR geometry locate candidate names and numeric fields. The reader caps the number of tools and rejects conflicting duplicate locators.

`verify_labels` reads the numeric crop in two polarities. Both readings must contain the same valid current/maximum pair. Initial bar evidence can reject a numeric reading that conflicts with the approximate fill. Exact verified crop hashes can be reused briefly; the numeric cache is bounded. Title signatures ignore changing digits but detect moved labels, triggering rediscovery rather than reading stale coordinates.

`place_selected` ranks verified nonempty fields near and below Place Mode. It uses the numeric field center when available, scales its tolerance by client height and refuses near ties. The first such selection can start the countdown immediately and is labeled as selected by position. It does not claim the tool has already demonstrated consumption.

## Confirming use

Ordinary inventory tracking requires repeated plausible decreases for one tool. Matching considers family, capacity, durability history and elapsed time; it can preserve identity when the camera moves. A single missing frame does not publish a hidden active tool. Repeated gaps clear use evidence. An increase is treated conservatively as a replacement/refill rather than normal consumption.

The timed fallback captures two batches of existing label crops about 1.5 seconds apart before OCR. It verifies stable labels, matching fields and capacities, two numeric votes per observation and one unique plausible decrease. The acceptable interval is bounded; delayed batches cannot qualify. It rejects increases, unreadable neighboring fields, multiple changing tools and movement. A timed change that disagrees with a unique Place Mode selection does not confirm the neighbor.

The timed fallback is rate-limited and shares the six-second tool work budget. A provisional Place Mode selection schedules a quicker follow-up. Once a valid two-frame comparison or repeated verified decreases confirms use, the app sets `_tool_scan_latched` and starts no automatic tool scans until its countdown reaches zero. The near-finish warning does not release the hold. Loot is independent; quests now read only with actual tool attempts. An explicit manual SCAN & TRACK releases the hold and forces fresh discovery. At zero normal mode forces rediscovery; Lite Use remains stopped until a manual request.

## Countdown versus verified value

A lost active match must never set `running=False` or clear the countdown anchor. `mark_tool_estimate` labels the continuing estimate; `finish_tools` retains the session, alarm and clock. Unknown scans cannot start a timer or resume a manual pause. Accepted readings clear the uncertainty flag. The estimate assumes continued use at the configured craft speed; no hidden consumption is measured. Controller regressions cover misses, pause, gate uncertainty, confirmation hold, warning versus zero, manual override and initial Lite acceptance.

`ToolStatus.accept` uses `unreadable` only when this scan located tool-label candidates but numeric verification failed. Without candidates it uses `absent` (no labels located), not a claim of no tools in the residence. `timer` explicitly reports the stopped tool reader. Neither a missed frame nor a Place Mode button alone fabricates a numeric tool reading.

The tool table has verified durability and an estimated durability column. Estimate equals the verified value minus whole uses since the observation, using a measured or configured craft interval. It assumes continued crafting and is labeled accordingly. It does not require another image read. The application gate handles new sessions, maximum changes and suspicious jumps before synchronizing the craft timer.

## Edge-case checklist

Camera tilt may place a valid current-tool label just above Place Mode. Discovery includes a bounded strip above the button; selection allows a label center up to 60 scaled pixels above it, retaining distance, ambiguity and two numeric-vote guards. A failed grayscale residence header can retry its small white-glyph mask. A failed label band with Place Mode can similarly retry white glyphs; ordinary successful grayscale discovery has no additional OCR pass. Empty masks skip the fallback, and all work shares the existing six-second deadline. White-located fields use two white numeric polarities and full-label context. A literal zero in the discovery counter cannot become a nonzero value in a numeric crop.

| Situation | Required behavior |
| --- | --- |
| Several tools below Place Mode with similar scores | Keep selection uncertain |
| Empty tool nearest button | Do not start it from position alone |
| Wrong nearby tool decreases | Withhold confirmation when it conflicts with Place Mode |
| Both tools decrease | No unique use confirmation |
| Refill or replacement | New identity/evidence, not negative consumption |
| Camera pans during paired capture | Reacquire, do not compare mismatched fields |
| Capacity or name family changes | Do not carry use evidence across incompatible identities |
| Partially covered name | Preserve explicit partial identity; do not invent a prefix |
| Window hidden or blocked | Pause verified tracking; show previous value as stale |
| OCR loses a leading digit | Reject damaged text; never repair digits from expectation alone |

Use `python dev.py test tool_reader tool_status tracking_core auto_ocr` after changing these rules. Test multiple tools with equal counts, movement, zero, refills and jitter, not just the happy path.
