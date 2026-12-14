# BDO Vision 3.0 — measured performance

These are local measurements on the development machine (Windows, Python 3.14,
SQLite, 14 December 2026). They are cost measurements on disposable data, not
OCR accuracy claims or a guarantee for another PC.

## Benchmark

```bash
python dev.py bench
```

The benchmark creates a temporary SQLite database with **100,000 accepted loot
rows** and **2,000 distinct item names**, spread across a year. It also creates
one active grind session with all 100,000 rows as members, so the dashboard
session path has a realistic worst case. It never opens or touches the real
profile.

The pass changed the index set, the interactive palette path and the Command
Center session path. Three runs after the changes:

| Measurement | Run 1 | Run 2 | Run 3 | What it covers |
| --- | ---: | ---: | ---: | --- |
| Index creation | 95.65 ms | 92.48 ms | 90.78 ms | two loot indexes, one-time on a new profile |
| Overview, cold | 13.39 ms | 13.54 ms | 13.72 ms | series + streaks + hourly + top items + lifetime |
| Overview, warm | 0.13 ms | 0.12 ms | 0.10 ms | revision-aware cache hit |
| 30-day series | 2.52 ms | 2.67 ms | 2.43 ms | one covering-index aggregate |
| Top 5 items | 0.79 ms | 0.76 ms | 0.78 ms | one covering-index aggregate |
| Hourly bins | 0.64 ms | 0.58 ms | 0.58 ms | one covering-index aggregate |
| Weekly report | 7.95 ms | 8.01 ms | 8.05 ms | aggregate + report payload |
| Verified 100k backup | 716.88 ms | 693.34 ms | 714.57 ms | source check + SQLite backup + destination integrity check |
| Markdown render | 0.05 ms | 0.05 ms | 0.05 ms | in-memory render |
| Palette search, 500 | 4.42 ms | 4.66 ms | 4.27 ms | current one-shot 500-command query |
| Palette index build, 5,000 | 39.85 ms | 42.00 ms | 40.41 ms | one-time when the palette opens |
| Palette search, 5,000, prepared | 6.09 ms | 6.20 ms | 5.80 ms | interactive query after the build |
| Palette search, 5,000, one-shot | 48.98 ms | 49.10 ms | 50.87 ms | current one-shot path, for comparison |
| Palette item catalog | 33.92 ms | 34.67 ms | 38.69 ms | 2,000 item names, first open after a change |
| Recent sessions | 14.36 ms | 13.61 ms | 13.62 ms | lean dashboard projection, one 100k row session |
| Session row load | 130.64 ms | 132.05 ms | 133.23 ms | old full-row load only |
| Full session summary | 2,158.53 ms | 2,132.64 ms | 2,110.44 ms | old row load + `grind_summary` |
| 100k reader samples | 34.31 ms | 35.22 ms | 34.37 ms | bounded rolling monitor |
| Reader snapshot | 0.03 ms | 0.03 ms | 0.04 ms | sort of the 240-value window |

## Tk main-thread profile

```bash
python dev.py profile-center
```

The SQL benchmark does not include Tk layout or drawing. This profile opens the
real workspace and Command Center against a temporary 100,000-row profile with
2,000 item names. The window is mapped at 1000×680 behind an invisible alpha,
so the Command Center canvas has a real 780×142 size. The application's
scheduled timers are cancelled before timing. Each refresh runs on the Tk main
thread. `update_idletasks()` flushes the pending Tk drawing; the Windows
compositor is outside this measurement.

Two live-session cases run in the same page. The realistic case attaches 3,000
recent rows to a one-hour grind. The stress case then attaches all 100,000
ledger rows to the same session. Each case uses five cycles and adds one new
drop per cycle. This table shows one five-cycle run on 14 December 2026; the
entries are medians, not exact promises.

