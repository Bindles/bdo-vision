"""Profile the real Tk Command Center on a disposable synthetic grind.

Run from the repository root:

    python dev.py profile-center

This creates a temporary profile with 100,000 accepted loot rows. The first
profile uses a realistic one-hour live grind with 3,000 member rows. It then
attaches all 100,000 rows to the same session and profiles the stress case.
The real workspace and Command Center are mapped at 1000×680 behind an
invisible alpha, so the page has real Tk geometry. It never opens the live
profile.

The numbers are wall time on the Tk main thread with ``update_idletasks()``
flushing pending drawing. They include Tk and SQLite work, but not the Windows
compositor or OCR. Full-refresh time can include host scheduler delays; stage
costs are the useful comparison.
"""
from __future__ import annotations

import argparse
import json
import os
import sqlite3
import sys
import tempfile
from datetime import date, datetime, timedelta
from pathlib import Path
from statistics import median
from time import perf_counter
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "desktop"))


def prepare_profile(folder: Path) -> None:
    folder.mkdir(parents=True, exist_ok=True)
    database = folder / "loot-history.sqlite3"
    connection = sqlite3.connect(str(database))
    connection.execute("CREATE TABLE IF NOT EXISTS _profile_ready(x)")
    connection.commit()
    connection.close()
    (folder / "settings.json").write_text(
        json.dumps(
            {
                "loot_enabled": False,
                "auto_scan": False,
                "structured_reader": False,
                "loot_feed": "Item Drop logs",
                "item_drop_region": [0, 0, 1, 1],
                "text_feed_region": [0, 0, 1, 1],
                "rare_drop_region": [0, 0, 1, 1],
            }
        ),
        encoding="utf-8",
    )


def synthetic_rows(rows: int, items: int, session_rows: int):
    """Yield old ledger rows, then recent rows for a one-hour live session.

    The session rows are the last IDs in the table, so the profile can attach
    them without guessing timestamps. The older rows keep the overview queries
    at the full 100,000-row cost.
    """
    today = date.today()
    now = datetime.now().astimezone()
    historical = max(0, rows - session_rows)
    for index in range(historical):
        day = today - timedelta(days=1 + index % 364)
        yield (
            f"{day.isoformat()}T{(index * 7) % 24:02}:{(index * 11) % 60:02}:00-05:00",
            "synthetic-grind",
            f"Synthetic item {index % items:04d}",
            (index % 7) + 1,
            "OCR",
            "Rare drop" if index % 23 == 0 else "Crafted" if index % 11 == 0 else "Drop",
        )
    for offset in range(min(session_rows, rows)):
        stamp = now - timedelta(seconds=min(session_rows, rows) - offset)
        index = historical + offset
        yield (
            stamp.isoformat(timespec="seconds"),
            "synthetic-grind",
            f"Synthetic item {index % items:04d}",
            (index % 7) + 1,
            "OCR",
            "Rare drop" if index % 23 == 0 else "Crafted" if index % 11 == 0 else "Drop",
        )


def session_members(db, session_id: str) -> int:
    row = db.execute("SELECT COUNT(*) FROM insight_members WHERE session=?", (session_id,)).fetchone()
    return int(row[0] if row else 0)


def session_units(db, session_id: str) -> int:
    row = db.execute(
        "SELECT COALESCE(SUM(l.quantity),0) FROM loot l "
        "JOIN insight_members m ON m.loot_id=l.id WHERE m.session=?",
        (session_id,),
    ).fetchone()
    return int(row[0] if row else 0)


def install_data(app, rows: int, items: int, session_rows: int):
    db = app.loot.ledger.db
    db.executemany(
        "INSERT INTO loot(recorded_at,session,item,quantity,source,kind) VALUES (?,?,?,?,?,?)",
        synthetic_rows(rows, items, session_rows),
    )
    db.commit()

    session = app.loot.insights.session
    session.start(gate=True, activity="Grinding", label="Synthetic grind")
    session.clock.seconds = 3600.0
    session.clock.running = True
    session.clock.gate = True
    session.clock.last = perf_counter()
    session.save()
    with db:
        db.execute(
            "CREATE TABLE IF NOT EXISTS grind_details (session TEXT PRIMARY KEY, spot TEXT NOT NULL, goal INTEGER NOT NULL)"
        )
        db.execute(
            "INSERT OR REPLACE INTO grind_details(session,spot,goal) VALUES (?,?,?)",
            (session.id, "Synthetic spot", 1),
        )
        db.execute(
            "INSERT OR IGNORE INTO insight_members(session,loot_id) "
            "SELECT ?,id FROM loot ORDER BY id DESC LIMIT ?",
            (session.id, min(session_rows, rows)),
        )
    db.commit()
    app.loot.ledger.revision += 1
    return session


