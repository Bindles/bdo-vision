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
| Index creation | 102.41 ms | 103.58 ms | 102.93 ms | two loot indexes, one-time on a new profile |
| Overview, cold | 14.06 ms | 14.28 ms | 13.82 ms | series + streaks + hourly + top items + lifetime |
| Overview, warm | 0.14 ms | 0.18 ms | 0.17 ms | revision-aware cache hit |
| 30-day series | 2.54 ms | 2.61 ms | 2.71 ms | one covering-index aggregate |
| Top 5 items | 0.82 ms | 0.85 ms | 0.88 ms | one covering-index aggregate |
| Hourly bins | 0.63 ms | 0.61 ms | 0.66 ms | one covering-index aggregate |
| Weekly report | 8.25 ms | 8.90 ms | 8.54 ms | aggregate + report payload |
| Verified 100k backup | 783.29 ms | 781.01 ms | 787.14 ms | source check + SQLite backup + destination integrity check |
| Markdown render | 0.05 ms | 0.06 ms | 0.05 ms | in-memory render |
| Palette search, 500 | 4.94 ms | 4.71 ms | 5.26 ms | current one-shot 500-command query |
| Palette index build, 5,000 | 45.38 ms | 45.90 ms | 45.25 ms | one-time when the palette opens |
| Palette search, 5,000, prepared | 6.63 ms | 7.76 ms | 7.75 ms | interactive query after the build |
| Palette search, 5,000, one-shot | 53.24 ms | 52.79 ms | 53.34 ms | current one-shot path, for comparison |
| Palette item catalog | 36.75 ms | 37.02 ms | 36.98 ms | 2,000 item names, first open after a change |
| Recent sessions | 13.88 ms | 14.46 ms | 13.98 ms | lean dashboard projection, one 100k row session |
| Session row load | 139.44 ms | 139.48 ms | 137.07 ms | old full-row load only |
| Full session summary | 2,305.90 ms | 2,391.27 ms | 2,256.61 ms | old row load + `grind_summary` |
| 100k reader samples | 37.12 ms | 36.05 ms | 35.81 ms | bounded rolling monitor |
| Reader snapshot | 0.04 ms | 0.04 ms | 0.04 ms | sort of the 240-value window |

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
drop per cycle. This table shows two five-cycle runs on 14 December 2026; the
entries are medians, not exact promises.

| Tk main-thread stage | Realistic, 3,010 members | Stress, 100,020 members |
| --- | ---: | ---: |
| Overview query | 19.0 ms | 19.5 ms |
| Recent-session query | 1.0 ms | 19.4 ms |
| Recent-session table update | 0.6 ms | 0.8 ms |
| Recent sessions, query + table | 1.6 ms | 20.3 ms |
| Trend chart | 0.8 ms | 0.8 ms |
| Hourly chart | 0.55 ms | 0.56 ms |
| Charts, both | 1.3 ms | 1.4 ms |
| Top-items tree | 1.3 ms | 1.35 ms |
| Tree updates, both | 1.9 ms | 2.1 ms |
| Goal widgets | 0.72 ms | 0.82 ms |
| Reader health widgets | 0.23 ms | 0.24 ms |
| Full refresh with stage flushes | 25.7 ms | 44.8 ms |
| Full refresh, cold | 25.8 ms | 44.7 ms |
| Full refresh, warm | 6.0 ms | 25.1 ms |

The realistic session had 12,008 units and 3,010 members. The stress session
had 400,015 units and 100,020 members. Both ran for about one hour. The stage
refreshes add a new drop each cycle, so their overview query is cold; the warm
rows have no new drop and use the cached overview.

At the two-second refresh interval, a realistic warm refresh uses **0.30%** of
the Tk main thread (6.0 / 2000). A realistic cold refresh uses **1.29%**. The
stress warm refresh uses **1.25%**, and the stress cold refresh uses **2.24%**.
In normal play, charts and both trees together are about 3.2 ms; the overview
query is the largest cold cost, and the session query is only 1.0 ms. The
stress case raises the session query to 19.4 ms because it scans 100,000
members. That is the bounded worst case, not the normal session cost.

Full-refresh wall time includes host scheduler delays. Across the two runs the
realistic warm refresh was 5.96–6.13 ms and the stress warm refresh was
25.04–25.15 ms. The stage medians are the useful cost figures.

## Before and after

| Measurement | Before | After | Change |
| --- | ---: | ---: | ---: |
| Index creation | 184.9 ms | 102.9 ms | −44% |
| Cold overview | 49.9 ms | 14.1 ms | −72% |
| 30-day series | 39.4 ms | 2.6 ms | −93% |
| Top 5 items | 9.0 ms | 0.8 ms | −91% |
| Hourly bins | 8.3 ms | 0.6 ms | −93% |
| Weekly report | 42.5 ms | 8.5 ms | −80% |
| Verified backup | 1,032 ms | 783 ms | −24% |
| Palette search, 500 | 8.2 ms | 4.9 ms | −40% |
| Benchmark database size | 14.23 MiB | 12.94 MiB | −9% |
| Loot indexes | 4 | 2 | −2 |
| Recent sessions | 2,306 ms | 14.1 ms | −99% |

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
  one-shot search before this pass to 6.6–7.8 ms per prepared search, after a
  45 ms build. Open plus the first query is roughly equal to one old search;
  every later keystroke saves about 40 ms.
- **The dashboard stopped loading full sessions.** `CommandCenter` used
  `GrindTracker.summaries()`, which loads every member row and runs
  `grind_summary()` for the current session. With 100,000 rows in one active
  session, the row load alone took 137–139 ms and the summary took 2.3 s. The
  page shows only spot, duration and units, so it now calls the lean
  `recent_sessions()` SQL projection: 13.9–14.5 ms. The Grind page keeps its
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
| Overview cache | 0.2 ms warm; 0.06 ms fingerprint | Avoids a 14 ms refresh on every idle tick; kept |
| Prepared palette index | 45 ms once on 5,000 commands | 7 ms keystrokes instead of 53 ms; kept, cleared on close |
| Palette item catalog | 37 ms at 2,000 names, then cached | Complete recorded-item search; kept |
| Lean recent sessions | 14 ms per refresh at 100k members | Replaces a 2.3 s full summary; kept |
| Silver pricing | about 31 ms only when enabled | Optional goal; skipped when zero |
| Reader monitor | 0.36–0.37 µs per scan; 0.04 ms snapshot | Bounded health evidence with no OCR; kept |
| Weekly report | 8.3–8.9 ms, explicit action | Private recap; kept |
| Verified backup | 783–787 ms at 100k, startup and changed profile only | Safety copy with integrity check; kept |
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
- The recent-session projection is bounded to five rows and never loads item
  rows or prices.
- Command Center refresh is driven by the existing Insights tick. It performs no
  OCR, capture or network request, and only refreshes while its tab is visible.
- The palette index is rebuilt only when the palette opens, and it is released
  when the palette closes. Normalization, command copying and index rebuilding
  happen once per open, not per keypress; scoring still happens per query.
- Weekly reports read accepted rows only and write explicitly to a user-chosen
  local file.

## Scope

No claim is made that 100,000-row measurement equals live game performance.
Capture, Tesseract, Windows OCR, the planner bridge, overlay rendering and BDO
itself are outside this benchmark. Those remain measured and accepted through
their existing diagnostics and live checks.