| Tk main-thread stage | Realistic, 3,010 members | Stress, 100,020 members |
| --- | ---: | ---: |
| Overview query | 18.7 ms | 19.1 ms |
| Recent-session query | 1.0 ms | 19.1 ms |
| Recent-session table update | 0.6 ms | 0.7 ms |
| Recent sessions, query + table | 1.5 ms | 19.7 ms |
| Trend chart | 0.7 ms | 0.8 ms |
| Hourly chart | 0.55 ms | 0.6 ms |
| Charts, both | 1.3 ms | 1.4 ms |
| Top-items tree | 1.4 ms | 1.2 ms |
| Tree updates, both | 2.0 ms | 1.9 ms |
| Goal widgets | 0.7 ms | 0.7 ms |
| Reader health widgets | 0.23 ms | 0.23 ms |
| Full refresh with stage flushes | 25.0 ms | 43.8 ms |
| Full refresh, cold | 25.1 ms | 43.7 ms |
| Full refresh, warm | 5.8 ms | 24.6 ms |

The realistic session had 12,008 units and 3,010 members. The stress session
had 400,015 units and 100,020 members. Both ran for about one hour. The stage
refreshes add a new drop each cycle, so their overview query is cold; the warm
rows have no new drop and use the cached overview.

At the two-second refresh interval, a realistic warm refresh uses **0.29%** of
the Tk main thread (5.8 / 2000). A realistic cold refresh uses **1.26%**. The
stress warm refresh uses **1.23%**, and the stress cold refresh uses **2.18%**.
In normal play, charts and both trees together are about 3.3 ms; the overview
query is the largest cold cost, and the session query is only 1.0 ms. The
stress case raises the session query to 19.1 ms because it scans 100,000
members. That is the bounded worst case, not the normal session cost.

Full-refresh wall time includes host scheduler delays. Repeated runs varied by
less than 1 ms on the warm refresh. The stage medians are the useful cost figures.

## Before and after

| Measurement | Before | After | Change |
| --- | ---: | ---: | ---: |
| Index creation | 184.9 ms | 92.5 ms | −50% |
| Cold overview | 49.9 ms | 13.5 ms | −73% |
| 30-day series | 39.4 ms | 2.5 ms | −94% |
| Top 5 items | 9.0 ms | 0.8 ms | −91% |
| Hourly bins | 8.3 ms | 0.6 ms | −93% |
| Weekly report | 42.5 ms | 8.0 ms | −81% |
| Verified backup | 1,032 ms | 715 ms | −31% |
| Palette search, 500 | 8.2 ms | 4.4 ms | −46% |
| Benchmark database size | 14.23 MiB | 12.94 MiB | −9% |
| Loot indexes | 4 | 2 | −2 |
| Recent sessions | 2,306 ms | 13.6 ms | −99% |

The before numbers use the old code and index set. The index and query changes
are measured on the same 100k-row shape; the old 38 ms figure in the 3.0.0 note
came from an earlier host/run and is replaced by this table.

## What changed

- **Two indexes replace four.** `v3_loot_cover` on
  `(recorded_at, item, quantity, kind)` serves the day series, top items, hourly
  bins and lifetime total from the index. `v3_loot_day` remains because
  `DISTINCT day` is faster from the narrow index: 5.3 ms versus 11.2 ms for
  streak work. The old single-column `recorded_at`, `item` and `kind` indexes
  are dropped only after the cover shape is checked. The data table is never
  changed by an index operation.
- **The `item` index was actively harmful.** In the earlier 80-name check, the
  palette catalog query took **306 ms** with it and **35 ms** without it,
  because the index added table lookups before the group and sort. It was
  removed.
- **The palette prepares once.** `PreparedSearch` normalizes titles, subtitles,
  sections and keywords once and stores a 64-bit character mask for each field.
  A query rejects a field in constant time when a query character cannot occur
  there. On 5,000 commands the interactive path changed from about 93 ms per
  one-shot search before this pass to 6.1 ms per prepared search, after a 40 ms
  build. Open plus the first query is about 46 ms, close to the current 49 ms
  one-shot path; every later keystroke saves about 43 ms compared with it.