def attach_all_members(app, session) -> None:
    db = app.loot.ledger.db
    with db:
        db.execute(
            "INSERT OR IGNORE INTO insight_members(session,loot_id) SELECT ?,id FROM loot",
            (session.id,),
        )
    db.commit()
    session.clock.seconds = 3600.0
    session.clock.running = True
    session.clock.gate = True
    session.clock.last = perf_counter()
    session.save()


def map_center(root, app, center):
    """Map the Command Center at a real size, but keep the window invisible."""
    window = app.loot.window
    window.withdraw()
    window.geometry("1000x680+4000+4000")
    try:
        window.attributes("-alpha", 0.0)
    except Exception:
        pass
    window.deiconify()
    app.loot.tabs.select(center.frame)
    # Cancel the app's scheduled polling so only the measured calls run.
    for after_id in root.tk.call("after", "info"):
        try:
            root.after_cancel(after_id)
        except Exception:
            pass
    root.update_idletasks()
    if not window.winfo_ismapped():
        root.update()
        root.update_idletasks()
    if not window.winfo_ismapped():
        raise RuntimeError("Command Center window did not map; profile is invalid")
    if center.trend.canvas.winfo_width() < 600 or center.trend.canvas.winfo_height() < 100:
        raise RuntimeError("Command Center canvas is too small; profile is invalid")
    return window


class StageProfiler:
    """Record wall time for each measured call on the Tk main thread."""

    def __init__(self, root):
        self.root = root
        self.values: dict[str, list[float]] = {}

    def measure(self, name, function, *args, flush=True, **kwargs):
        started = perf_counter()
        try:
            return function(*args, **kwargs)
        finally:
            if flush:
                self.root.update_idletasks()
            self.values.setdefault(name, []).append((perf_counter() - started) * 1000)


def add_drop(app, session, number: int):
    ident = app.loot.ledger.add(f"Synthetic grind drop {number}", 1, kind="Drop")
    session.observe(ident, True, captured=True)
    session.clock.seconds += 2.0
    session.clock.last = perf_counter()
    session.clock.running = True
    session.clock.gate = True
    from v3_analytics import clear_cache
    clear_cache()
    return ident


def plain_refresh(root, center):
    started = perf_counter()
    center.refresh(force=True)
    root.update_idletasks()
    return (perf_counter() - started) * 1000


def profile_stages(root, center, app, session, cycles: int):
    """Run real refreshes with each stage flushed and timed separately."""
    import v3_center

    profiler = StageProfiler(root)
    real_overview = v3_center.overview
    real_sessions_query = v3_center.recent_sessions
    real_trend = center.trend.set_series
    real_hourly = center.hourly.set_values
    real_goals = center._refresh_goals
    real_items = center._refresh_items
    real_performance = center._refresh_performance
    real_sessions = center._refresh_sessions

    def overview_wrapper(*args, **kwargs):
        return profiler.measure("overview", real_overview, *args, flush=False, **kwargs)

    def sessions_query_wrapper(*args, **kwargs):
        return profiler.measure("recent_sessions_query", real_sessions_query, *args, flush=False, **kwargs)

    def trend_wrapper(series):
        # Flush KPI and goal redraws before timing the chart itself.
        profiler.measure("pending_widget_flush", root.update_idletasks, flush=False)
        return profiler.measure("trend_chart", real_trend, series)

    def hourly_wrapper(values):
        return profiler.measure("hourly_chart", real_hourly, values)

    def goals_wrapper(data):
        return profiler.measure("goal_widgets", real_goals, data)

    def items_wrapper(items):
        return profiler.measure("top_items_tree", real_items, items)

    def performance_wrapper():
        return profiler.measure("reader_health", real_performance)

    def sessions_wrapper():
        return profiler.measure("recent_sessions", real_sessions)

    v3_center.overview = overview_wrapper
    v3_center.recent_sessions = sessions_query_wrapper
    center.trend.set_series = trend_wrapper
    center.hourly.set_values = hourly_wrapper
    center._refresh_goals = goals_wrapper
    center._refresh_items = items_wrapper
    center._refresh_performance = performance_wrapper
    center._refresh_sessions = sessions_wrapper
    try:
        for number in range(cycles):
            add_drop(app, session, number)
            profiler.measure("full_refresh_with_stage_flush", center.refresh, force=True)
    finally:
        v3_center.overview = real_overview
        v3_center.recent_sessions = real_sessions_query
        center.trend.set_series = real_trend
        center.hourly.set_values = real_hourly
        center._refresh_goals = real_goals
        center._refresh_items = real_items
        center._refresh_performance = real_performance
        center._refresh_sessions = real_sessions
    return profiler.values


