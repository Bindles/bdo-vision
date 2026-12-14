"""Measured 3.0 analytics and command-search benchmark on disposable data.

Run from the repository root:

    python dev.py bench

The benchmark never opens the real profile. It creates a temporary SQLite
database with 100,000 accepted rows, then reports cold and warm timings. These
are local measurements, not OCR accuracy claims.
"""
from __future__ import annotations

import json
import sqlite3
import sys
import tempfile
import time
from datetime import date, timedelta
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "desktop"))

import v3_analytics as analytics
from v3_palette import PreparedSearch, search
from v3_performance import PerformanceMonitor
from v3_report import build_report, render_markdown
from grind_ui import grind_summary
from storage import copy_database

DISTINCT_ITEMS = 2000

SCHEMA = """
CREATE TABLE loot (
    id INTEGER PRIMARY KEY,
    recorded_at TEXT NOT NULL,
    session TEXT NOT NULL,
    item TEXT NOT NULL,
    quantity INTEGER NOT NULL,
    source TEXT NOT NULL,
    kind TEXT NOT NULL DEFAULT 'Drop'
);
CREATE TABLE insight_members (session TEXT NOT NULL, loot_id INTEGER NOT NULL, PRIMARY KEY(session,loot_id));
CREATE TABLE insight_sessions (id TEXT PRIMARY KEY, created_at REAL NOT NULL, active_seconds REAL NOT NULL,
    label TEXT NOT NULL DEFAULT '', activity TEXT NOT NULL DEFAULT 'Other', ended_at REAL);
CREATE TABLE grind_details (session TEXT PRIMARY KEY, spot TEXT NOT NULL, goal INTEGER NOT NULL);
"""


def elapsed_ms(function, *args, **kwargs):
    started = time.perf_counter()
    result = function(*args, **kwargs)
    return (time.perf_counter() - started) * 1000, result


def make_database(path, rows=100_000, distinct_items=DISTINCT_ITEMS):
    db = sqlite3.connect(str(path))
    db.executescript(SCHEMA)
    base = date(2025, 1, 1)
    today = date(2026, 12, 6)
    data = []
    for index in range(rows):
        # Spread across the year ending near the benchmark day so the windows
        # are realistic rather than all landing in one day.
        day = today - timedelta(days=(index * 37) % 365)
        data.append(
            (
                f"{day.isoformat()}T{index % 24:02}:{index % 60:02}:00-05:00",
                "benchmark",
                f"Item {index % distinct_items}",
                (index % 7) + 1,
                "OCR",
                "Rare drop" if index % 23 == 0 else "Crafted" if index % 11 == 0 else "Drop",
            )
        )
    db.executemany(
        "INSERT INTO loot(recorded_at,session,item,quantity,source,kind) VALUES (?,?,?,?,?,?)",
        data,
    )
    db.commit()
    return db