- **The dashboard stopped loading full sessions.** `CommandCenter` used
  `GrindTracker.summaries()`, which loads every member row and runs
  `grind_summary()` for the current session. With 100,000 rows in one active
  session, the row load alone took 130–133 ms and the summary took 2.1 s. The
  page shows only spot, duration and units, so it now calls the lean
  `recent_sessions()` SQL projection: 13.6–14.4 ms. The Grind page keeps its
  full summaries for its own view.
- **The silver goal is opt-in work.** Command Center no longer loads the price
  book or scans the week when the silver goal is zero. That removed about 31 ms
  on the Tk thread every two seconds for the default state.

## Is each layer worth its cost?

| Layer | Measured cost | Benefit and decision |
| --- | --- | --- |
| `v3_loot_day` index | about 49 ms once; 1.8 MiB | Streak work 5.3 ms instead of 11.2 ms; kept |
| `v3_loot_cover` index | about 73 ms once | Cold overview 50 → 14 ms; kept |
| Old date/item/kind indexes | 62 + 35 + 35 ms once | Not used or slower; removed, net database 1.29 MiB smaller |
| Overview cache | 0.1 ms warm; 0.06 ms fingerprint | Avoids a 14 ms refresh on every idle tick; kept |
| Prepared palette index | 40 ms once on 5,000 commands | 6 ms keystrokes instead of 49 ms; kept, cleared on close |
| Palette item catalog | 34 ms at 2,000 names, then cached | Complete recorded-item search; kept |
| Lean recent sessions | 13.6 ms per refresh at 100k members | Replaces a 2.1 s full summary; kept |
| Silver pricing | about 31 ms only when enabled | Optional goal; skipped when zero |
| Reader monitor | 0.34 µs per scan; 0.03 ms snapshot | Bounded health evidence with no OCR; kept |
| Weekly report | 7.9–8.1 ms, explicit action | Private recap; kept |
| Verified backup | 693–717 ms at 100k, startup and changed profile only | Safety copy with integrity check; kept |
| Reader/capture/OCR | outside this benchmark | Measured by existing reader diagnostics; no new claim |

The 100k-row cold overview is now about **14 ms** and the warm cache about
**0.2 ms**. The 19,000-row real profile is materially smaller. The UI cache
serves repeated Command Center refreshes without another aggregate scan; new
recorded rows invalidate it through the SQLite change fingerprint.

The verified backup is a 100k-row copy including source readability, the SQLite
backup API and a destination integrity check. It is startup work, not an
analytics query, and the real 19,000-row profile is materially smaller. Startup
backup skips an unchanged profile on a repeat launch.

## Why it stays bounded

- The overview cache key includes the database identity, day, window and a
  cheap `data_version`/`total_changes` fingerprint.
- Reader and capture-gap samples use fixed-size deques; 100,000 observations do
  not grow memory with the history.
- Daily series, top items, hourly bins and lifetime totals are computed in
  SQLite from one covering index rather than by loading the full ledger into
  Python.
- Current and best streak share one distinct-day scan.
- The Command Center requests five recent-session rows; the helper accepts the
  caller's limit and never loads item rows or prices.
- Command Center refresh is driven by the existing Insights tick. It performs no
  OCR, capture or network request, and only refreshes while its tab is visible.
- The palette index is rebuilt only when the palette opens, and it is released
  when the palette closes. Normalization and index rebuilding happen once per
  open; scoring and copying only the returned rows happen per query.
- Weekly reports read accepted rows only and write explicitly to a user-chosen
  local file.

## Scope

No claim is made that 100,000-row measurement equals live game performance.
Capture, Tesseract, Windows OCR, the planner bridge, overlay rendering and BDO
itself are outside this benchmark. Those remain measured and accepted through
their existing diagnostics and live checks.
