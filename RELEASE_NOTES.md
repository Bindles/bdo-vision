# 3.0.1 — Hardening and reliability

- Atomic settings and runtime-status writes preserve the previous file if a
  save is interrupted.
- Startup backups stage safely before the window opens, verify both sides of the
  SQLite copy, and keep only the newest eight automatic startup copies. At 100k
  rows the verified copy measured 748 ms; the real 19k-row profile measured
  about 15 ms. An unchanged profile is skipped on the next launch; a changed
  history or settings file triggers a fresh verified copy. Manual backups remain
  untouched.
- `/health` no longer exposes the absolute profile path; a stable profile
  fingerprint is used for same-profile window restoration.
- Added response-hardening headers, SQLite busy timeouts, backup-retention tests
  and a regression proving old runtime-status files cannot target another
  profile.
- No new OCR pass, capture loop, network service or gameplay input.
- Windows package: `dist/BDO-Vision-3.0.1-Windows.zip` with an adjacent
  `.sha256` sidecar. The extracted package self-check passes from an isolated
  profile; live BDO acceptance remains manual.

# 3.0.0 — Command Center

- The new Command Center shows today, a 14-day trend, hourly capture heat,
  current/best streaks, best day, top items and recent sessions in one workspace.
- Press Ctrl+K for a local command palette covering pages, actions, sessions and
  every recorded item name in accepted history. No mouse required.
- Set daily/weekly unit and silver goals. Streaks and goals are local preferences;
  a missed read remains unknown.
- The existing scan loop now feeds bounded reader and capture-gap measurements to
  a visible health panel. No extra OCR pass is added.
- Export a private Markdown/JSON weekly recap or copy it to the clipboard. Reports
  contain accepted aggregates only and never upload or include profile paths.
- Indexed SQLite aggregates and a revision-aware cache keep the 100k-row
  Command Center path near 13.5 ms cold and about 0.1 ms warm in the local
  benchmark (`python dev.py bench`). The prepared palette search is about 6 ms
  after its build, and the lean recent-session projection is about 13.6 ms
  instead of the 2.1 s full-summary path. See [measured performance](docs/V3-PERFORMANCE.md).
- This is a desktop release, not a new OCR accuracy claim. Live BDO acceptance
  remains manual; the Rust P1 engine remains a preview.
- Windows package: `dist/BDO-Vision-3.0.0-Windows.zip` (24 MB, SHA-256 in the
  adjacent `.sha256` file). It was built but not launched during the release
  check; keep the previous release folder for rollback.

# 1.13.0-rc.44 — Compact dock refresh

- The full Vision dock pairs a graphite surface and violet-to-teal edge with two metric cards, a readable state strip and dedicated rows for loot, guild quest and time.
- Apps, Setup, Craft, Grind, Tracking and Pause/Resume stay at hand. Apps also links directly to the OCR reader, Gear Builder and Fairy and Treasure Codex.
- The dock keeps its compact footprint, passive window behavior, snapping and attached panels. The timer window and craft metrics use the same palette.
- This candidate builds on the full Vision rc.43 desktop and planner. The UI reuses existing readings with no new OCR or animation loop.

# 1.13.0-rc.43 — Independent loot panels and production replay

- A covered or invalid optional rare panel no longer blocks the visible main loot feed. Every captured panel is checked before and after capture.
- Accuracy replay uses the shipped production reader for both feeds, including optional Windows positioned recovery. Experimental popup results are no longer silently substituted.
- JSON replay reports record exact expected/emitted events, ambiguous overlap, unreadable rows, and per-frame reader duration. Invalid or missing ground truth fails validation.
- The empirical gate includes the requested 99.7% boundary and penalizes wrong quantities, missed events and extras. Offline replay does not prove live coverage or long-run reliability.
- Live 99.7% accuracy remains unverified. This is a release candidate, not a validated final accuracy release.

# 1.13.0-rc.42 — Saved UI alignment

- Find the Item Log, Rare Item Log, personal loot feed, quest widget and minimap from the saved BDO UI layout. Capture Setup includes a live UI map.
- Loot capture follows saved position changes and re-establishes its baseline when the active area moves. The quest reader follows the saved widget and refreshes its cached card after a move.
- Saved-layout detection requires a visible game window, matching saved resolution and a unique personal loot feed. Save changes in BDO Edit UI. Manual selection remains available.
- Glyph recognition remains experimental. Live tracking accuracy above 99.7% has not been established.

# 1.13.0-rc.36 — Detailed craft tracking and estimated quest alerts

- Timer-only mode can estimate when to check a guild quest using verified progress or an entered units-per-craft assumption. It never marks estimated completion as verified.
- Detailed mode rechecks visible tools and guild cards, records configured craft loot, and corrects timer drift over 15 seconds after a verified read. Unavailable capture returns the timer to estimates.
- A second verified Complete reading after at least 20 seconds can remind the user to claim a mission.

# 1.13.0-rc.35 — Dock-first desktop

- Vision opens on the dock. Tracking opens the existing MainWin beside it.
- Native Craft and workspace panels switch in one attached slot. Closing a panel preserves active tracking. Click-through startup keeps MainWin reachable.
- The Apps menu opens browser tools and provides an explicit Exit Vision command.

# 1.13.0-rc.34 — Live market and recipe workspace

- The web planner can fetch current NA and EU base-item quotes directly. Market lookup includes stock, last sale, lifetime trade count, and price history.
- Market shares its exact-ID quotes with recipe costs, shopping, production, and saved plans.
- Recipe Planner groups the existing tools into Overview, Ingredients, Production, Results, and Queue. Refresh prices and launch timers from the recipe header.

# 1.13.0-rc.33 — Crafting and Central Market workbench

- Inspect a craft item's regional quote, stock, makers and consumers by exact ID.
- Open the recipe's shopping basket to see quantities, stock shortfalls and required cash after owned stock.
- Compare modeled unit cost with the buy quote. Keep unknown prices and volume explicit.
- Separate Processing methods from Imperial crates. Show recipe economics on search cards and expose the full stage weight board from the recipe header.

# 1.13.0-rc.32 — Tool and loot reader coordination

- Withhold tool selection when competing counters conflict. Keep the previous timer as an estimate.
- Serialize tool and loot work, bound attempts, and discard late results.
- Bind craft loot attribution to the tool session present when the frame was captured.

# 1.13.0-rc.31 — Early craft estimates and Vision dock

