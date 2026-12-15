# 37 · Native planner host, Home, Big Drops, CP, Imperial, Market, Fairy, Gear and Workerman views

`vision planner` opens the first native planner surface in the Rust engine. Its
views are **Home** (a read-only profile snapshot and the default view), **Big
Drops** (read-only), **CP Intelligence** (the imported plan,
cached market quotes and local target and count inputs), **Imperial** (cached
exact prices, buy/craft rankings and potential delivery totals), **Market**
(region-scoped cached quotes with unknown-price states and an explicit cache
reload), **Fairy Codex** (the bundled treasure catalog plus accepted recorded
treasure-family finds), **Gear Studio** (the imported browser builds with current
and target slots) and **Workerman** (the cached public reference plus modeled
worker income and CP payback). It is a preview, not the production planner: the
Python app and the
browser planner remain the shipped UI, and the engine is not the release binary.

## Ownership

| Layer | Owns |
| --- | --- |
| `engine/crates/vision-ui/src/planner.rs` | Page types (Home snapshot, Big Drops, CP with target/count inputs, cached quotes and the mixed target plan, Imperial rankings with local filters, Market rows with region and unknown states, Fairy catalog, Gear builds and Workerman), host model, focus, selection, layout, formatting and pure tests. It has no profile, capture, SQLite or network handle. |
| `engine/crates/vision-ui/src/planner/home_view.rs` | The pure Home page model, goal/milestone/session/reader formatting and scrollable detail lines. It never opens SQLite, reads settings or writes a profile. |
| `engine/crates/vision-ui/src/planner/gear_view.rs` | The pure Gear Studio page model: imported builds, active build, current/target slots, enhancement and unknown states. It never opens a profile or writes. |
| `engine/crates/vision-ui/src/planner/workerman_view.rs` | Read-only Workerman page model, missing-value states, output rows and pure tests. It builds typed rows from source job/model fields and formats them without file or network access. |
| `engine/crates/vision-ui/src/planner_window.rs` | The shared Win32 window, GDI drawing, keyboard and mouse input, focus, scrolling and DPI changes. |
| `engine/crates/vision-ui/src/planner_window/home.rs` | Home summary cards, session table, detail rail and wheel routing for the shared Win32 window. It reads only the loaded `HomePage` and never opens SQLite or settings. |
| `engine/crates/vision-planners/src/home.rs` | The read-only Home snapshot from the profile ledger and `settings.json`: accepted totals, daily goal, derived milestones, recent sessions, reader settings, latest loot and saved activity. It never writes or creates a table, file or reward. |
| `engine/crates/vision-planners/src/profile.rs` | The shared read-only journal, Big Drops snapshot projection, grouped treasure totals and the in-memory snapshot cache. |
| `engine/crates/vision-planners/src/fairy.rs` | Fairy catalog name matching, run receipts and the recorded treasure-family filter used by the desk. |
| `engine/crates/vision-planners/src/browser_state.rs` | Sanitizes browser `localStorage` and the combined planner-state export. |
| `engine/crates/vision-planners/src/native_state.rs` | The bounded, atomic `planner-state.json` reader and writer. |
| `engine/crates/vision-planners/src/workerman.rs` | Cached public Workerman reference validation, exact quote identities and discrete-job CP payback. It never downloads the reference. |
| `engine/crates/vision-cli/src/planner.rs` | Supplies all eight pages to the host and owns the `vision planner` command; it reads the read-only Home snapshot, `planner-state.json`, the cached market quote tables, the cached Workerman reference and grouped accepted loot for Home, CP, Imperial, Market, Fairy, Gear and Workerman. |
| `engine/crates/vision-cli/src/state_import.rs` | Owns `vision import-state` and its dry-run report. |

The host shell is shared and has eight page types today. A new native view needs
a page type, a `PlannerSource` method, a layout region and a paint branch, not
only a `PlannerSection` variant. The views are Home, Big Drops, CP Intelligence,
Imperial, Market, Fairy Codex, Gear Studio and Workerman. CP and Imperial input
edits are page state; they are never a profile write. Gear is a read-only import
and Workerman is a read-only cached model: neither fetches, writes or runs OCR.
Market region browsing and cache reload are local page state
and read only the existing cache. The explicit **REFRESH QUOTES** action is the
one live path: it asks Arsha for the visible cached IDs and writes only the
shared quote cache.

## Command

```bash
./target/release/vision.exe planner
./target/release/vision.exe planner --profile build/my-dev-profile
```

