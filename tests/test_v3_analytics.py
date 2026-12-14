"""Correctness and latency regressions for the 3.0 command-center analytics."""

import json
import sqlite3
import sys
import time
import unittest
from datetime import date, datetime, timedelta
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "desktop"))
import v3_analytics as analytics


SCHEMA = """
CREATE TABLE loot (
    id INTEGER PRIMARY KEY,
    recorded_at TEXT NOT NULL,
    session TEXT NOT NULL,
    item TEXT NOT NULL,
    quantity INTEGER NOT NULL,
    source TEXT NOT NULL,
    kind TEXT NOT NULL DEFAULT 'Drop'
)
"""


def database():
    db = sqlite3.connect(":memory:")
    db.execute(SCHEMA)
    db.execute(
        "CREATE TABLE insight_members (session TEXT NOT NULL, loot_id INTEGER NOT NULL, "
        "PRIMARY KEY(session,loot_id))"
    )
    db.execute(
        "CREATE TABLE insight_sessions (id TEXT PRIMARY KEY, created_at REAL NOT NULL, "
        "active_seconds REAL NOT NULL, label TEXT NOT NULL DEFAULT '', "
        "activity TEXT NOT NULL DEFAULT 'Other', ended_at REAL)"
    )
    db.execute("CREATE TABLE grind_details (session TEXT PRIMARY KEY, spot TEXT NOT NULL, goal INTEGER NOT NULL)")
    return db


def add(db, day, item, quantity, kind="Drop", hour=12):
    db.execute(
        "INSERT INTO loot(recorded_at,session,item,quantity,source,kind) "
        "VALUES (?,?,?,?,?,?)",
        (f"{day}T{hour:02}:00:00-05:00", "s", item, quantity, "OCR", kind),
    )