- Craft silver/hour estimates start after 10 readable seconds. The existing reader temporarily shortens its interval for a new verified craft tool.
- Desktop workspaces use a shared slate and teal theme. Open native workspaces and the planner from the Vision/Grind overlay's Apps menu.

# 1.13.0-rc.30 — Tool-sized timers and inventory preview

- Recipe timers split at the configured full-tool capacity, from 3,000 to 5,000 uses.
- Crafting previews time and Life EXP from saved or pasted inventory counts.
- The craft overlay can show recorded craft loot next to durability.
- Desktop CP Intelligence exposes both calculation methods. Website CP opens on routes and break-even, with a separate target tab.
- Quest settings explain how to get completion and missing-mission reminders between paired scans.

# 1.13.0-rc.29 — Craft essentials (test candidate)

- Guild progress beside desktop tool durability, on the live overlay and in the
  automatic Current Craft card with tool time left. Retained readings are labeled
  last-seen; no guild progress is invented during hidden capture.
- Craft timer conflicts open the existing timer card and its Cancel action.
- CP route comparisons return to the top; Reach my target CP has a separate section.
- Fixed the live status strip taking a recipe grid column; recipe and planning
  panels align again. Narrow screens collapse to one column.
- Craft speed and pause/resume are available directly on the compact window.
  Pace changes settle old elapsed time before changing future estimates. Resume
  preserves the remaining tool uses.
- Covered-capture countdowns assume crafting continues at the displayed pace.
  The reported early alarm is not yet reproduced in live BDO; compare pace and
  actual durability tonight. Pauses and inaccurate pace can still cause drift.
- No extra OCR loop or new runtime dependency; all existing features retained.

Close the old Vision window, extract this ZIP to a fresh folder, then run
OPEN-BDO-VISION.bat. Your history stays in the existing profile. Keep your previous
release folder for rollback. This is a testing candidate, not a claim of universal
OCR accuracy or completed live-game acceptance.

# 1.13.0-rc.28 - Connected crafting companion (test candidate)

- Native CRAFT sidecar: real recipe search, linked/independent quantities, max
  packing, weight/tool limits, outputs, expected silver and explicit timer starts.
  The dedicated paired website tab owns the calculation engine; event-driven
  requests support background use without adding a capture or polling loop.
- Optional I-key inventory snapshots verify the Inventory/Weight widget, locate
  its row and cross-check Windows OCR with Tesseract. Currently weight only:
  icon identities and stack quantities remain unknown. Lite Use prevents capture.
  Includes a live Inventory reader/debug view and local snapshot backup.
- Craft forecasts remain separate from observed loot, can be disabled for gaps,
  and use matching tool sessions for remaining-value estimates. Lite Use retains
  estimates without enabling capture. Optional captured-unit milestone reveals.
- Timestamped grind session names; separate spot inference from two exact trash
  signatures, ambiguity handling, a spot selector and persisted evidence. The
  initial signatures cover Tungrad Ruins and Yzrahid Highlands; unknown stays unknown.
- Added compact read-only Fairy treasure desk from the shared 12-treasure catalog,
  recorded treasure-family finds and a full-vault shortcut. Website ownership is
  retained; native view does not infer piece variants or duplicate vault ownership.
- Added CP byproduct EXP and opportunity-cost pies using existing scenario data.
- All prior features and history retained. Live inventory opening, actual craft
  timing and fullscreen/mixed-display overlay behavior still need game testing.

# 1.13.0-rc.27 - A visible crafting desk and game overlays

- Kept all original features/pages; replaced native destination menus with visible
  groups and destination buttons, plus direct website Crafting/CP/Imperial links.
- Open crafting overview and ingredients by default, with a persistent quick-access
  bar for weight, map/timeline, production, outputs, tax, graphs, character and queue.
  Searchable recipes stay visible by default; calculations and timers are preserved.
- Added a website live context strip for tool/time, automatic craft, loot capture
  health and last-seen guild status through the existing bridge poll. Sharing stays optional.
- Added compact passive game HUD, saved monitor-aware snapping and drag feedback,
  dock buttons, click-through lock, tiled Big/Huge/Treasure reveals, bounded queue,
  optional sound, reduced motion, snooze and synthetic preview controls.
- Fresh guild completion now prompts for the next mission when crafting begins;
  state checks use the existing tick, and sound is deduplicated. Unknown remains unknown.
- Incomplete personal-loot reads get bounded two-pass physical-row recovery using
  the existing Windows helper. One private eight-row failure now reads eight exact
  rows instead of five; that replay took 0.75s, not a live accuracy/FPS guarantee.
- No new runtime dependency, background capture loop or gameplay input. User history
  is unchanged. Live drop recall, mixed-DPI snapping and quest alerts need game acceptance.

# 1.13.0-rc.26 - Map-first production planning

- Replaced the planner's primary screen with a connected recipe map, visible future
  products, a goal selector, ordered relative timeline and clickable stage details.
- Introduced a canonical cached item/recipe network shared by the planner: exact
  input slots, substitution conversions, main/rare producers and reverse consumers.
- Goal previews preserve the selected product's actual recipe/substitutions and
  leave saved inventory, Make/Buy choices and packing targets untouched.
- Stage timers use exact direct-input models and retain duplicate/chunk guards.
  Previous packing, economics and workshop tools remain in a disclosure underneath.
- Cooking and alchemy now have separate saved run limits: both default to current
  tool durability, with ingredient-only, hybrid-first-limit and manual alternatives.
  Reuse the existing tool feed; no new OCR or polling.
- Verified all 990 variants and actual Fruit Wine/Meal connections; no invented
  Fruit Wine-to-Balenos route. No new OCR, polling or runtime dependency.

# 1.13.0-rc.25 - Isolated starting-stock simulator and Crafting workspaces

- Added a separate whole-chain simulator: choose a final product and any upstream
  raw material or intermediate as the starting stock. Buy missing companions or
  require entered stock only, with shared branch allocation and fixed source supply.
- Show stages, expected final/side outputs, purchases, leftovers, one-more-craft
  limits, lazy time/cost graphs and labeled scenario export. Unknown prices remain
  unvalued; current packing, queues, inventory and timers are never edited.
- Separated Recipe planner, Chain simulator, Imperial turn-ins and Timers into
  focused workspaces, preserving the timer engine and exposing its active count.