The views read `<profile>/loot-history.sqlite3`, `<profile>/settings.json` and
`<profile>/planner-state.json` read-only. Home reads only the saved settings and
ledger snapshot and never changes either; live Python reader health is not
persisted there. The explicit Market live refresh is
the only writer; it writes only the quote cache. It does not create or migrate a
ledger, settings or planner-state file, and a CP or Imperial edit is not saved.
The Market view reads cached rows; **RELOAD CACHE** and R re-read that SQLite
cache and make no network request. **REFRESH QUOTES** and L are the explicit
live path: they fetch Arsha base quotes for the visible cached IDs, take the
profile lock only for the write, and update only the quote cache. Big Drops
shows **Journal unavailable** when the ledger cannot be read; it never shows
zero. The CP view reads cached quote tables from the same read-only database;
its quote lookup can also read distinct recorded item names for cache aliases,
but it does not show or change loot amounts, sessions or history. A quote read
error leaves its prices unknown without hiding the CP plan. When the quote table
is absent, curated treasures still show as Treasure and stay unpriced. Observed
time and a linked session come only from an existing `big_drop_moments` row.
The native Big Drops page also reads `insight_sessions`, `insight_members` and
the optional `grind_details` table read-only. Those tables supply heat and the
personal-rarity pace. It never creates or migrates them: a profile without the
insights schema still shows the journal and a **TROPHY SECURED** state, with no
invented pace. A snapshot is cached in memory until a fingerprint of loot,
quotes, sessions, memberships or moments changes. The bridge route remains
journal-only.

The local window has no optional-sharing gate. The browser route
`GET /big-drops` keeps its existing sharing gate and returns the same journal
shape from the same projection.

## Browser state import

The CP Intelligence page has **Export native state**. It writes
`bdo-vision-planner-state.json` with the saved planner keys:
`vision-gear-v1`, `vision.craft.studio.v1`, `vision.craft.roadmap.v1`,
`vision.craft.workspace.v1`, `vision.craft.simulator.v1` and
`vision-cp-plan-v1`. A JSON value is exported parsed; a plain string such as
the workflow value is exported as-is. A missing key is skipped; it is never
replaced by an invented value.

```bash
./target/release/vision.exe import-state \
  --file bdo-vision-planner-state.json \
  --profile build/my-dev-profile
```

The command accepts that combined file, a plain map of those `localStorage`
keys, the gear **Export builds** file, and the crafting **Export plans** file.
JSON string values are decoded; a plain workflow string stays a string. It writes
only `<profile>/planner-state.json`, atomically and with a 1 MiB bound; it never
opens or creates the loot ledger, a quote, or a table. `--dry-run` validates and
reports without writing. `--json` prints one machine-readable report.

An import with no usable key is an error and writes nothing. A file with more
than 4 MiB is rejected before it is parsed. A missing state file is `None` for a
view, and an unknown state schema is an error, not empty data. The CP, Imperial,
Gear and Workerman views consume this file; the other native views do not.

## Home view

The **Home** rail entry is the first and default view. It builds one read-only
snapshot through `vision_planners::home::snapshot` from the existing profile
ledger and `settings.json`; the window paints only the loaded `HomePage`, and
no paint or input handler reads SQLite or settings.

Three cards show **TODAY UNITS**, **LIFETIME UNITS** and **DAILY GOAL**. Totals
match Python `ledger_totals`: lifetime and today's accepted quantity, today's
crafted quantity (including `auto_craft_members` when that table exists),
today's rare quantity and today's accepted event count. The daily goal comes
from `platform_preferences.daily_goal`; a missing key or file shows the default
1,000 with a `default` note, and an invalid goal stays unknown. The table lists
up to five recent **Grinding** or **Treasure hunt** sessions newest first with
spot, observed time and member units. The detail rail shows goal progress,
derived lifetime milestones at 100 / 1,000 / 10,000 / 100,000 / 1,000,000 units
(display only; no `platform_achievements` row is created), the selected session,
saved reader settings, last accepted loot time, uncertain observation count and
saved capture clock. Reader health is shown as saved reader keys: live Python
reader health is in memory only and is not persisted. If Lite Use and saved
Detailed craft are both on, the rail warns that Python loads Detailed craft OFF.

A missing ledger, missing settings, invalid settings, partial ledger or missing
insights schema stays explicit: the affected totals, milestones, sessions or
reader fields are unknown, never zero-filled, and a partial ledger shows last
loot, uncertain observations and capture clock as unknown. An unreadable ledger
shows **Home unavailable**. The table distinguishes unavailable insights from an
existing schema with no qualifying session. A normal read creates no ledger,
settings file, reward table, import or sidecar; only the existing ledger and
`settings.json` are opened read-only. The detail rail scrolls with the mouse
wheel and shows a line counter when it overflows.

## CP view

The **CP Intelligence** rail entry reads `<profile>/planner-state.json` and the
local quote cache on the same loader thread. It shows the imported current CP
and progress, the target, CP still needed, and one row and input for each of the
three catalog byproducts in `vision-cp-plan-v1`. Product names and batch sizes
come from `desktop/assets/cp-data.json`. A missing count, CP or target stays
unknown: a missing byproduct count shows `—`; its focused draft starts empty,
not zero. An unknown imported count key keeps its read-only table row but has no
input. A missing file, a missing CP plan or a missing `counts` object shows **CP
plan unavailable**, not an empty scenario. An empty `counts` object is a valid
plan with three unknown byproduct rows, ready for input.