def main():
    with tempfile.TemporaryDirectory(prefix="vision-v3-bench-") as folder:
        path = Path(folder) / "benchmark.sqlite3"
        db = make_database(path)
        try:
            index_ms, _ = elapsed_ms(analytics.ensure_indexes, db)
            database_bytes = db.execute("PRAGMA page_count").fetchone()[0] * db.execute("PRAGMA page_size").fetchone()[0]
            analytics.clear_cache()
            cold_ms, cold = elapsed_ms(analytics.overview, db, 7, date(2026, 12, 6))
            warm_ms, warm = elapsed_ms(analytics.overview, db, 7, date(2026, 12, 6))
            series_ms, series = elapsed_ms(analytics.daily_series, db, 30, date(2026, 12, 6))
            top_ms, top = elapsed_ms(analytics.top_items, db, 7, 5, date(2026, 12, 6))
            hourly_ms, hourly = elapsed_ms(analytics.hourly_units, db, 7, date(2026, 12, 6))
            report_ms, report = elapsed_ms(build_report, db, days=7, today=date(2026, 12, 6), generated_at="2026-12-06T12:00:00-05:00")
            markdown_ms, markdown = elapsed_ms(render_markdown, report)
            backup_path = Path(folder) / 'verified-backup.sqlite3'
            backup_ms, _ = elapsed_ms(copy_database, path, backup_path)
            commands = [
                {
                    "id": f"command:{index}",
                    "title": f"Open workspace {index}",
                    "subtitle": "Measured command search",
                    "section": "Benchmark",
                    "keywords": f"item {index % 80} session",
                }
                for index in range(500)
            ]
            search_ms, results = elapsed_ms(search, commands, "workspace 499", 8)
            large_commands = [
                {
                    "id": f"large:{index}",
                    "title": f"Open workspace {index}",
                    "subtitle": "Measured command search",
                    "section": "Benchmark",
                    "keywords": f"item {index % 80} session",
                }
                for index in range(5000)
            ]
            build_ms, prepared = elapsed_ms(PreparedSearch, large_commands)
            prepared_ms, prepared_results = elapsed_ms(prepared.search, "workspace 4999", 8)
            large_one_shot_ms, large_results = elapsed_ms(search, large_commands, "workspace 4999", 8)
            catalog_ms, catalog = elapsed_ms(
                lambda: list(db.execute(
                    "SELECT item,SUM(quantity) FROM loot GROUP BY item "
                    "ORDER BY SUM(quantity) DESC,item COLLATE NOCASE"
                ))
            )
            monitor = PerformanceMonitor()
            record_ms, _ = elapsed_ms(lambda: [monitor.record_reader(0.001 + (i % 5) * 0.0001) for i in range(100_000)])
            snapshot_ms, snapshot = elapsed_ms(monitor.snapshot)

            # One large active grind session: measure the lean dashboard query
            # against the full row load and summary it replaced.
            db.execute(
                "INSERT INTO insight_sessions(id,created_at,active_seconds,label,activity,ended_at) "
                "VALUES ('bench',100.0,3600.0,'Benchmark run','Grinding',NULL)"
            )
            db.execute("INSERT INTO grind_details VALUES ('bench','Benchmark spot',1)")
            db.execute("INSERT INTO insight_members(session,loot_id) SELECT 'bench',id FROM loot")
            db.commit()
            recent_ms, recent_rows = elapsed_ms(analytics.recent_sessions, db, 5, live_id="bench", live_seconds=3600.0)
            row_load_ms, full_rows = elapsed_ms(
                lambda: db.execute(
                    "SELECT l.id,l.recorded_at,l.item,l.quantity,l.source,l.session,l.kind "
                    "FROM loot l JOIN insight_members m ON l.id=m.loot_id WHERE m.session='bench' ORDER BY l.id DESC"
                ).fetchall()
            )
            summary_ms, full_summary = elapsed_ms(
                grind_summary,
                {"id": "bench", "created_at": 100.0, "active_seconds": 3600.0, "ended_at": None,
                 "activity": "Grinding", "label": "Benchmark run", "targets": "[]", "goal": 1},
                full_rows,
                {},
            )
            full_ms = row_load_ms + summary_ms
            output = {
                "rows": 100_000,
                "database": "temporary benchmark profile",
                "indexes_ms": round(index_ms, 2),
                "overview_cold_ms": round(cold_ms, 2),
                "overview_warm_ms": round(warm_ms, 2),
                "daily_series_ms": round(series_ms, 2),
                "top_items_ms": round(top_ms, 2),
                "hourly_ms": round(hourly_ms, 2),
                "weekly_report_ms": round(report_ms, 2),
                "markdown_render_ms": round(markdown_ms, 2),
                "verified_backup_ms": round(backup_ms, 2),
                "palette_search_ms": round(search_ms, 3),
                "palette_index_5000_ms": round(build_ms, 2),
                "palette_prepared_5000_ms": round(prepared_ms, 2),
                "palette_one_shot_5000_ms": round(large_one_shot_ms, 2),
                "palette_catalog_ms": round(catalog_ms, 2),
                "recent_sessions_ms": round(recent_ms, 2),
                "session_row_load_ms": round(row_load_ms, 2),
                "full_session_ms": round(full_ms, 2),
                "distinct_items": DISTINCT_ITEMS,
                "database_bytes": database_bytes,
                "performance_100k_ms": round(record_ms, 2),
                "performance_snapshot_ms": round(snapshot_ms, 3),
                "assertions": {
                    "same_overview": cold == warm,
                    "series_days": len(series),
                    "top_items": len(top),
                    "hourly_buckets": len(hourly),
                    "markdown_bytes": len(markdown.encode("utf-8")),
                    "palette_results": len(results),
                    "palette_prepared_matches": [row["id"] for row in prepared_results] == [row["id"] for row in large_results],
                    "palette_catalog_rows": len(catalog),
                    "recent_session_units": recent_rows[0]["units"] if recent_rows else 0,
                    "full_session_units": full_summary["units"],
                    "reader_samples": snapshot["samples"],
                    "performance_window": snapshot["reader"]["count"],
                },
            }
            print(json.dumps(output, indent=2))
            print("\n| Measurement | Result |")
            print("| --- | ---: |")
            for key in ("indexes_ms", "overview_cold_ms", "overview_warm_ms", "daily_series_ms",
                        "top_items_ms", "hourly_ms", "weekly_report_ms", "markdown_render_ms",
                        "verified_backup_ms", "palette_search_ms", "palette_index_5000_ms",
                        "palette_prepared_5000_ms", "palette_one_shot_5000_ms",
                        "palette_catalog_ms", "recent_sessions_ms", "session_row_load_ms",
                        "full_session_ms", "performance_100k_ms", "performance_snapshot_ms"):
                print(f"| {key} | {output[key]:,.2f} ms |")
            print(f"| series days | {len(series)} |")
            print(f"| top item rows | {len(top)} |")
            print(f"| distinct item names | {DISTINCT_ITEMS} |")
        finally:
            db.close()


if __name__ == "__main__":
    main()