- Added an optional large-chain card grid with expandable ingredient sidebar and
  full-make economics/time summary; it does not change the current planning route.
- No new OCR, runtime dependency or background polling. Added isolated-state and
  real shipped-UI regression coverage plus a standalone simulator preview.

# 1.13.0-rc.24 - Connected production line and linked packing

- Put the complete selected recipe chain above economics, with preparation-order
  steps, explicit feeds-to relationships, capacity badges and compact packing cards.
- Edit any ingredient to snap its companions to whole-craft ratios. Show leftovers,
  modeled LT fit/overflow and per-load timer guards; max-fill is one click.
- Use one normalized item/recipe graph with ID-based edges, selected substitutions,
  variants, cycle guards and bounded traversal. Existing downstream uses remain
  connected to the ordered production queue; no duplicated nested recipe catalog.
- Added real Sungnyung / Nurungji / Cooked Rice UI and graph regressions.
- No new runtime dependency, OCR call, capture or background polling.

# 1.13.0-rc.23 · Carry loads and forward production planning

- Added a weight-based packing calculator: entered max/current/reserved LT,
  optional carried ingredient quantities/tool limit, exact additional grab list,
  output accumulation models, load time, charts and export.
- Added cooking recipe rankings for longest carry run, most crafts per load and
  lightest ingredients, using the same character limits and recipe assumptions.
- Added downstream normal/rare product discovery, substitution-aware consumers,
  bounded multi-stage paths and production-route queueing.
- Kept outputs now feed subsequent plans once, without also counting them as
  sold. Added queue ordering and modeled remaining-stock balances.
- No OCR, weight polling or live inventory mutations added. Existing automatic
  crafting and tool/quest/loot behavior is preserved.

# 1.13.0-rc.22 · Automatic current-craft intelligence

- Detect cooking/alchemy recipe families from repeated accepted output and a
  verified active utensil. No recipe/session selection or Crafting mode needed.
- Show captured item value/hour, expected main+rare value/hour, scanned-tool value
  and remaining-durability value, plus explicit modeled ingredient-profit ranges.
- Add bounded current-price value graphs, output/coverage donuts and captured-unit
  milestones. Share the detected craft with the paired site only when sharing is on.
- Save inferred runs and event membership separately; never rewrite accepted
  quantities or original activity labels. Derive automatic craft labels for views
  and include those accepted events in optional crafting-timer earnings.
- Reuse the existing app tick and OCR. Exact recipe price lookup is cached and
  backgrounded. Capture gaps freeze measured time; Lite Use stops inference/extra OCR.

# 1.13.0-rc.21 · Simpler navigation and next actions

- Replaced the crowded desktop tab strip with Home/Craft/Grind/Quests and grouped
  Planning, History and Readers menus. All original page routes remain available.
- Workspace opens at Home and preserves your page when reopened. Loot tracking
  stays visible beside its status; redundant Home/footer navigation was removed.
- Cooking now leads with the next stage. Full stage lists, route comparisons and
  extra actions expand on request. The main timer action cannot skip intermediates.
- Native CP target graphs and Grind goal/streaming setup expand when wanted.
- No history schema, valuation, OCR decision or capture scheduling changes.

# 1.13.0-rc.20 · Cooking execution and richer session views

- Added explicit next-stage planning timers, duplicate-launch prevention and
  bounded full-chain lowest-priced substitution choices. Deep real meals and
  the exact Organic Feed variant are covered by shipped-page interaction tests.
- Added budget, time and expected-output donut charts and a teal palette accent.
- Added a dedicated cooking preview and manual acquisition guards for unknown
  processing methods; make-all avoids automatically selecting these exchanges.
- Added a compact native live grind window and independently opted-in local OBS
  output, with optional clock/loot widgets and stale/offline clearing.
- Added silver goals, current-price personal-best pacing, loot-value and
  observed/excluded-time donuts. No new OCR loops or chart packages.
- Recorded competitor gaps explicitly; this is not a claim of full app parity.

# 1.13.0-rc.19 · Multilevel cooking and alchemy workshop

- Added a production workshop with make-all/buy routes, recursive recipe choices,
  ordered intermediate batches, exact per-stage inputs and retained surplus.
- Added cash/economic-cost/time/profit route comparison, stage-time visualization,
  priced purchase bars and full production runbook export.
- Added a sequential manual preparation checklist with milestones. Changed stage
  quantities reset progress; checkboxes never write inventory, loot or earnings.
- Preserved recipe, mastery, rare yield, tax, processing, Imperial and queue models.
- No OCR decision behavior changed. Core reader regressions are required; these
  checks do not establish a live accuracy percentage.

# 1.13.0-rc.18 · CP targets, native Imperial and Workerman payback

- Added inverse target CP planning: each byproduct alone, owned mix, completed
  mix and balanced mix, with exact bundles, shortages, leftovers and opportunity cost.
- Added per-byproduct target lines and owned EXP coverage pies in browser and native CP.
- Expanded native CP with exchanges, curve, custom split, frontier, income stress
  graph, simulation recovery slider, affordable-target and payback-income solvers.
- Added the native Imperial tab with four recommendations, mastery, shared current
  CP, Guru filter, costs/payout/profit/daily totals and lazy advanced details/graphs.
- Native/browser Imperial calculations share data and are parity-tested across
  real recipes, mastery levels and stock conditions. Planning adds no OCR or polling.
- Added optional Workerman CP payback: pinned public reference, exact-ID cached
  market prices, full-job CP gating, declared costs/uptime, break-even days and
  recovery graphs in native CP Info and the paired browser. No extra OCR or polling.
- Preserved rc.17's structured core route and safe missing-quest reminders.

# 1.13.0-rc.13 · Crafting Intelligence and market-first CP

- Replaced the mixed 114-entry recipe book with 990 attributed variants and 105 concrete substitution groups; compatible saved IDs are preserved.
- Added processing/imperial methods, mastery models, normal/rare/optional extra outputs, tax benefits, owned stock, recursive make/buy, production trees, shared queue surplus, EXP/weight, market-volume filters and lazy SVG analysis.
- Selected-plan quotes use exact item IDs and the existing cache. An optional streamed whole-recipe market snapshot adds fourteen-day daily-average volume, with bounded requests and no polling/OCR loop.
- CP defaults to material exchanges; NPC selling is optional. Unknown market opportunities withhold payoff/graphs; leftovers remain in inventory. Offline previews use dated prices, never a simulated live feed.
- Shared models link resolved ingredients, region and locked recursive input costs into native sessions. Removed redundant legacy profit controls and independent fallback arithmetic.
- Added a linked Markdown-backed project paper with explicit fictional narrative disclosure and scoped evidence, plus developer documentation and a reference matrix.