The table shows the target plan beside the imported counts: **OWNED**, **NEED**,
**BUNDLES**, **SHORT / LEFT** and **VALUE**. NEED and BUNDLES come from the
single-product route for that row: whole 900-XP exchange bundles, rounded up from
the exact remaining EXP. SHORT / LEFT compares the owned count with the required
items; a shortage is negative and a leftover is positive. VALUE is the cash from
that row's owned complete batches at its best cached exchange quote, after 84.5 %
sale retention. It is not the target route cost. A missing quote, count or batch
shows `Unpriced` or `—`; it is never zero. The exact exchange curve and the
900 XP per bundle come from the bundled CP asset. A missing curve, target, batch
size or count, or a non-900-XP product, shows `—`; it is never zero. The summary
cards still show CP, target and CP to target. A line under the inputs shows the
exact CP position against the target and the required EXP and whole bundles, with
a thin progress bar.

The selected count's detail rail has four panels. ROUTE shows the selected
single-product whole-bundle count, item count and exchange EXP. STOCK shows the
USED, SHORT and SPARE split, with the covered share in the centre; the share
rounds down, so 100 % appears only when there is no shortage. PAYBACK shows the
**target mix** opportunity cost and break-even. MIXED PLAN shows whole-bundle
progress, items, the modeled cash and the spent products. When every product with
owned batches has a usable cached quote, the mixed plan spends the lowest cash
value per 900 EXP first and the panel title says **LOWEST CASH**. Without a full
price set it uses catalog order and says so; it never calls that order cheapest.
A missing price withholds the plan cash and shows **Unpriced**. A missing owned
count spends nothing for that row but makes the plan incomplete, so its shortage
and full cost stay unknown. A reached target is a known zero-bundle plan.

Quotes come only from the local quote cache (`market_quotes`,
`market_quote_details`, `market_items` and `vendor_quotes`). The source chooses
the highest priced material reward for
each byproduct, rejects vendor-only prices, and applies the browser's default
84.5 % sale retention. It does not sum alternative rewards. A missing quote or an
unreadable quote cache leaves prices unknown; a malformed cache does not hide the
CP plan or substitute zero. There is no network refresh, quote editor, retention
control or income plan in this native view. Break-even stays **Needs income
plan** for a priced positive cost, and **Needs quote + income** when the cost is
unknown. A zero-cost plan says **No investment**.

A missing count or plan shows a cause-specific hint instead of a pie or route,
never a zero slice. The stock hint distinguishes a read-only imported key, a
missing curve, a missing CP/percent/target plan and a missing count. The route
hint distinguishes a read-only key, a non-900-XP product, a missing curve, a
missing CP/percent/target plan and a missing batch.

The target input sits above the table with the presets 500, 510, 525, 550,
575 and 600. The three byproduct inputs use the same rows and batch sizes as
the table.

Tab moves from the rail to the target, through the counts, to the table, then
back to the rail. The first number key replaces a prefilled value; Backspace and
Delete change digits, Left/Right and Home/End move the caret, Enter applies, and
Escape drops the draft and returns focus to the table. A second Escape closes
the window. An applied edit changes only this page: the summary cards and
**CP to target** update, the header says **EDITED · LOCAL**, and the footer says
the edit is not saved. F5 reloads the file and discards the edits. A value
outside 0–600 for the target or above 1,000,000,000 for a count stays visible in
the warning color and is not applied. These inputs update the imported target, count, **CP to target** view, progress
line, stock-cover pie, route panel, mixed plan, payback and the
NEED/BUNDLES/SHORT/LEFT cells live. Cached quotes price the owned VALUE cells
and the mixed plan as soon as the page loads. A sampled browser parity fixture
now covers 14 mixed plans, including partial quotes, missing counts and a
reached target. The native view still reads only the existing local cache.

The browser marks its built-in 490 CP / 750K catalyst values with
`example: true`. The CP view keeps that flag until the first value change: the
header calls it an example scenario, and the summary cards and progress line
say **EXAMPLE**. Editing a value clears the flag, so a real entry is not
labelled as an example.

`planner-state.json` contains no quote table. The CP view reads the separate
local quote cache read-only, and only when the profile ledger exists. It creates
no file and makes no network connection. Its price lookup may read distinct
recorded item names for cache aliases, but it shows no loot amount, session or
history. A missing quote leaves that value **Unpriced**. The header names the
cached quote region or says that prices stay unknown. F5 reloads the file and the
quote cache and discards
local edits. A view switch drops the in-flight result and starts the selected
page on its own loader thread; the superseded read may finish in the background.

With the diagnostic `--run-for-ms` option, the host prints one compact
`planner: page` JSON line after each active-view load and after an applied edit.
The CP line holds the view, state, current CP, target, remaining CP, the exact
required EXP and whole bundles, whether the target plan is supported, the CP
progress fraction, each count, each stock-cover split, each route quantity, the
mixed allocation and its cash/order state, the target payback, each displayed
value, the quote region and error, the `unpriced` row count, the example flag,
the `edited` flag and the original imported target and counts. This line is a
test aid, not a second UI contract; a normal run prints no page summary.

## Imperial view

