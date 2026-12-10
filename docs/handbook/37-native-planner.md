# 37 · Native planner host, Big Drops and CP views

`vision planner` opens the first native planner surface in the Rust engine. Its
views are **Big Drops** (read-only) and **CP Intelligence** (the imported plan
plus local target and count inputs). It is a preview, not the production
planner: the Python app and the browser planner remain the shipped UI, and the
engine is not the release binary.

## Ownership

| Layer | Owns |
| --- | --- |
| `engine/crates/vision-ui/src/planner.rs` | Page types (Big Drops, CP with target/count inputs), host model, focus, selection, layout, formatting and pure tests. It has no profile, capture, SQLite or network handle. |
| `engine/crates/vision-ui/src/planner_window.rs` | The Win32 window, GDI drawing, keyboard and mouse input, focus, scrolling and DPI changes. |
| `engine/crates/vision-planners/src/profile.rs` | The shared read-only journal projection. |
| `engine/crates/vision-planners/src/browser_state.rs` | Sanitizes browser `localStorage` and the combined planner-state export. |
| `engine/crates/vision-planners/src/native_state.rs` | The bounded, atomic `planner-state.json` reader and writer. |
| `engine/crates/vision-cli/src/planner.rs` | Supplies both pages to the host and owns the `vision planner` command; it reads `planner-state.json` for CP. |
| `engine/crates/vision-cli/src/state_import.rs` | Owns `vision import-state` and its dry-run report. |

The host shell is shared and has two page types today. A new native view
needs a page type, a `PlannerSource` method, a layout region and a paint
branch, not only a `PlannerSection` variant. The views are Big Drops and CP
Intelligence. CP input edits are page state; they are never a profile write.

## Command

```bash
./target/release/vision.exe planner
./target/release/vision.exe planner --profile build/my-dev-profile
```

The command reads `<profile>/loot-history.sqlite3` and
`<profile>/planner-state.json` read-only. It does not create or migrate a
ledger, table, quote or settings file, and a CP edit is not saved. A missing
ledger or an unreadable quote cache shows **Journal unavailable**; it never
shows zero. When the quote table is absent, curated treasures still show as
Treasure and stay unpriced. Observed time and a linked session come only from an
existing `big_drop_moments` row.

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
view, and an unknown state schema is an error, not empty data. The CP view now
consumes this file; the other native views remain open.

## CP view

The **CP Intelligence** rail entry reads `<profile>/planner-state.json` on the
same loader thread. It shows the imported current CP and progress, the target,
CP still needed, and one row and input for each of the three catalog byproducts
in `vision-cp-plan-v1`. Product names and batch sizes come from
`desktop/assets/cp-data.json`. A missing count, CP or target stays unknown: a
missing byproduct count shows `—`; its focused draft starts empty, not zero.
An unknown imported count key keeps its read-only table row but has no input. A
missing file, a missing CP plan or a missing `counts` object shows **CP plan
unavailable**, not an empty scenario. An empty `counts` object is a valid plan
with three unknown byproduct rows, ready for input.

The table shows the target plan beside the imported counts: **OWNED**, **NEED**,
**BUNDLES**, **SHORT / LEFT** and **VALUE**. NEED and BUNDLES come from the
single-product route for that row: whole 900-XP exchange bundles, rounded up from
the exact remaining EXP. SHORT / LEFT compares the owned count with the required
items; a shortage is negative and a leftover is positive. The exact exchange
curve and the 900 XP per bundle come from the bundled CP asset. A missing curve,
target, batch size or count, or a non-900-XP product, shows `—`; it is never
zero. The summary cards still show CP, target and CP to target. A line under
the inputs shows the exact CP position against the target and the required EXP
and whole bundles, with a thin progress bar. The selected count's detail rail
shows a stock-cover pie: USED, SHORT and SPARE for that product's route, with
the covered share in the centre. The share rounds down, so 100 % appears only
when there is no shortage. A missing count or plan shows a cause-specific hint
instead of a pie, never a zero slice. The hint distinguishes a read-only
imported key, a missing curve, a missing CP/percent/target plan and a missing
count.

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
the warning color and is not applied. These inputs update the imported target,
count, **CP to target** view, progress line, stock-cover pie and the
NEED/BUNDLES/SHORT/LEFT cells live; the mixed-byproduct allocation,
market-valued economic order and route/payback panels remain open.

The browser marks its built-in 490 CP / 750K catalyst values with
`example: true`. The CP view keeps that flag until the first value change: the
header calls it an example scenario, and the summary cards and progress line
say **EXAMPLE**. Editing a value clears the flag, so a real entry is not
labelled as an example.