# BDO Vision 1.13.0-rc.12 - Deeper decisions, reliable reader handoffs

CP Info now separates Decision, Payback, Milestones and Model in the native app. The browser adds a signed recovery chart, 30/90/180/365/730-day income targets, cautious/base/strong scenarios, nine cost/income stress cases, an affordable whole-CP target search, detailed outcome ledgers and explicitly simulated recovery checkpoints. Setup costs, uptime, delay, ramp-up, whole-project income and cash reserves are modeled. Advanced controls stay collapsed. Opening Full Planner imports the native scenario on demand. No CP background work or new OCR loop is added.

Tool acquisition prioritizes a bounded Place Mode / durability-bar label fast path. Generic family recovery never repairs numeric digits. Current bar fill is checked from each new field capture; per-digit glyph boxes are discarded after their one-frame use, with a complete-field contrast fallback for later readings. Established timers keep running on uncertain captures, and confirmed use still holds tool OCR until countdown zero. Existing timed evidence can be reused when its capture interval meets the same checks.

Quest acquisition tries focused gold-heading cards first while preserving the full width of wrapped counters, then uses the existing broad/completion fallback within its budget. Busy paired snapshots queue briefly rather than being silently skipped. Tracking-off, queued, partial and frozen snapshots have distinct states and actions. Optional **Smart quest watch** checks only while the craft timer runs, defaults off, reuses exact verified pixels and stops in Lite Use. It reacquires the wider widget if the focused card stops verifying. Completion remains literal and two-pass; no hidden progress is inferred.

Standalone Windows packages include Python. Use OPEN-BDO-VISION.bat / desktop BDO-Vision.exe, never the source RUN.bat for normal user installs. Prior ZIPs and user profiles remain separate and preserved.

## Previous candidate notes

# BDO Vision 1.13.0-rc.11 - CP Intelligence

Native **CP Info** and the paired planner **CP Intelligence** compare Mysterious Catalyst, Witch's Delicacy and Blush Leaf cash-outs with CP, target-then-cash and custom splits. They use complete batches, dated current CP brackets, actual existing market quotes, untaxed NPC baselines and explicit market retention. Missing quotes remain unpriced. Graphs compare initial cash, modeled incremental income and the allocation frontier; all assumptions and sources are visible. No independent price editor or invented automatic CP income is added.

The optional **Read CP once** captures only the default HUD CP group, requires two OCR passes to agree on unused/total/progress, and preserves inputs on uncertain, covered or non-game reads. It is blocked by Lite Use, runs below normal priority, shares the equipment reader gate and yields to active tool/loot OCR. It has no automatic retry or idle polling. CP OCR reader debugging shows the actual crop and both outputs in memory. Custom HUD positions may require manual input; screenshot checks do not prove every live layout.

The offline demo is a calculator with clearly labeled example stock and verified NPC values. It has no screen access or live market connection. Native and browser scenario stores are local and separate. Existing loot, Big Drops, guild and crafting timer behavior is preserved; modeled CP outcomes never become loot history.

## Previous candidate · 1.13.0-rc.10

Individual item quotes strictly above 1B produce Big Drops; above 10B produce Huge Drops. Full treasure materials and map/compass/telescope/ring components receive recognition even when unpriced. Kabua's Artifact is distinguished from its fragments. Large stacks of cheap trash and known crafting outputs cannot qualify by stack value.

The native Big Drops tab and optional shared website have a drop journal, item details, source links, recorded value and time-to-drop when actually captured. An optional passive native reveal closes automatically; it does not activate the game overlay window or start another OCR loop. Historical recorded finds appear without replaying notifications. Delayed quotes can promote up to 32 recent pending finds using their original observed time.

Heat compares recorded Big Drop event pace with prior same-spot runs once there are 3 eligible completed runs, 2 observed hours and 5 qualifying events. Below that sample, labeled burst momentum celebrates clusters of big finds. ON FIRE says: "You're on fire. Strike while the iron is hot!" It celebrates past outcomes and never implies better future odds. The rarity shelf uses your own qualified observed hours, not fabricated global drop probabilities. Repeatedly unpriced or ambiguous variant details stay unknown.

No additional capture worker, price request, polling loop or runtime dependency. Journal display is bounded to 40 records; aggregate totals remain complete. Existing timer-only/Lite and paired quest policies are retained. The standalone interactive preview is clearly synthetic and blocks network access.

# BDO Vision 1.13.0-rc.9 - Scan once, keep the countdown, retain last-seen quests

- A missed active-tool match no longer silently pauses an established countdown. It continues as an explicitly labeled estimate; misses never start a timer or resume a manual pause.
- In normal mode, repeated verified use or a valid two-frame comparison stops tool OCR until the countdown reaches zero. The warning alarm does not rearm scans. Manual SCAN & TRACK overrides the hold for a new reading.
- Lite Use guarantees startup discovery even with older disabled scanner preferences. It accepts an initial verified positional reading without an additional use-comparison capture, then stops all further automatic OCR, including after timer expiry. Switching an already verified running timer to Lite Use reuses it without another scan.
- Optional Guild/Daily/Bonus reading is retained and paired only with a tool attempt, including Lite startup. It reuses the full tool capture when available; a cached-crop tool read can take one bounded quest crop. The countdown starts before quest OCR finishes. Values and completion remain last seen, with no independent quest polling or extrapolation. READ NOW triggers a paired tool scan.
- Tool labels found with unreadable durability have a distinct state from no labels located. Neither state claims the player has left the residence or stopped crafting.
- Removed independent quest wakeups, skipped Lite loot setup checks and reduced idle controller wakeups/status writes. Loot's own setting continues outside Lite Use. No new runtime dependency or capture loop.

# BDO Vision 1.13.0-rc.8 - Visible guild completion and camera-angle recovery

Quests and Home now show **Guild quest: Complete** from the game's completed-widget message, including its wrapped reward instruction when the heading is covered. Completion is verified by the existing two OCR passes, persists, alerts once, and travels with last-seen planner timer receipts. The last numeric counter is preserved, never changed to an invented total. Quest Debug exposes the recognized message. Ordinary personal completed quests do not complete a guild mission.