The **Imperial** rail entry shows both craft types from the shared
`vision_planners::imperial` rules. Cooking is the initial type. The source reads
the imported total CP from `planner-state.json`, exact item IDs from the local
quote cache, and the bundled recipe and craft catalog. It builds one cooking and
one alchemy ranking on the loader thread. No network request, OCR pass, timer,
ledger write or catalog mutation happens. An unreadable planner-state file makes
the page unavailable instead of silently ranking with missing CP.

Total CP fixes the possible daily allowance at `CP ÷ 2` boxes. The rankings use
that whole run, and the table shows each value per box. Without an imported CP,
the page still ranks one box but says the potential daily total is unknown; it
never presents one box as a day. A CP below 2 gives zero daily boxes.

The top row holds four recommendations: best buy and pack, best buy in stock,
best craft and pack, and best craft in stock. Each names the meal or elixir, its
profit per box and the whole potential daily profit. A known loss is labelled
**least loss**. A recommendation needs a complete price for its route; unknown
stock never qualifies as in stock. **GURU ONLY** keeps the Guru box IDs 9856
and 9871 and applies to the table and all four recommendations.

**COOKING** and **ALCHEMY** switch the catalog. **SORT · BUY** and
**SORT · CRAFT** order known profits high to low; unknown profits stay last.
The mastery field accepts 0–3,000. Enter applies it and reloads both rankings on
the loader thread; Tab leaves the field, and Escape drops the draft. The host
remembers the craft type, Guru filter, sort and applied mastery across F5 and a
view switch. It does not save them to the profile.

The header badge names the cached quote region, **CACHED · NA** or
**CACHED · EU**; it says **NO QUOTES** without a usable quote and **CACHE
ERROR** when the cache cannot be read. The table shows the item, whole-run
items per box, payout per box, **BUY PROFIT** per box, **CRAFT PROFIT** per box
and **BUY STOCK**. A narrow table wraps those headers to two lines. **IN STOCK**
requires cached stock to cover the whole run. **SHORT** means a known stock is too small.
**UNKNOWN** means no stock value; it never becomes zero. **UNPRICED** means the
route has no complete cost. The selected-box rail shows the whole-run quantity
and boxes, turn-in silver, buy and craft cost, buy and craft profit, buy and
craft stock states, craft actions, expected surplus and the priced ingredient
list with quantities, unit prices and stock. At the minimum height the
selected-box ingredient list scrolls with the mouse wheel; a hint shows the
remaining inputs. A missing price or stock stays labelled; it is never a zero.
Unknown-price and whole-run states exist for both craft types.

The delivery panel separates **POTENTIAL DAILY** from **ACTUAL**. Potential is
the modeled profit at the full `CP ÷ 2` allowance. Actual deliveries are not
recorded by this app, so the value is **Not recorded**, not zero. Delivery income
is shown before market-sale tax, as in the shipped Imperial model. No delivery,
packing or transaction is automated.

The page needs no extra layout strip: its controls sit in the header row. A buy
quote with no `stock` field is excluded from the in-stock picks, and a readable
quote cache with one missing ingredient leaves only that route unpriced. If the
whole cache cannot be read, the rankings stay visible with market costs unknown,
and NPC purchase prices may still price a craft. A missing CP leaves daily
totals unknown. The engine does not add a delivery ledger or infer actual
deliveries from loot.

The Imperial table, four recommendation cards and selected-box rail were
reviewed in disposable windows at 1120 × 720, 1024 × 700 and 1920 × 1080 with
synthetic cached quotes. Header labels, profit values and stock states stayed
visible at both review sizes. Other DPI sizes, live BDO and an actual in-game
delivery count were not reviewed.

## Market view

The **Market** rail entry shows the cached Central Market rows. It reads only
`market_items`, `market_quotes` and `market_quote_details`; the explicit
**REFRESH QUOTES** action adds live base quotes from Arsha. The row set is their union: an item with a cached
identity and no quote stays visible with **UNKNOWN** price and **UNKNOWN**
stock. A price and a stock value are independent; a quote without stock does not
become zero. NPC vendor quotes are not Central Market prices; a catalog row
with only a vendor value stays visible as **UNKNOWN**.

The NA and EU chips pin the displayed region. The page reads the saved
`market_context` region first, so a profile saved as EU opens EU. Browsing the
other region changes only this window; it never rewrites `market_context`. The
header says when the displayed region differs from the saved region.

**RELOAD CACHE** or R re-reads the local SQLite rows and keeps the displayed
region. It never fetches provider prices. **REFRESH QUOTES** or L is the live
action: it fetches the same Arsha `GetWorldMarketSubList` base rows as the
browser, in batches of 16 with an 18-second deadline, and writes positive
quotes through `PriceBook.update_market_snapshot`. A rejected batch is split; a
single rejected ID is skipped. A transport error keeps the old cache and shows
the error in the footer. The same transaction writes the provider stock and
last-sale fields to `market_quote_details`; an older daily volume is kept when
the provider does not supply one, and an omitted stock, last-sale or price-range
value stays absent. The profile lock is taken only for the write, so a long
lookup does not block the Python app. The write does not activate a region, so
browsing EU does not change `market_context`.