`planner-state.json` contains no quote table. The CP view therefore never
computes a cash value: the Value column and the selected count's Market field
say **Unpriced**, and the footer says market prices stay unknown. It opens no
ledger, quote cache or network connection. F5 reloads the file and discards
local edits. A view switch drops the in-flight result and starts the selected
page on its own loader thread; the superseded read may finish in the
background.

With the diagnostic `--run-for-ms` option, the host prints one compact
`planner: page` JSON line after each active-view load and after an applied edit.
The CP line holds the view, state, current CP, target, remaining CP, the exact
required EXP and whole bundles, whether the target plan is supported, the CP
progress fraction, each count, each stock-cover split, each displayed value,
the `unpriced` row count, the example flag, the `edited` flag and the original
imported target and counts. This line is a test aid, not a second UI contract;
a normal run prints no page summary.

## Host contract

- **Navigation:** two rail entries, **Big Drops** and **CP Intelligence**. A
  click or Up/Down and Home/End switch views while the rail has focus. The
  browser planner remains the path for views that are not ported.
- **Table:** Big Drops is newest first, with summary cards and a detail rail. A
  row shows its item, category, quantity and value. Recorded time, time to drop,
  session, price basis, lifetime units and source stay in the detail rail. The
  CP table lists each byproduct with its owned count, required single-product
  quantity and bundles for the target, short/left and a value column that says
  `Unpriced` because no quote is imported. The target and count inputs sit in a
  strip above the table, with a CP progress line and bar. The detail rail shows
  a stock-cover pie for the selected byproduct.
- **Unknown data:** a missing value shows `Unpriced`, a missing count shows `—`,
  and a missing time shows `Not captured`. A malformed journal or a quote
  table that cannot be read is unavailable, not a smaller journal. A missing
  individual quote stays unpriced. In the CP view a missing CP, percent, target
  or count shows `—`; a missing count or plan leaves the stock-cover pie out and
  shows a hint. An empty input is unknown, not zero, and no default scenario is
  filled in.
- **Keyboard:** Up/Down, Home/End, PageUp/PageDown, F5, Tab and Esc. When the
  rail has focus, Up/Down and Home/End switch views; otherwise they move the
  row selection. The focus ring shows only while the window has keyboard focus.
  Tab moves between the navigation rail, the CP target and count inputs, and the
  table. In an input, 0–9 replace or insert digits, Backspace/Delete clear
  digits, Left/Right and Home/End move the caret, Enter applies, and Escape
  drops the draft.
- **DPI:** per-monitor v2 awareness, an arrow cursor, and a minimum size of
  1024 × 700 logical pixels. The first window and the minimum are clamped to the
  monitor work area. If the DPI-scaled design does not fit there, the whole
  design scales down until it fits; fonts are rebuilt when that scale changes.
- **Wheel:** a 120-unit wheel step scrolls three rows. Fractional trackpad and
  precision-wheel steps are collected until they make one full step.
- **Work:** the message loop never reads SQLite, `planner-state.json` or OCR.
  One background loader runs a read-only source at a time; F5 is ignored while
  a read is in flight. Closing the window stops the host; the profile is never
  written. CP target and count edits are local page state and are lost on F5 or
  close.

## Checks

```bash
cd engine
cargo test -p vision-ui -p vision-cli -p vision-planners
cargo test --workspace
cd ..
python dev.py docs
```

The pure tests cover journal mapping, CP counts/target mapping, missing values,
unknown count keys, unknown prices, the target plan's whole bundles, shortages,
leftovers and missing-curve state, target progress, the stock-cover split,
selection, scrolling, the input draft and bounds, focus order, target presets
and layout at scaled sizes. Source tests read a real imported CP plan without
creating a ledger. An end-to-end test
runs `vision import-state` on a browser export, then builds the CP page and
checks the example flag, target, counts and unknown prices. Import tests cover
combined, gear and crafting files, malformed values, the dry run and the
no-ledger guarantee.

The Windows smoke tests open the window on a disposable profile, find the
window by the child process ID, and verify a clean stop. The Big Drops test also
checks that its loot row is unchanged. The CP test imports a
`vision-cp-plan-v1` example plan with no leaf count into the profile, posts Tab
and End to switch the rail to CP Intelligence, clicks the 510 preset, then
posts the same key messages that a user types: target 600, catalyst 99, clear
witch, leaf 20. It presses F5 after the edits and checks that the imported
values return. It parses the diagnostic page lines and checks the initial
example flag, the final imported values, the edited values, the cleared example
flag, the unknown leaf and cleared witch, `unpriced: 3`, `edited: true`, the
required whole bundles, CP progress and stock-cover splits for the edited
target and that the profile still holds only `planner-state.json` — no ledger,
quote cache or settings file. The input strip, progress bar, six-column table
and stock-cover pie were not visually reviewed on a disposable window; their
layout is covered by pure rectangle tests, not a screenshot. Visual layout at
every DPI and with live BDO remains open.