Tool discovery can recover white labels against stone walls and select a verified label just above Place Mode after camera tilt. Two numeric votes, ambiguity checks, zero-counter guards and the existing work budget remain. The extra text-mask passes run only after failed ordinary discovery; completion adds no OCR pass or polling loop.

# BDO Vision 1.13.0-rc.7 - Compact startup and protected tool readings

Enabled loot tracking no longer opens the large activity workspace at startup. The compact tracker appears on its own; Workspace and other navigation open the detailed pages on demand. Background recording retains its existing enabled state. This avoids constructing history tables simply to start tracking. Includes the near-empty tool confidence fix and compact, fully scrollable platform.

# BDO Vision 1.13.0-rc.6 - Reliable text when a bar track is fragmentary

The final live check exposed a nearly-empty tool whose text read 353/5000 correctly, but the dark track was measured only halfway and produced a false 17% fill. Fragmentary tracks can still locate labels; only sufficiently complete tracks provide a percentage veto. The same private frame now selects 353/5000 in about two seconds with ten OCR calls. Numeric consensus, full-label checks, Place Mode and use confirmation remain. Includes the compact, fully scrollable rc.5 interface.

# BDO Vision 1.13.0-rc.5 - Compact tracker and bounded tool discovery

Final sizing also reduces Silver/Guild headline values, Grind/Insights cards, table rows and tab padding. Settings and full-image windows open smaller, and detailed text wraps within the narrower workspace. Silver, Grind, Insights, Sessions and Quests scroll as complete pages, keeping lower controls and footnotes reachable at smaller heights.

The main tracker now defaults to 380×560 instead of 600×900, with smaller typography/controls and advanced actions behind More controls. Workspace defaults to 860×650 instead of 1000×900. Tool/debug windows and previews are smaller; detailed pages remain scrollable. The main layout is isolated in readable main_ui.py so future visual editing does not disturb OCR logic.

Tool discovery skips gold scene trim with fewer than 12 white title pixels before launching OCR, using the existing glyph-mask criterion. This candidate filter retains numeric consensus/context checks. Duplicate partial locators inside a verified numeric field no longer appear as a separate unreadable tool. Fairy output now uses deterministic LF bytes on Windows, fixing its GitHub reproducibility regression.

A rejected live frame exposed a damaged slash being included in the maximum digit crop. A bounded whole-field white-glyph fallback now requires two identical complete literal pairs plus independent bar-fill agreement. It recovers 2447/5000 on that private frame without digit repair. Successful fields retain the efficient two-pass mask mode for later reads. Other conflicts remain unknown.

# Previous candidate: 1.13.0-rc.3 - Integrated workspace and guarded tool readings

Release identity now reads the shipped VERSION file for source, installed and frozen builds. The extracted-package check rejects an executable/manifest/source version mismatch. This corrects the stale visible version discovered while checking rc.2; earlier candidate archives are retained.

Visual review reduced repeated header detail, moved OCR-specific instructions/readouts into Live, kept recording state visible globally, renamed the populated Crafts page to Workshop, applied the shared dark-purple tab style to nested economics panels, and increased economic explanation typography.

Home brings reader availability, session state, a daily recorded-unit goal and persistent quiet milestones together. Capture Setup starts collapsed. Workshop links accepted session output to the existing recipe and exact market quotes, applies the planner's yield/tax/expense model, and shows modeled net value, ingredients, observed/excluded time and a bounded gross/net graph. Finished crafting sessions freeze those assumptions. Manual daily estimates remain a separate scope. Material consumption is yield-based, not verified inventory usage; missing prices withhold profit.

Tool numeric readings and exact-pixel cache hits must agree with fresh full-label/bar context. Conflicting clipped-digit readings are rejected with visible evidence instead of repaired. Large same-field drops trigger reacquisition, and suspicious identity changes need use evidence. Place Mode and the existing independent wear checks remain. Regression coverage includes real numeric OCR at multiple font sizes; live-game acceptance across camera/scale changes remains required.

Lite Use stops repeated capture checks, quote refresh, ledger publication and session saves after its paused transition. Home totals aggregate in SQLite; shared Grind history is bounded to 30 runs. No new runtime or chart dependency is added. Fairy supports reviewed, deduplicated completed-run journal receipts without invented kills or ownership. Developer/test profiles start empty instead of importing legacy history. A new linked handbook chapter documents all contracts. Older packages and stable 1.12.0 remain unchanged.

# BDO Vision 1.12.1-rc.7 - Automatic tool-to-tool continuation

Supports the alarm workflow: move to another tool or go to the bank. A different high-durability tool near exhaustion needs repeated verified use before resetting the timer; confirmed consumption outranks an idle neighbor selected by Place Mode. Initial positional selection remains fast. Idle or unreadable replacements do not acquire a new countdown merely because the previous tool approaches zero. No extra OCR passes are added. Includes the guarded timer reset from rc.6.

# BDO Vision 1.12.1-rc.6 - Preserve the nearly-empty tool countdown

Prevents a newly positioned high-durability tool from bypassing the existing timer baseline near exhaustion. A different tool must show repeated consumption before replacing a nearly-empty timer, unless the user explicitly requests a fresh scan. Covers the reported 5/4/3-to2993 jump. Ordinary tracking, initial scans and confirmed replacement use remain unchanged. This is a targeted guard, not a claim that the exact live OCR misread has been reproduced.

# BDO Vision 1.12.1-rc.5 - OCR diagnosis and low-durability tool fix

Both reader viewers add full-size source inspection, hold-frame control, bounded attempt history and explicit failure details. Quest previews appear before recognition and stream partial pass text so timeouts retain useful evidence. Short gold fills with dark tracks against gray walls can now locate low-durability tools; the private live-frame replay changes from no tools to635/3000 and917/3000 with635 selected by Place Mode. Quest failures retry sooner with bounded backoff. Foreground/occlusion protection and numeric consensus remain. Live post-install acceptance is still required; no perfect OCR claim.

# BDO Vision 1.12.1-rc.4 - Fairy Codex platform integration

Includes pinned Fairy Codex V36.1 from main commit99633c300ea69e06d111fdd54d9b493ab0a01bd2, native/planner navigation, optional same-origin recorded-loot display and exact treasure-name matches. No new OCR, automatic ownership, pity conversion or inferred kill count. Public-site Fairy progress requires explicit export/import because browser origins differ. The complete remaining platform acceptance checklist is in docs/PLATFORM-RELEASE-PLAN.md.