### Parity and refresh scope

`fixtures/market-view-golden.json` comes from
`engine/tools/market_view_golden.py`. It seeds a synthetic NA/EU cache and
records `PriceBook.all()` and runs the shipped browser
`craftMarketBaseQuotes` parser on matching synthetic provider rows. The parity
test replays that seed through `PriceBook::market_rows` and compares the row
union, IDs, prices, stock, cached daily volume, source, timestamp, basis and the
priced/unknown counts. It checks that the browser parser agrees on name, ID,
price and stock, and that browser-only live fields (trades, last sale, price
range) do not appear in a row. The fixture also keeps the raw provider rows;
the native live collector reads those rows and must return the same name, ID,
price, stock, trades, last sale and price-range fields as the browser parser. It
also pins these boundaries: a catalog item
without a quote stays **UNKNOWN**, a quote without a catalog ID stays visible
with an absent ID, an NPC vendor value is not a Central Market price, and a
detail stored under another ID does not decorate a row. A unique NA or EU name
does not leak into the other region, while a same-name item keeps each region's
own price; a quote-only row keeps its price but has no invented ID or category;
a vendor-only price stays excluded while a cataloged vendor row stays visible
as unknown. The browser's live listing adds trades and price change; the native
row has no such fields, so this is a cached-row check, not a live-listing check.
A second fixture case stores a malformed detail and records the shipped Python
`JSONDecodeError` and the rows Python still reads from the other region; the
native reader must also fail that region's snapshot, and the other region must
still read.

**Live refresh contract:** the native view uses the same Arsha endpoint and
cache writer as the browser/provider path. The native host owns a small HTTPS
client; it does not reuse the browser's transport. It accepts only the requested
item, the base
(`sid == 0`) row, and a positive integer `basePrice`. A zero, negative, missing
or non-integer price is not written, so an unknown price stays unknown. The
cached row union is unchanged: a catalog item without a quote stays **UNKNOWN**,
and a quote without stock keeps stock **UNKNOWN**. The refresh is never
automatic; it runs only on the button or L. A quote-only row has no exact
catalog ID, so the live action cannot request it; a later Reload shows a quote
that the browser wrote for it. **RELOAD CACHE** and R stay local
cache actions. The browser and Python live paths are unchanged.

The table shows the item, unit price, stock, cached daily volume and updated
time. The selected-item rail shows its exact item ID when one exists, category,
price, stock, volume, update time, basis and source. Missing price, stock,
volume or time is named, never zero. A cache with no rows is a ready empty view
with a Reload hint. A malformed row or unreadable detail makes the page
unavailable instead of showing a partial cache as complete. The view writes no
ledger, settings or planner-state row; a live refresh writes only
`market_quotes`, `market_items` and `market_quote_details` after a profile lock.

## Fairy view

The **Fairy Codex** rail entry shows the 12 treasures in the bundled
`desktop/assets/fairy-catalog.json`. It is a read-only catalog: the table lists
the treasure, rarity and part count; the detail rail shows the tag, benefit,
description, and each listed part with its source on a separate line. Nothing is
written to the Fairy vault, the ledger or planner state.

Below the parts, the detail list shows accepted loot grouped by exact item and
filtered through the shared Big Drops **Treasure** catalog. It is an observation
list, not a collection or ownership record; the detail says **Observations, not
verified ownership** and that identical map, compass and telescope text cannot
identify a specific piece. A missing ledger shows the catalog with
**No profile ledger yet; recorded finds are empty.** An unreadable ledger shows
**Recorded finds unavailable** and still shows the catalog. The two cases are
not zero and are not hidden. The list caps at the shared 10 recorded treasure
families and keeps the Python Fairy desk order.

At the minimum window height the fixed benefit block leaves room for part and
find rows; the lower list scrolls with the mouse wheel and shows its position.
The eight-part ring uses two pages there; its part sources remain readable.
The wheel does not change the selected treasure. F5 re-reads the ledger and
catalog; the catalog itself is immutable. The source query creates no table and
changes no row.

## Gear view

The **Gear Studio** rail entry reads the sanitized `gear` object from
`<profile>/planner-state.json` on the loader thread. It shows the imported build
list, the active build, current and target loadouts, slot names, item names,
enhancement and Caphras when the import carries it. The sheet cards show AP, AAP
and DP when present; a missing value stays `—`. The build list shows the current
and target slot counts, and the selected-build rail scrolls through the slot
pairs with the mouse wheel.

A missing state file, missing gear key, empty build list or invalid build shows
**Gear Studio unavailable**, not an empty build. A missing active id falls back
to the first imported build. A missing slot stays `—`; an invalid item is skipped
rather than shown as `+0`. The page never opens the ledger, a quote cache, a
network connection or an OCR reader, and it never writes a profile or
`planner-state.json`.

## Workerman view