def derive_session_tree(stages):
    return [
        max(0.0, total - query)
        for total, query in zip(stages.get("recent_sessions", []), stages.get("recent_sessions_query", []))
    ]


def profile_once(root, center, app, session, cycles: int):
    from v3_analytics import clear_cache

    center.refresh(force=True)
    root.update_idletasks()

    cold = []
    for number in range(cycles):
        add_drop(app, session, 10_000 + number)
        cold.append(plain_refresh(root, center))
    warm = [plain_refresh(root, center) for _ in range(cycles)]
    stages = profile_stages(root, center, app, session, cycles)

    medians = {name: median(values) for name, values in stages.items()}
    tree = derive_session_tree(stages)
    if tree:
        medians["recent_sessions_tree_update"] = median(tree)
    return {
        "cold_plain_ms": [round(value, 2) for value in cold],
        "warm_plain_ms": [round(value, 2) for value in warm],
        "stages_ms": {name: [round(value, 2) for value in values] for name, values in stages.items()},
        "stage_medians_ms": {name: round(value, 2) for name, value in medians.items()},
        "session_tree_update_samples_ms": [round(value, 2) for value in tree],
    }


def table_row(center):
    tree = center.sessions_tree
    children = tree.get_children()
    if not children:
        return {}
    values = tree.item(children[0], "values")
    return {"spot": values[0], "time": values[1], "units": values[2]}


def print_table(label, result):
    print(f"\n### {label}\n")
    print("| Command Center stage | Median Tk main-thread time |")
    print("| --- | ---: |")
    names = (
        "overview", "recent_sessions_query", "recent_sessions",
        "recent_sessions_tree_update", "trend_chart", "hourly_chart",
        "top_items_tree", "goal_widgets", "reader_health",
        "full_refresh_with_stage_flush",
    )
    for name in names:
        value = result["stage_medians_ms"].get(name)
        print(f"| {name} | {value:,.2f} ms |" if value is not None else f"| {name} | — |")
    print(f"| cold full refresh | {median(result['cold_plain_ms']):,.2f} ms |")
    print(f"| warm full refresh | {median(result['warm_plain_ms']):,.2f} ms |")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--rows", type=int, default=100_000)
    parser.add_argument("--items", type=int, default=2_000)
    parser.add_argument("--session-rows", type=int, default=3_000)
    parser.add_argument("--cycles", type=int, default=5)
    args = parser.parse_args()
    if args.rows < 1 or args.items < 1 or args.cycles < 1:
        parser.error("rows, items and cycles must be positive")
    if args.session_rows < 1:
        parser.error("session-rows must be positive")

    with tempfile.TemporaryDirectory(prefix="vision-center-profile-") as folder:
        profile = Path(folder)
        prepare_profile(profile)
        os.environ["BDO_VISION_DATA_DIR"] = str(profile)

        import tkinter as tk
        from app import App

        root = tk.Tk()
        root.withdraw()
        with patch.object(App, "start_bridge"):
            app = App(root)
        app.loot.open()
        app.loot.window.withdraw()
        center = app.loot.command_center
        session = install_data(app, args.rows, args.items, args.session_rows)
        map_center(root, app, center)
        center.refresh(force=True)
        root.update_idletasks()
        canvas = center.trend.canvas

        realistic = profile_once(root, center, app, session, args.cycles)
        realistic.update(
            session_members=session_members(app.loot.ledger.db, session.id),
            session_units=session_units(app.loot.ledger.db, session.id),
            session_seconds=round(session.clock.seconds, 1),
            session_row=table_row(center),
        )

        attach_all_members(app, session)
        from v3_analytics import clear_cache
        clear_cache()
        center.refresh(force=True)
        root.update_idletasks()
        stress = profile_once(root, center, app, session, args.cycles)
        stress.update(
            session_members=session_members(app.loot.ledger.db, session.id),
            session_units=session_units(app.loot.ledger.db, session.id),
            session_seconds=round(session.clock.seconds, 1),
            session_row=table_row(center),
        )

        report = {
            "rows": args.rows,
            "distinct_items": args.items,
            "cycles": args.cycles,
            "window_mapped": bool(app.loot.window.winfo_ismapped()),
            "canvas": {"width": canvas.winfo_width(), "height": canvas.winfo_height()},
            "realistic": realistic,
            "stress": stress,
        }
        print(json.dumps(report, indent=2))
        print_table(f"Realistic live session · {realistic['session_members']:,} members", realistic)
        print_table(f"Stress session · {stress['session_members']:,} members", stress)
        print(f"| canvas size | {canvas.winfo_width()}×{canvas.winfo_height()} |")
        print(f"| rows / item names | {args.rows:,} / {args.items:,} |")
        app.loot.close()
        root.destroy()


if __name__ == "__main__":
    main()