# BDO Vision 1.12.1-rc.3 - Workshop profit breakdown

Shows recorded gross item value less sale tax/fees, ingredient spend TODAY and other costs TODAY. Inputs are explicit daily assumptions, not automatic recipe reconciliation. Missing inputs or unpriced output withhold modeled profit. Use the recipe planner for ingredient/yield planning. Includes integrated Workshop, graphs, tool debugging and strict timer-only Lite Use.

# BDO Vision 1.12.1-rc.2 — integrated workshop and timer-only mode



Adds a Workshop dashboard with recorded output, bounded graphs, market item value and milestones; direct workspace navigation; tool debugging that retains captures on timeout and shows comparison input; and expanded Place Mode search when the central header misses. Guild recognition is unchanged. Lite Use pauses loot, quest and equipment OCR immediately, obtains initial tool durability, then stops automatic tool OCR while the estimated timer continues. Existing enabled preferences are preserved. Work already in progress may finish; stale loot/quest results are discarded. Recognition remains conservative and cannot guarantee every frame.



# BDO Vision 1.12.1-rc.1 — OCR inspection and Developer Handbook



Tool Reader and Quests each include an optional Live OCR Reader showing actual input, recognized text and acceptance/rejection evidence. No extra scan loop or persistent screenshots are added. Tool position selection excludes empty/unverified fields; a changing neighbor cannot confirm a conflicting Place Mode choice. Guild fallback can read the focused objective in both wrapped layouts within its existing budget. Unreadable bright/overlapping text can still be rejected; this is not a perfect-accuracy claim.



Developer tools add isolated launches, selected tests and a linked offline handbook with source pages, symbol search, settings/schema references, feature recipes and release/recovery guidance. Build with `python dev.py docs`; use `python dev.py check` for the full development gate. The handbook is separate from the gameplay runtime. Existing published 1.12.0 packages are retained unchanged.



# BDO Vision 1.12.0 — first release



Includes immediate Place Mode-based selection from verified OCR, subsequent use confirmation, timed tool comparison, independent Guild/Daily/Bonus objective counts, wrapped counters, last-seen guild information on planner sends and protected history. Warnings default to guild 95% and ten seconds. Real reference captures cover numerator on either objective line. OCR can still fail over bright or overlapping text; unresolved values are labeled rather than invented. Live tool recognition was confirmed by the user and the running app at 2655/3000. Separate Tesseract English and visible readable game text remain required.



# BDO Vision 1.12.0-rc.10 — start from Place Mode selection



A verified counter near the Place Mode control starts the countdown on the first scan, before wear confirmation. The next scan is due after 1.5 seconds; repeated use or the timed comparison confirms selection. The native view distinguishes selected by position from confirmed by use. Equal-position ambiguity stays unresolved. All rc.9 quest objectives, last-seen planner receipts, warnings and history protection remain. OCR processing still takes time; this does not promise zero-latency recognition or perfect accuracy.



# BDO Vision 1.12.0-rc.9 — active-tool comparison and quest objectives



Tool discovery first checks a small residence header for Place Mode, then reads the label band relative to that control. Character and broad discovery remain fallbacks. When no tool is confirmed, two batches of known label crops are captured 1.5 seconds apart, before OCR. Every field must verify, title masks must stay stable, and exactly one plausible decrease may confirm an active tool. Changes to multiple tools, moved labels, missing fields and large jumps remain uncertain. The comparison shares the six-second work budget and has a fifteen-second cooldown; confirmed monitoring adds no pair. Images are transient crops, not a continuous full-screen recorder.



Quest parsing reads the whole objective block, allowing the numerator to move between its two display lines and allowing additional OCR line breaks. Daily and Bonus objectives have independent last-verified progress rows and completion alerts, using the same worker and bounded read budget. Focused title/body reads recover missing Daily/Bonus captions. Uncovered quest areas can be read while Vision is in front; covered or minimized areas pause. A due quest read gets a turn after existing reader work finishes. A refilled mission countdown plus two consistent reads can confirm a new guild mission without claiming the prior mission completed. Legacy saved missions from earlier builds migrate only after two consistent visible counters with their mission countdown; the previous partial snapshot is archived.



Sending a craft now includes a bounded guild receipt: last verified current/target, objective and timestamp. The planner timer labels it Last seen and never extrapolates quest progress. Optional loot-sharing behavior is retained.



Private saved captures verify both 13/600 and 184/600 placements, plus Daily 20/100 and Bonus 8/100 or 2/100. The Place Mode search recovers the 2623/3000 field in the latest camera layout. One saved bright-window JPEG still fails quest consensus and stays unverified. Real captures remain local; these regressions do not prove every background, resolution or live completion. Warning defaults remain 95% and ten seconds. Full efficiency rebuild remains deferred.



# BDO Vision 1.12.0-rc.8 — right-side guild counter punctuation



Warnings default closer to completion: guild quest at 95%, tool timer at 10 seconds remaining. Both remain editable.



The follow-up live test showed 525/600 on both the yellow notice and the right-side objective. OCR of the white counter produced an unmatched opening quote after the slash. The scoped counter pattern now accepts that separator punctuation while retaining literal digits, strict numeric boundaries and the existing two-pass consensus. Captured 362/600 and 525/600 both read successfully; damaged goal digits remain rejected. The estimate column, durability reader, timer and loot behavior are unchanged from rc.7. No separate yellow-notice scanner is added: it duplicates the right-side polling and has not shown a measured benefit worth more capture work.



# BDO Vision 1.12.0-rc.7 — tool-reader estimate column



Adds a clearly labeled estimated-durability column beside the verified value. For the confirmed active tool it subtracts whole uses since the existing last-read timestamp, using observed seconds/use or the configured craft speed. At one use/second this is verified durability minus integer seconds since read. Other tools retain their verified count. The estimate assumes crafting continues, including while capture is paused, clamps at zero and never becomes an OCR measurement or recorded loot. It uses the existing visible-window refresh and adds no scan, worker, polling timer or dependency. Tool recognition and the working crafting timer are unchanged. Includes the rc.6 guild separator fix.



# BDO Vision 1.12.0-rc.6 — small guild counter compatibility fix



