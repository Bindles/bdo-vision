# 36 · Command Center

The 3.0 Command Center is a native workspace page built from the existing
`LootTracker`. It is an observer and reporter, not a second reader.

## Ownership

| File | Owns |
| --- | --- |
| `desktop/v3_center.py` | Command Center widgets, goals, trend charts, recap actions and item drilldown |
| `desktop/v3_commands.py` | Fresh palette command catalog, including all recorded item names |
| `desktop/v3_analytics.py` | SQLite aggregates, the two used loot indexes, removal of the old narrow indexes and the revision-aware overview cache |
| `desktop/v3_report.py` | Private Markdown/JSON recap and atomic local writes |
| `desktop/v3_palette.py` | Command ranking and the Ctrl+K Tk overlay |
| `desktop/v3_performance.py` | Bounded reader/gap/frame measurement windows and local health guards |
| `scripts/profile_v3_center.py` | Disposable Tk main-thread profile of the real Command Center |
| `desktop/loot_ui.py` | Builds the page lazily, records reader measurements, opens the workspace |
| `desktop/insights_ui.py` | Calls the page's cheap `tick()` from the existing one-second loop |
| `desktop/app.py` | Owns the palette and monitor for the application lifetime |

The page must not capture, launch OCR, start a session, send game input or make a
network request. Analytics may create the two used loot indexes on startup and
remove the old narrow indexes they replace; everything else reads the existing
ledger. The data table is never changed by an index operation.

## Data contracts

- Accepted loot is the existing `loot` table. The page never invents a missing
  read.
- `recorded_at` is an ISO local timestamp; the first ten characters are the
  local day.
- Current streak counts consecutive days ending today, or yesterday while
  today's first drop has not arrived. Best streak is the longest run in the
  complete history.
- `platform_preferences.daily_goal`, `weekly_goal` and `grind_silver_goal` are
  local goals; changing them does not change history.
- Reports contain aggregated accepted rows, tops items and optional sessions.
  They never contain screenshots, icons, profile paths, credentials or uploads.
- Report writes use a temporary file and `os.replace`; invalid formats fail
  before writing.

## Refresh and performance

`LootInsights.tick()` already runs every second. It calls
`CommandCenter.tick()`, which refreshes at most every two seconds and only when
the tab is mapped. `v3_analytics.overview()` caches for ten seconds and is
invalidated by a cheap SQLite change fingerprint. Reader measurements are
recorded in `LootTracker.finish()` from timing values the scan already produced.

The analytics query path uses `v3_loot_cover` for its date-range, top-item,
hourly and lifetime scans, and `v3_loot_day` for the distinct-day streak scan.
The old single-column `recorded_at`, `item` and `kind` indexes are removed
after the cover shape is checked: they were unused or slower, and the item index
made the palette catalog query about nine times slower in the 80-name check.
Re-run `python dev.py bench` before adding an index. The benchmark uses 2,000
distinct item names so the catalog number is not flattered by an unrealistically
small list.

The palette builds `PreparedSearch` when it opens. Normalization, duplicate
removal and character masks happen once; each keystroke scores the prepared
fields and copies only the returned rows. The page clears the index and the
command list when the palette closes. The silver goal only loads the price book
and scans the week when the goal is greater than zero; it stays off by default.

The recent-session table uses `v3_analytics.recent_sessions()`, a bounded SQL
projection of spot, duration and units. Do not call `GrindTracker.summaries()`
for those three columns: the full path loads every session row and values every
item. A 100k-row active session measured 2.3 s there versus about 1 ms for a
3,000-member hour and 19.5 ms for the 100,000-member stress case.

The before/after costs are recorded in [measured performance](../V3-PERFORMANCE.md).
`python dev.py profile-center` profiles the mapped Tk page on a disposable
100k-row synthetic grind. It profiles a realistic one-hour session with 3,000
members, then a 100,000-member stress session. On 14 December 2026 the
realistic warm refresh took 6.0 ms on the Tk main thread, including 1.0 ms for
the recent-session query and 1.3 ms for both charts. The stress warm refresh
took 25.0 ms, with 19.5 ms in the session query. Do not add a second polling
loop. Do not add OCR to make the dashboard richer.

## Palette

`LootTracker.palette_commands()` delegates to `v3_commands.palette_commands()`,
which builds fresh entries from navigation, actions, recent sessions and the
complete recorded item list. `CommandPalette` ranks them and runs the selected
callable on Tk's main thread. `Ctrl+K` is bound with `bind_all`, so it works
from the main window, workspace children and the dock. The palette closes on
Enter/Escape and shows an inline error if an action fails.

`LootTracker.save_goal_preferences()` is the single goal owner. It validates
daily, weekly and silver values, saves once, then updates every built editor in
the Command Center, Home and Grind. A later save from any view cannot overwrite
a newer goal with a stale StringVar.

## Testing

```bash
python dev.py test v3_analytics v3_report v3_palette v3_performance v3_center v3_center_profile
python dev.py test ui_smoke workspace_navigation
python dev.py bench
python dev.py profile-center
```

Tests use disposable profiles. The benchmark creates its own temporary
database. Never point either at `%USERPROFILE%\.bdo-vision`.