class AnalyticsTests(unittest.TestCase):
    def setUp(self):
        analytics.clear_cache()

    def test_indexes_replace_unused_narrow_indexes_and_missing_tables_are_safe(self):
        empty = sqlite3.connect(":memory:")
        analytics.ensure_indexes(empty)  # no loot table yet
        empty.close()

        db = database()
        try:
            # A 3.0.0 profile has the three narrow indexes. The next launch must
            # replace them with the covering index, without touching loot rows.
            for statement in (
                "CREATE INDEX v3_loot_recorded_at ON loot(recorded_at)",
                "CREATE INDEX v3_loot_item ON loot(item)",
                "CREATE INDEX v3_loot_kind ON loot(kind)",
            ):
                db.execute(statement)
            add(db, "2026-01-10", "Milk", 2)
            db.commit()
            analytics.ensure_indexes(db)
            indexes = {row[1] for row in db.execute("PRAGMA index_list('loot')")}
            self.assertIn("v3_loot_day", indexes)
            self.assertIn("v3_loot_cover", indexes)
            self.assertFalse({"v3_loot_recorded_at", "v3_loot_item", "v3_loot_kind"} & indexes)
            self.assertEqual(db.execute("SELECT COUNT(*), SUM(quantity) FROM loot").fetchone(), (1, 2))
            plan = [row[3] for row in db.execute(
                "EXPLAIN QUERY PLAN SELECT item, SUM(quantity) FROM loot "
                "WHERE recorded_at >= ? AND recorded_at < ? GROUP BY item",
                ("2026-01-01", "2026-01-11"),
            )]
            self.assertTrue(any("v3_loot_cover" in step for step in plan), plan)
            members = {row[1] for row in db.execute("PRAGMA index_list('insight_members')")}
            self.assertIn("v3_insight_members_session", members)
        finally:
            db.close()

    def test_a_wrong_named_cover_does_not_remove_the_old_indexes(self):
        db = database()
        try:
            db.execute("CREATE INDEX v3_loot_recorded_at ON loot(recorded_at)")
            db.execute("CREATE INDEX v3_loot_cover ON loot(kind)")
            analytics.ensure_indexes(db)
            indexes = {row[1] for row in db.execute("PRAGMA index_list('loot')")}
            self.assertIn("v3_loot_recorded_at", indexes)
        finally:
            db.close()

    def test_empty_profile_is_zero_filled_not_invented(self):
        db = database()
        try:
            series = analytics.daily_series(db, 3, "2026-01-10")
            self.assertEqual([row["date"] for row in series], ["2026-01-08", "2026-01-09", "2026-01-10"])
            self.assertTrue(all(row["units"] == 0 and row["events"] == 0 for row in series))
            self.assertEqual(analytics.current_streak(db, "2026-01-10"), 0)
            self.assertEqual(analytics.best_streak(db), 0)
            self.assertEqual(analytics.top_items(db, 7, 5, "2026-01-10"), [])
            self.assertEqual(analytics.hourly_units(db, 7, "2026-01-10"), [0] * 24)
            result = analytics.overview(db, 7, "2026-01-10")
            self.assertEqual(result["week_units"], 0)
            self.assertIsNone(result["week_delta"])
            self.assertEqual(result["best_day"], None)
            self.assertEqual(len(result["series"]), 14)
            self.assertEqual(result["lifetime_units"], 0)
            json.dumps(result)
        finally:
            db.close()

    def test_daily_series_groups_units_events_rare_and_crafted(self):
        db = database()
        try:
            add(db, "2026-01-08", "Milk", 4)
            add(db, "2026-01-08", "Rare", 1, "Rare drop")
            add(db, "2026-01-08", "Craft", 2, "Crafted")
            add(db, "2026-01-10", "Milk", 3)
            series = analytics.daily_series(db, 3, "2026-01-10")
            self.assertEqual(series[0], {"date": "2026-01-08", "units": 7, "events": 3, "rare": 1, "crafted": 2})
            self.assertEqual(series[1]["units"], 0)
            self.assertEqual(series[2]["units"], 3)
        finally:
            db.close()

    def test_streaks_have_a_current_day_grace_and_a_best_run(self):
        db = database()
        try:
            for day in ("2026-01-05", "2026-01-06", "2026-01-07", "2026-01-08", "2026-01-09"):
                add(db, day, "Milk", 1)
            self.assertEqual(analytics.current_streak(db, "2026-01-10"), 5)
            add(db, "2026-01-10", "Milk", 1)
            self.assertEqual(analytics.current_streak(db, "2026-01-10"), 6)
            add(db, "2025-12-01", "Old", 1)
            add(db, "2025-12-02", "Old", 1)
            add(db, "2025-12-03", "Old", 1)
            self.assertEqual(analytics.best_streak(db), 6)
        finally:
            db.close()

        gap = database()
        try:
            add(gap, "2026-01-01", "Milk", 1)
            add(gap, "2026-01-03", "Milk", 1)
            self.assertEqual(analytics.current_streak(gap, "2026-01-10"), 0)
            self.assertEqual(analytics.best_streak(gap), 1)
        finally:
            gap.close()

    def test_recent_sessions_is_lean_and_uses_the_live_clock(self):
        db = database()
        try:
            add(db, "2026-01-09", "Milk", 4)
            add(db, "2026-01-10", "Aloe", 3)
            milk = db.execute("SELECT id FROM loot WHERE item='Milk'").fetchone()[0]
            aloe = db.execute("SELECT id FROM loot WHERE item='Aloe'").fetchone()[0]
            db.execute(
                "INSERT INTO insight_sessions(id,created_at,active_seconds,label,activity,ended_at) "
                "VALUES ('live',100,10,'Live run','Grinding',NULL)"
            )
            db.execute(
                "INSERT INTO insight_sessions(id,created_at,active_seconds,label,activity,ended_at) "
                "VALUES ('done',200,30,'Done run','Treasure hunt',400)"
            )
            db.execute(
                "INSERT INTO insight_sessions(id,created_at,active_seconds,label,activity,ended_at) "
                "VALUES ('craft',300,50,'Craft run','Crafting',500)"
            )
            db.executemany(
                "INSERT INTO insight_members(session,loot_id) VALUES (?,?)",
                (("live", milk), ("done", aloe)),
            )
            db.execute("INSERT INTO grind_details VALUES ('live','Gyfin','1')")
            db.execute("INSERT INTO grind_details VALUES ('done','Crypt','1')")
            rows = analytics.recent_sessions(db, 5, live_id="live", live_seconds=99)
            self.assertEqual([row["id"] for row in rows], ["done", "live"])
            self.assertEqual(rows[0]["spot"], "Crypt")
            self.assertEqual(rows[0]["observed_seconds"], 30)
            self.assertEqual(rows[0]["units"], 3)
            self.assertEqual(rows[1]["observed_seconds"], 99)
            self.assertEqual(rows[1]["units"], 4)
            self.assertNotIn("ended_at", rows[0])
            self.assertEqual(len(analytics.recent_sessions(db, 1)), 1)
        finally:
            db.close()

    def test_recent_sessions_returns_empty_for_older_session_columns(self):
        db = database()
        try:
            db.execute("DROP TABLE insight_sessions")
            db.execute(
                "CREATE TABLE insight_sessions "
                "(id TEXT PRIMARY KEY, created_at REAL NOT NULL, active_seconds REAL NOT NULL)"
            )
            self.assertEqual(analytics.recent_sessions(db), [])
        finally:
            db.close()

    def test_top_items_are_quantity_sorted_then_name(self):
        db = database()
        try:
            add(db, "2026-01-09", "Milk", 3)
            add(db, "2026-01-09", "Milk", 2)
            add(db, "2026-01-10", "Aloe", 4)
            add(db, "2026-01-10", "Cron", 1)
            rows = analytics.top_items(db, 7, 2, "2026-01-10")
            self.assertEqual(rows[0], {"item": "Milk", "quantity": 5, "events": 2})
            self.assertEqual(rows[1], {"item": "Aloe", "quantity": 4, "events": 1})
        finally:
            db.close()

    def test_hourly_units_parses_iso_and_skips_damaged_timestamps(self):
        db = database()
        try:
            add(db, "2026-01-10", "Dawn", 2, hour=5)
            add(db, "2026-01-10", "Late", 3, hour=23)
            db.execute(
                "INSERT INTO loot(recorded_at,session,item,quantity,source,kind) VALUES (?,?,?,?,?,?)",
                ("not-a-timestamp", "s", "Broken", 9, "OCR", "Drop"),
            )
            values = analytics.hourly_units(db, 1, "2026-01-10")
            self.assertEqual(values[5], 2)
            self.assertEqual(values[23], 3)
            self.assertEqual(sum(values), 5)
        finally:
            db.close()

    def test_overview_compares_the_previous_week_and_caches_revision(self):
        db = database()
        try:
            # Current week: Jan 8-14. Previous week: Jan 1-7.
            add(db, "2026-01-01", "Old", 50)
            add(db, "2026-01-08", "Now", 100)
            result = analytics.overview(db, 7, "2026-01-14")
            self.assertEqual(result["week_units"], 100)
            self.assertEqual(result["previous_week_units"], 50)
            self.assertAlmostEqual(result["week_delta"], 1.0)
            self.assertEqual(result["active_days"], 1)
            self.assertEqual(result["average_per_active_day"], 100.0)
            self.assertEqual(result["best_day"], {"date": "2026-01-08", "units": 100})
            self.assertEqual(result["lifetime_units"], 150)
            self.assertEqual(len(result["series"]), 14)
            self.assertEqual(result["series"][0]["date"], "2026-01-01")
            self.assertEqual(result["series"][-1]["date"], "2026-01-14")
            self.assertEqual(result["top_items"][0]["item"], "Now")

            add(db, "2026-01-14", "Now", 5)
            refreshed = analytics.overview(db, 7, "2026-01-14")
            self.assertEqual(refreshed["today_units"], 5)
            self.assertEqual(refreshed["week_units"], 105)
            analytics.clear_cache()
            self.assertEqual(analytics.overview(db, 7, "2026-01-14")["week_units"], 105)
        finally:
            db.close()

    def test_overview_has_json_safe_types(self):
        db = database()
        try:
            add(db, "2026-01-10", "Milk", 2)
            result = analytics.overview(db, 7, date(2026, 1, 10))
            json.dumps(result)
            self.assertIsInstance(result["week_units"], int)
            self.assertIsInstance(result["average_per_active_day"], float)
            self.assertIsInstance(result["hourly"], list)
        finally:
            db.close()

    def test_100k_row_overview_stays_fast(self):
        db = sqlite3.connect(":memory:")
        try:
            db.execute(SCHEMA)
            base = date(2025, 1, 1)
            rows = []
            for index in range(100_000):
                day = base + timedelta(days=index % 365)
                rows.append(
                    (
                        f"{day.isoformat()}T{index % 24:02}:00:00-05:00",
                        "perf",
                        f"Item {index % 40}",
                        (index % 5) + 1,
                        "OCR",
                        "Rare drop" if index % 17 == 0 else "Drop",
                    )
                )
            db.executemany(
                "INSERT INTO loot(recorded_at,session,item,quantity,source,kind) "
                "VALUES (?,?,?,?,?,?)",
                rows,
            )
            db.commit()
            analytics.ensure_indexes(db)
            analytics.clear_cache()
            started = time.perf_counter()
            cold = analytics.overview(db, 7, "2026-01-10")
            cold_ms = (time.perf_counter() - started) * 1000
            started = time.perf_counter()
            warm = analytics.overview(db, 7, "2026-01-10")
            warm_ms = (time.perf_counter() - started) * 1000
            self.assertEqual(cold, warm)
            self.assertGreater(cold["lifetime_units"], 0)
            # The covering index measures about 16 ms on this host. Keep a
            # generous ceiling for slower CI, but fail a large regression.
            self.assertLess(cold_ms, 250, f"cold overview took {cold_ms:.1f} ms")
            self.assertLess(warm_ms, 20, f"warm overview took {warm_ms:.1f} ms")
        finally:
            db.close()


if __name__ == "__main__":
    unittest.main()