The live test exposed a counter read as `362'//600`. Normalize only this separator punctuation inside the already scoped guild objective, preserving every digit and requiring the existing two-pass agreement. The same captured frame now reads 362/600; damaged digits, negative goals and three slashes remain rejected. Durability discovery, active-tool selection, timers and loot recording are unchanged from rc.5, which remains available as a fallback.



During the rc.5 live check the active tool retained its identity at 2240 then 2163/3000 and an empty neighbor was identified separately. This confirms that sequence; it is not a guarantee for every camera view. Guild live verification of rc.6 is recorded separately after installation.



# BDO Vision 1.12.0-rc.5 — recover difficult gold mission headings



The next real near-finish frame read 593/600 but lost the low-contrast gold guild heading. A bounded focused heading pass now supplies context only when it reads the alchemy guild caption, while both independent objective reads still have to agree. Narrow, harmless separator punctuation is normalized inside the scoped objective; damaged digits remain unresolved. The real 184 → 593/600 replay produces one near warning and no duplicate. New-quest 13/600 was observed separately; actual completion was not forced or assumed. rc.4 remains preserved in the local version library.



# BDO Vision 1.12.0-rc.4 — alchemy Guild Quest and automatic-reader fixes



Optional native Guild Quest tracking reads the visible alchemy guild objective, keeps saved progress, displays remaining units and observed pace, and alerts once near the configured percentage and once at completion. Default warning is 90%. Restarting does not repeat old alerts. New quests archive previous progress; an automatic reset after confirmed completion needs two separate readings. Defaults off, with no guild polling/worker while disabled. Default right-hand widget reads have an optional custom-area fallback, bounded crops, paired OCR consensus and short exact-frame reuse. No game inputs or inferred shared-guild credit are added.



The automatic tool reader fixes Tesseract quote parsing, uses a wider character-relative search band, supplements it with thin gold-line candidates and character-level number positions, and merges duplicate locators conservatively. Small crop alignment retries remain bounded. Conflicting counters remain unreadable, and partially hidden names stay unresolved. Saved live captures now recover 2,910/3,000 and 2,287/3,000 missed by the prior discovery path. Existing successful 2,890/3,000, 100/3,000, 95/3,000 and 82/3,000 readings remain regression targets. Crafting timers and their planner synchronization are preserved.



Actual guild-widget capture: Mysterious Catalyst 184/600 agreed in both OCR passes while nearby personal-quest 2/100 was excluded. Alert thresholds, persistence and resets are tested with generated data; this does not claim an actual guild mission was completed during testing. See docs/RELEASE-READINESS.md.



# BDO Vision 1.12.0-rc.3 — reduce paused/background work



The final installed-app check exposed repeated desktop-wide process searches from visibility consumers while BDO was behind other windows. A bounded five-second discovery cache now shares those results. Cached game identities are revalidated, current coverage is always checked, and foreground BDO bypasses negative results immediately. Tray restoration and keyboard helpers retain fresh discovery. Twelve background checks on this desktop fell from 133 ms / 125 ms CPU to 13 ms / 16 ms CPU, with identical unavailable results. This is a helper benchmark, not a total-app or FPS measurement. Silver tables no longer move every row when their content is unchanged; capture status still refreshes every second. All rc.2 reader and UI fixes remain included.



# BDO Vision 1.12.0-rc.2 — tool reader reliability and polish



Shows readable counters before a tool is confirmed, with explicit capture states, reading ages, a scrollable tool list and bounded local diagnostics. Reduces difficult-frame numeric retries, detects camera shifts from tiny title masks, handles split fraction tokens and retains identity through one missed frame without reporting a hidden tool as active. Two consecutive misses reset use evidence. Returning to BDO rechecks immediately; empty searches retry briefly before backing off. Main controls scroll on smaller windows. Existing loot, silver, crafting, grind, gear and history are preserved.



On three saved BDO frames, difficult reads fell from 13/17 OCR calls to 5/5; the candidate recovered an additional empty-tool counter. Identical cached fields took zero OCR calls during the eight-second cache window. This small replay is not a full accuracy or FPS benchmark; visible labels and separate Tesseract English remain required.



# BDO Vision 1.12.0-rc.1 — automatic durability and active tools



Adds automatic discovery of visible cooking/alchemy labels without drawing a region, a nearby-tools window, focused numeric consensus and active-tool evidence from repeated durability loss. Uses a character-based search prior and Place Mode fallback; reacquires after camera movement. Names and active identities remain unresolved when visual evidence is insufficient. New per-pass work bounds preserve the existing lightweight worker policy. Stable 1.11.1 remains available as a fallback.



# BDO Vision 1.11.1 — grind/craft performance and local security



Keeps the complete tracker and Gear Studio. Shares text-mask analysis, caps each OCR worker to one thread at below-normal priority, reuses only complete identical text reads briefly, makes screenshot diagnostics opt-in, rejects oversized capture selections and suppresses unrelated tool OCR while grinding. Tightens localhost origins and Host checks, bounds request workers/timeouts, rejects malformed bodies and escapes market text. Includes a short start guide, protected history and release evidence.



See docs/PERFORMANCE-AND-SECURITY.md for measured results and limits; no zero-overhead, perfect OCR or icon-only import claim.



# BDO Vision 1.11.0-rc.3 — accessible Windows release and version library



Adds an on-demand local release library with downloadable packages, committed source identities, SHA-256 and complete manifest verification, clean-source checkpoints, testing instructions and profile-safe recovery guidance. Preserves the full tracker and reviewed tooltip Gear Studio. Icon-only equipment recognition remains an experiment outside this release. Tesseract English is still installed separately.



# BDO Vision 1.11.0-rc.2 — equipment import fixes



Removes the first-150-lines parser cutoff, accepts rank words without parentheses and Slumbering Origin adjective ranks, ignores description-only item mentions, and adds a focused tooltip-header retry. Edge-aware sweep captures preserve a full-height tooltip area at common resolutions, bounded to twelve 1280×1440 grayscale frames. A small verified Kharazad supplement uses exact local catalog IDs, retains 0–10 enhancement choices and remains explicitly unpriced. Named Slumbering Origin levels can remain editable during quote outages. No changes to loot OCR, counting, silver history, sessions, crafting or grind logic.



## Previous candidate: 1.11.0-rc.1 — Gear Studio



