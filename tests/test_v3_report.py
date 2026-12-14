"""Regression coverage for the 3.0 private weekly recap and atomic export."""

import json
import sqlite3
import sys
import tempfile
import unittest
from datetime import date, datetime
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "desktop"))
from v3_report import (
    PRIVACY,
    build_report,
    render_json,
    render_markdown,
    write_report,
)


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
CREATE TABLE insight_sessions (
    id TEXT PRIMARY KEY,
    created_at REAL NOT NULL,
    active_seconds REAL NOT NULL,
    label TEXT NOT NULL DEFAULT '',
    activity TEXT NOT NULL DEFAULT 'Other',
    ended_at REAL
);
CREATE TABLE insight_members (
    session TEXT NOT NULL,
    loot_id INTEGER NOT NULL,
    PRIMARY KEY(session,loot_id)
);
"""


def database(with_sessions=True):
    db = sqlite3.connect(":memory:")
    db.executescript(SCHEMA if with_sessions else SCHEMA.split("CREATE TABLE insight_sessions")[0])
    return db


def add(db, day, item, quantity, kind="Drop", hour=12, session=""):
    cursor = db.execute(
        "INSERT INTO loot(recorded_at,session,item,quantity,source,kind) VALUES (?,?,?,?,?,?)",
        (f"{day}T{hour:02}:00:00-05:00", session, item, quantity, "OCR", kind),
    )
    return cursor.lastrowid


class ReportTests(unittest.TestCase):
    def test_known_week_totals_daily_comparison_and_top_items(self):
        db = database(with_sessions=False)
        try:
            add(db, "2026-01-01", "Old", 50)
            add(db, "2026-01-08", "Milk", 4, "Crafted")
            add(db, "2026-01-08", "Rare", 2, "Rare drop")
            add(db, "2026-01-10", "Milk", 3)
            add(db, "2026-01-14", "Aloe", 5)
            report = build_report(
                db,
                days=7,
                today=date(2026, 1, 14),
                preferences={"platform_preferences": {"daily_goal": 10, "weekly_goal": 50, "grind_silver_goal": 1000000}},
                generated_at=datetime(2026, 1, 14, 12, 0, 0),
            )
            self.assertEqual(report["version"], "3.0")
            self.assertEqual(report["range"], {"start": "2026-01-08", "end": "2026-01-14", "days": 7})
            self.assertEqual(report["totals"], {"units": 14, "events": 4, "rare": 2, "crafted": 4, "active_days": 3})
            self.assertEqual(report["comparison"], {"previous_units": 50, "delta": -36})
            self.assertEqual(report["goals"], {"daily_units": 10, "weekly_units": 50, "silver": 1000000})
            self.assertEqual(report["top_items"][0], {"item": "Milk", "quantity": 7, "events": 2})
            self.assertEqual(len(report["daily"]), 7)
            self.assertEqual(report["daily"][0]["date"], "2026-01-08")
            self.assertEqual(report["daily"][0]["units"], 6)
            self.assertEqual(report["daily"][-1]["units"], 5)
            self.assertEqual(report["privacy"], PRIVACY)
            json.dumps(report)
        finally:
            db.close()

    def test_empty_database_is_valid_and_zero_filled(self):
        db = database(with_sessions=False)
        try:
            report = build_report(db, days=3, today="2026-02-01")
            self.assertEqual(report["totals"]["units"], 0)
            self.assertEqual(report["comparison"], {"previous_units": 0, "delta": 0})
            self.assertEqual(report["streak"], {"current": 0, "best": 0})
            self.assertEqual(len(report["daily"]), 3)
            self.assertEqual(report["top_items"], [])
            self.assertIn("No recorded items", render_markdown(report))
            json.loads(render_json(report))
        finally:
            db.close()

    def test_streak_current_day_grace_and_best(self):
        db = database(with_sessions=False)
        try:
            for day in ("2026-03-01", "2026-03-02", "2026-03-03", "2026-03-04"):
                add(db, day, "Milk", 1)
            report = build_report(db, days=1, today="2026-03-05")
            self.assertEqual(report["streak"], {"current": 4, "best": 4})
        finally:
            db.close()

    def test_sessions_are_included_when_existing_tables_are_present(self):
        db = database()
        try:
            first = add(db, "2026-04-01", "Milk", 4, session="run-1")
            second = add(db, "2026-04-01", "Aloe", 2, session="run-1")
            db.execute(
                "INSERT INTO insight_sessions VALUES (?,?,?,?,?,?)",
                ("run-1", datetime(2026, 4, 1, 10).timestamp(), 1800, "Evening grind", "Grinding", None),
            )
            db.executemany("INSERT INTO insight_members VALUES (?,?)", [("run-1", first), ("run-1", second)])
            report = build_report(db, days=2, today="2026-04-01")
            self.assertEqual(report["sessions"], [{"label": "Evening grind", "activity": "Grinding", "observed_seconds": 1800, "units": 6, "state": "running"}])
        finally:
            db.close()

    def test_markdown_escapes_html_pipes_and_private_paths(self):
        db = database(with_sessions=False)
        try:
            add(db, "2026-05-01", "C:\\Users\\name\\secret|<b>Item</b>", 1)
            report = build_report(db, days=1, today="2026-05-01")
            text = render_markdown(report)
            self.assertNotIn("<b>", text)
            self.assertNotIn("C:\\Users", text)
            self.assertIn("[redacted]", text)
            self.assertNotIn("|Item|", text)
            self.assertIn("Aggregated accepted loot only", text)
        finally:
            db.close()

    def test_unc_and_generic_absolute_paths_are_redacted(self):
        db = database()
        try:
            ident = add(db, "2026-08-02", r"\\server\share\secret.txt", 1, session="run-1")
            db.execute(
                "INSERT INTO insight_sessions VALUES (?,?,?,?,?,?)",
                ("run-1", datetime(2026, 8, 2, 10).timestamp(), 60, "/mnt/data/secret.txt", "/opt/private/run", 1),
            )
            db.execute("INSERT INTO insight_members VALUES (?,?)", ("run-1", ident))
            text = render_markdown(build_report(db, days=1, today="2026-08-02"))
            self.assertNotIn("server", text.casefold())
            self.assertNotIn("/mnt/data", text)
            self.assertNotIn("/opt/private", text)
            self.assertIn("[redacted]", text)
        finally:
            db.close()

    def test_session_labels_and_activity_are_redacted(self):
        db = database()
        try:
            ident = add(db, "2026-08-01", "Milk", 1, session="run-1")
            db.execute(
                "INSERT INTO insight_sessions VALUES (?,?,?,?,?,?)",
                ("run-1", datetime(2026, 8, 1, 10).timestamp(), 60, "C:\\Users\\name\\run", "C:\\Users\\name\\activity", 1),
            )
            db.execute("INSERT INTO insight_members VALUES (?,?)", ("run-1", ident))
            text = render_markdown(build_report(db, days=1, today="2026-08-01"))
            self.assertNotIn("C:\\Users", text)
            self.assertIn("[redacted]", text)
        finally:
            db.close()

    def test_atomic_write_json_and_markdown_and_invalid_format(self):
        db = database(with_sessions=False)
        try:
            add(db, "2026-06-01", "Milk", 2)
            report = build_report(db, days=1, today="2026-06-01")
            with tempfile.TemporaryDirectory() as folder:
                md = Path(folder) / "recap.md"
                js = Path(folder) / "recap.json"
                self.assertEqual(write_report(report, md), md)
                self.assertEqual(write_report(report, js, "json"), js)
                self.assertIn("# BDO Vision 3.0", md.read_text(encoding="utf-8"))
                self.assertEqual(json.loads(js.read_text(encoding="utf-8"))["totals"]["units"], 2)
                self.assertEqual(list(Path(folder).glob("*.tmp")), [])
                with self.assertRaises(ValueError):
                    write_report(report, Path(folder) / "bad.txt", "txt")
        finally:
            db.close()

    def test_invalid_inputs_are_rejected(self):
        db = database(with_sessions=False)
        try:
            with self.assertRaises(ValueError):
                build_report(db, days=0)
            with self.assertRaises(ValueError):
                build_report(db, days=True)
            with self.assertRaises(ValueError):
                build_report(db, today="not-a-date")
        finally:
            db.close()

    def test_missing_session_tables_do_not_break_report(self):
        db = sqlite3.connect(":memory:")
        try:
            db.execute("CREATE TABLE loot (id INTEGER PRIMARY KEY, recorded_at TEXT, item TEXT, quantity INTEGER, kind TEXT)")
            db.execute("INSERT INTO loot VALUES (1,'2026-07-01T10:00:00','Milk',1,'Drop')")
            report = build_report(db, days=1, today="2026-07-01")
            self.assertEqual(report["sessions"], [])
            self.assertEqual(report["totals"]["units"], 1)
        finally:
            db.close()


if __name__ == "__main__":
    unittest.main()