The **Workerman** rail entry reads the cached `<profile>/workerman-reference.json`
through `vision_planners::workerman::cached_reference`. The cache is the
normalized public reference written by the paired Python app; the native view
never downloads it. A missing, oversized, unreadable or invalid cache shows
**Workerman cache unavailable** and tells the user to refresh the reference in
Python. It never shows an empty job list as if the reference were valid.

Each job is modeled with the shared Workerman rules from the imported
`planner-state.json` CP plan and exact cached quotes. One refresh builds the
quote index and CP completion plan once, uses the compact job summary and skips
the bridge's unused 25-point payback timeline; the bridge keeps `model_job` for
its full graph response. Both paths share one typed modeled-job builder, so the
summary values cannot drift from the bridge values. If the CP plan cannot be
modeled, the summary CP and target stay unknown beside the row errors. The table lists
the job name, town, connection CP and modeled net per day. The detail rail shows
distance, workload, cycle minutes, cycles per day, gross/net/effective income,
required CP, minimum target, whole-job eligibility, investment, payback and each
output's modeled yield. **Unpriced** means a quote or modeled income is missing;
it never becomes zero. A job with no imported CP plan shows a model error in its
row and detail rail. An unreadable `planner-state.json` makes Workerman
unavailable; a malformed or out-of-range CP plan shows an invalid-plan error
instead of using defaults. When the output list does not fit, the mouse wheel
scrolls the detail rail and a line counter shows the position.

The three summary cards show the imported CP target, the selected job's modeled
net per day and its payback. Missing CP, target, payback or daily income is
shown as `—` or **Unpriced**. The footer names the cached revision and fetch
time, or the missing-CP/missing-quote note. Workerman never opens a network
connection, writes the profile, creates a ledger, captures pixels or uses OCR.

## Host contract

- **Navigation:** eight rail entries, **Home**, **Big Drops**, **CP
  Intelligence**, **Imperial**, **Market**, **Fairy Codex**, **Gear Studio**
  and **Workerman**. Home is the default view. A click or Up/Down and Home/End
  switch views while the rail has focus; Home selects the first entry and End
  the last. The browser planner remains the path for views that are not ported.
- **Table:** Home lists up to five recent grind or treasure sessions with spot,
  observed time and units; its three cards show today's units, lifetime units
  and daily goal, and its detail rail shows goal progress, milestones, the
  selected session and saved reader health. Big Drops is newest first, with
  three summary cards and a detail rail. The first card is heat with its score, short note and a 0–100 bar; the
  other two are lifetime events and units. A row shows its item, category,
  quantity and value. Recorded time, time to drop, price basis, lifetime units
  and source stay in the detail rail, with a personal-rarity shelf below it.
  Every shelf row shows observed hours per event only when the 3-run / 2-hour /
  3-event gate passes; otherwise it says **no sample** or **building sample** and
  the footer says there are no global drop odds. The
  CP table lists each byproduct with its owned count, required single-product
  quantity and bundles for the target, short/left and owned complete-batch value.
  The target and count inputs sit in a strip above the table, with a CP progress
  line and bar. The detail rail shows ROUTE, STOCK, PAYBACK and MIXED PLAN. ROUTE
  lists the selected single-product bundles, items and exchange EXP; STOCK keeps
  the pie; PAYBACK reports the target mix opportunity cost; MIXED PLAN lists the
  whole-batch allocation and its cash order. The Imperial table lists the item,
  items per box, payout, buy profit, craft profit and stock state; the selected
  box shows whole-run costs, actions, surplus and ingredients. Four cards show
  buy, buy in stock, craft and craft in stock, with the potential daily total.
  The Market table lists the item, price, stock, daily volume and update time;
  the detail rail shows identity, basis and source. NA/EU chips, a Reload cache
  button and a Refresh quotes button sit in the header. The Fairy table lists
  the treasure, rarity and part count; the detail rail separates catalog parts
  from the recorded observation list. The Gear table lists each build,
  character and current/target slot counts; the detail rail shows the sheet,
  budget and current → target slot pairs. The Workerman table lists job, town,
  connection CP and modeled net per day; the detail rail shows workload,
  cycles, income, target, payback and output yields.
- **Unknown data:** a missing value shows `Unpriced`, a missing count shows `—`,
  and a missing time shows `Not captured`. Home keeps a missing ledger,
  settings file, invalid settings, partial ledger and missing insights schema
  distinct from zero totals, an empty session list or default reader health; a
  missing daily goal only uses the labelled 1,000 default and an invalid goal
  stays unknown. A malformed journal is unavailable,
  not a smaller journal. A quote table that cannot be read leaves CP prices
  unknown but keeps the CP plan visible. A missing individual quote stays
  unpriced. In the CP view a missing CP, percent, target or count shows `—`; a
  missing count or plan leaves the stock-cover pie out and shows a hint. An empty
  input is unknown, not zero, and no default scenario is filled in. The mixed
  plan never spends an unknown count as zero stock or turns a missing quote into
  zero cash. The PAYBACK panel never turns a missing quote or income assumption
  into zero cash or zero break-even. Imperial keeps unknown stock, unknown buy cost
  and unknown craft cost distinct; actual deliveries show **Not recorded**.
  Market keeps an unknown price and an unknown stock distinct from zero, and a
  catalog item without a quote stays visible. Fairy keeps a missing ledger and
  an unreadable ledger distinct from an empty recorded-find list, and never
  labels an observation as owned. Gear keeps a missing import, empty build list,
  missing slot and invalid item distinct from a real zero or starter build.
  Workerman keeps a missing cache, missing CP plan, missing quote and unpriced
  modeled income distinct from zero.