Adds a market-backed equipment builder to the existing full app, without replacing its loot, silver, session, crafting, grind or tray features. Equipment and target sets are separately editable; quotes use actual item IDs and enhancement intervals. Builds can be exported and explicitly backed up in the protected Windows profile, retaining a previous copy.



User-operated three-second tooltip sweeps capture a bounded set of pointer-adjacent frames, then run one on-demand OCR worker and show a mandatory review list. No automatic game input, screenshot upload or idle OCR polling is added. The separate native-reader lab is not the installed app. Live sweep coverage is still being tested; icon-only import and full AP/DP simulation are not claimed. Cloudflare Worker + D1 backend design is documented, not deployed.



## Previous candidate: 1.10.0-rc.3 — item extraction audit fixes



A wider extraction audit found and fixed malformed quantity handling, mixed-message omissions, bundle names containing xN, failure words inside valid item names, and harmless OCR punctuation around personal notifications. Existing captures, OCR masks, consensus rules, crafting tools and protected history remain unchanged.



141 Windows regression tests include matrix and scrolling checks. The full audit additionally checks 59,372 catalog names and 83 saved frames. Image recognition still has measurable misses: see [the extraction audit and its limits](docs/EXTRACTION-AUDIT.md). This candidate does not claim perfect OCR.



## Previous release: 1.10.0-rc.2



# BDO Vision 1.10.0-rc.2 — Crafting Studio



Adds material costs and modeled net profit, yield/timing assumptions, exact recipe market quotes, inventory-aware recursive shopping, production plans, comparisons, graphs and recorded-silver goals. Optional blocked-capture projections stay separate from confirmed loot and apply only to crafting.



The Windows app keeps the existing OCR, tray controls and protected history. No new runtime or chart dependencies. Timer valuation was about 79% faster on a synthetic 100,000-event ledger; this is not a live OCR accuracy or whole-app memory claim. See [features, measurements and deeper code review](docs/CRAFTING-STUDIO-REVIEW.md).



128 Windows regression tests, JavaScript checks and an extracted-EXE OCR check are required for this unsigned friend-test candidate. The public crafting demo uses example data and no live screen access.



## Previous release: 1.9.0-rc.1



# BDO Vision 1.9.0-rc.1 — efficiency and friend demo



Moves the full item catalog to a bounded-memory disk index, preserves exact item identities, reuses pixel-color classification, skips unnecessary hidden preview/history work, and reduces unchanged-baseline writes. Adds a one-directory Windows application, generated-art packaging, checksums and an extracted-application OCR check. The browser demo uses labeled simulated data.



See docs/FRIEND-TEST.md for setup and docs/PERFORMANCE-RC1.md for measured results. Tesseract is installed separately. This is an unsigned release candidate; remaining missed-loot cases require labeled live comparison.



## Previous release: 1.8.1



Improves outlined loot-message OCR on moving scenery, ordered message agreement, unreadable-row recovery and broken-quantity rejection. Loot scans no longer wait for durability OCR. A 0.5-second target is available, with actual capture/processing timing shown. Existing silver valuation, planner sharing, sessions, history and tray controls are preserved.



113 Windows regressions passed locally. See docs/RELEASE-1.8.1.md for findings, evidence and remaining limitations. Source packages include generated assets, a release manifest and SHA-256 checksum; personal captures and databases are excluded.



## Previous release: 1.7.1



## Open the app

Use the BDO Vision desktop shortcut. INSTALL.bat installs the application files and creates that shortcut. RUN.bat also works from the project. Opening another updated copy restores the same running app rather than creating another ledger.



## Your history

History, preferences, market quotes and sessions are saved in %USERPROFILE%/.bdo-vision, outside ZIP/extraction folders. Startup and updates create verified SQLite backups. Settings includes Back up history. Earlier recovered installation histories remain separately archived so overlapping game captures are not counted twice. The prepared local installation uses your recovered working history. A clean release does not include personal data; it automatically uses the existing protected profile on your PC.



## Silver and active timers

Optional sharing remains off for a fresh user and preserves existing preferences on upgrade. With sharing enabled, the website's active craft timer measures new recorded drops from the point it attaches, not your entire daily history. It shows market value, silver per observed hour, observed time, excluded time, and the formula. A single timer owns the live earnings measurement. Frozen timers retain their last recorded results.



Recorded value = sum(new captured quantity x matching market or verified NPC unit value).

Silver/hour = recorded value / observed seconds x 3,600 (after 60 observed seconds).



Blocked, minimized, stale, unreadable and offline capture time is excluded from observation. Readable periods with zero drops still count. Missing drops are not estimated. The craft countdown is a separate estimate of game progress and continues while earnings measurement is paused. Market value is before costs and fees, not a confirmed sale or net profit. Unpriced items are excluded from a labeled partial total. Unlisted loot uses a published NPC sell value from BDO Codex only when both item ID and item name match. Vendor values are labeled separately, cached locally, and never replace an available Central Market quote. Items without a verified value remain unpriced.



## Grind tracker

Use the Grind tab in Vision, or Vision Grind Tracker on the website. Start a named spot/route, pause/resume and finish a run. Both surfaces control the same saved session. Captured loot feeds the run automatically. Results include observed-time silver/hour, excluded time and coverage, rare-notice units, loot pulse, run history and optional treasure-pursuit progress. Three completed runs at the same spot unlock a personal median benchmark. The website exports CSV and a purple/black PNG recap; the native app exports session CSV. Nothing is uploaded automatically.



## Capture quality

Item names are checked against the downloaded item database. Unmatched screen text is retained in read-only diagnostics and excluded from new loot counts. Recent notification baselines survive restarts to reduce duplicate popups. Normal/rare elixir variants remain separate. OCR is observational: short-lived or unreadable drops can still be missed, and capture gaps reduce coverage. English client text is currently supported.



## Preserved features

The existing recipe catalog, ingredient view, Central Market interface, durability OCR, planner bridge, timer, tray controls and recorded session history are retained. No separate editable-price system was added.



## Validation

108 isolated Python regression tests passed, including real native widget construction, screenshot OCR fixtures, identity matching, optional sharing, capture clocks, timer ranges, session price snapshots, duplicate-popup recovery, persistent-profile migration and website commands applied to the native controller. Planner scripts compile. An isolated browser test verified 297,200 silver from five new sample drops, exclusion of older history, covered-capture pauses, expanded formula stability, grind controls, treasure progress and saved recap data. Synthetic browser-test data never enters the real profile.