- **Keyboard:** Up/Down, Home/End, PageUp/PageDown, F5, Tab and Esc. When the
  rail has focus, Up/Down and Home/End switch views; otherwise they move the
  row selection. The focus ring shows only while the window has keyboard focus.
  Tab moves between the navigation rail, the CP target and count inputs, the
  Imperial mastery field, and the table. In an input, 0–9 replace or insert
  digits, Backspace/Delete clear digits, Left/Right and Home/End move the
  caret, Enter applies, and Escape drops the draft. On the Imperial table, C
  selects Cooking, A selects Alchemy, G toggles Guru-only, and S toggles the
  buy/craft sort. On the Market table, N selects NA, E selects EU, R reloads
  the local cache and L refreshes live quotes. On the Home table, Up/Down
  selects a session and the mouse wheel over the detail rail scrolls the
  snapshot lines. On the Fairy table, Home/End and Up/Down select a treasure;
  the mouse wheel over the detail rail scrolls its part and recorded-find list. On the Gear table, Up/Down selects a build and
  the mouse wheel over the detail rail scrolls its slot pairs. On Workerman,
  Up/Down selects a job and F5 reloads the cache; it has no network action.
- **DPI:** per-monitor v2 awareness, an arrow cursor, and a minimum size of
  1024 × 700 logical pixels. The first window and the minimum are clamped to the
  monitor work area. If the DPI-scaled design does not fit there, the whole
  design scales down until it fits; fonts are rebuilt when that scale changes.
- **Wheel:** a 120-unit wheel step scrolls three rows, or three detail lines
  over the Home snapshot, Imperial ingredient, Fairy part/find, Gear slot or
  Workerman detail rail. Fractional trackpad and precision-wheel steps are collected until they
  make one full step.
- **Work:** the message loop never reads SQLite, `settings.json`,
  `planner-state.json` or OCR. One background loader runs a read-only source at
  a time; F5 is ignored while a read is in flight. Home builds its snapshot
  once per load and its paint/input handlers only read the `HomePage` model. A separate live-quote worker can run at the same time.
  Closing the window stops the host. CP target and count edits are local page
  state and are lost on F5 or close. Imperial filters and mastery are local page
  state: they survive F5 in this window but are not saved and are lost on close.
  Market region browsing and cache reloads are also local and are not saved. A
  live refresh writes only the quote cache after a profile lock and does not
  change the saved region. The Fairy catalog is immutable and its source only
  reads grouped loot rows; its detail scroll is window state.

## Checks

```bash
cd engine
cargo test -p vision-ui -p vision-cli -p vision-planners
cargo test --workspace
cd ..
python engine/tools/cp_mixed_browser.py  # only after browser CP engine changes
python dev.py docs
```

The pure tests cover journal mapping, CP counts/target mapping, missing values,
Imperial ranking filters, four recommendation picks, unknown stock and price,
whole-run details, mastery editing, potential totals and layout fit,
unknown count keys, unknown prices, the target plan's whole bundles, shortages,
leftovers and missing-curve state, target progress, the stock-cover split, the
route quantities, the mixed whole-batch allocation, lowest-cash order, unknown
stock and unpriced cash, the target payback state, selection, scrolling, the
input draft and bounds, focus order, target presets and layout at scaled sizes.
Home snapshot tests cover Python-matched totals, auto-craft membership, goal
defaults and invalid goals, milestone derivation without a reward write, recent
sessions, saved reader settings and explicit missing states. Home page tests
parse totals, goal progress, sessions, saved reader keys, partial-ledger
unknown labels, the Lite Use/detailed-craft warning, scrollable detail lines
and rejected malformed snapshots. Fairy tests parse array and object parts,
skip unnamed parts, reject an empty or nameless catalog, keep positive finds
only, and check the eight-entry navigation and its last-view clamp. Gear tests cover imported builds, active fallback,
missing sheet values, invalid items, missing/invalid imports and slot labels.
Workerman page tests build known values and outputs, keep missing values and
model errors unknown, preserve an unavailable message and keep the default page
loading. Window tests check that detail scroll offsets clamp at both ends.
Big Drops tests cover the heat baseline, burst fallback, unmeasured trophy,
unknown pace, sparse runs and the full snapshot mapping. Source tests build a
real SQLite profile with three prior runs, two current events and a saved
session; they check the measured heat, 0.60 observed hours per event, the
`TROPHY SECURED` fallback to zero sample, and cache reuse then invalidation
after a new loot row.
Source tests read a real imported CP plan without creating a ledger and a priced
plan from cached quote tables without network access. Fairy source tests check a
missing ledger, the unchanged 12-treasure catalog, an empty-find note and no
created database. A grouped-loot test keeps only the Treasure family row and
sums its duplicates. The Imperial source tests
build a disposable ledger with one exact cached quote and an imported CP; they
check the 250-box daily allowance, the known buy cost, an unknown stock that is
not in stock, and an unpriced page with no ledger. The window test switches to
Imperial with real key messages, clicks the mastery field with a real mouse
message, types 1500 and applies it, toggles Guru-only and Alchemy, presses F5,
and checks that the remembered filters survive while the prices stay unknown.
The Market source tests check the saved region, an EU browse that does not change
it, an item with no quote that keeps a null price and a ready empty profile. The window test opens NA, clicks EU with a real mouse message, presses R, writes
another EU row and clicks **RELOAD CACHE**; each reload keeps the region while
the saved region stays NA and no loot row is written. Cache tests cover a
quote-only row, vendor-price exclusion and malformed-detail failure. Sampled native tests compare route bundles, items and EXP with the CP
domain curve, and the mixed allocation and opportunity cost with `target_plan`.
The browser parity test reads a 14-sample fixture generated by the shipped
`cp-engine.js`; it compares the full browser target plan, the native page's
mixed allocation, items, required bundles and known cash. A sample with a
missing owned count must not gain a cash total or a cheapest-order claim. An
end-to-end test runs `vision import-state` on a browser export, then builds the
CP page and checks the example flag, target, counts and unknown prices. Import
tests cover combined, gear and crafting files, malformed values, the dry run and
the no-ledger guarantee. Workerman source tests cover a cached reference with an
imported CP plan, a missing cache, a missing CP plan, an unreadable planner
state, an invalid CP plan and an invalid cache; they also
check that no ledger is created. The pure Workerman tests compare the compact
summary path with the full bridge model; page tests cover typed rows, missing
values, model errors and the unavailable state, and window tests check detail
scroll clamping.

The Windows smoke tests open the window on a disposable profile, find the
window by the child process ID, and verify a clean stop. The Home smoke test
opens a disposable ledger with accepted totals, saved sessions, capture clock,
uncertain observations and `settings.json`, checks the default Home trace
(totals, goal, milestones, session, reader flag, latest loot, uncertain count
and clock) and confirms the profile holds only its original two files with no
reward table. It was not visually reviewed; layout is covered by geometry
tests. The window's column
test checks the Fairy columns and the last rail target at 1024 × 700 and
1920 × 1080. The Fairy smoke test writes a disposable ledger, switches to the
Fairy rail view with real Tab/End/Up messages, and checks 12 treasures, one
exact Treasure family, three units and no ledger change. The Workerman smoke
test writes a cached reference and imported CP plan, switches to the last rail
view with real Tab/End messages, and checks the job, CP, target, unknown modeled
income, missing-ledger note and that no ledger was created. The Workerman page
was not visually reviewed at other DPI sizes. The Big Drops test also
checks that its loot row is unchanged. The CP test imports a
`vision-cp-plan-v1` example plan with no leaf count into the profile, posts Tab
and two Down presses to pass Big Drops and switch the rail to CP Intelligence, clicks the 510 preset, then
posts the same key messages that a user types: target 600, catalyst 99, clear
witch, leaf 20. It presses F5 after the edits and checks that the imported
values return. It parses the diagnostic page lines and checks the initial
example flag, the final imported values, the edited values, the cleared example
flag, the unknown leaf and cleared witch, `unpriced: 3`, `edited: true`, the
required whole bundles, CP progress, stock-cover splits, route quantities and
catalog-order mixed allocation for the edited target, and that the profile still
holds only `planner-state.json` — no ledger, quote cache or settings file. The quote-backed mixed plan has separate pure and source tests because this window
fixture has no ledger. The input strip, progress bar, six-column table and four
detail panels were not visually reviewed on a disposable window; their layout is
covered by pure rectangle tests, not a screenshot. The Big Drops heat card and
rarity shelf were not visually reviewed; their values come from the page model,
which has pure tests, but the painted shelf has no geometry test. Other DPI
sizes and live BDO were not reviewed. The Imperial table, four recommendation
cards and selected-box rail were reviewed in disposable windows at 1120 × 720,
1024 × 700 and 1920 × 1080 with synthetic cached quotes. Header labels, profit
values and stock states stayed visible, and the minimum-height rail scrolls its
ingredient list. Other DPI sizes, live BDO and an actual in-game delivery count
remain unreviewed. The Market table, region controls and selected-item rail were
reviewed at 1120 × 720 and 1024 × 700 with a disposable cache, including an
unknown row and a live Arsha refresh. The Fairy table and selected-treasure rail
were reviewed at 1024 × 700 and 1920 × 1032 with 12 bundled treasures and three
recorded families; the eight-part ring showed the detail scroll position and no
footer overlap. Other DPI sizes and live BDO were not reviewed.
