"""Native smoke coverage for the 3.0 Command Center and its app wiring."""

import sys
import tkinter as tk
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "desktop"))
from app import App


class CommandCenterTests(unittest.TestCase):
    def setUp(self):
        self.root = tk.Tk()
        self.root.withdraw()
        with patch.object(App, "start_bridge"):
            self.app = App(self.root)
        from v3_analytics import clear_cache
        db = self.app.loot.ledger.db
        with db:
            db.execute("DELETE FROM loot")
            db.execute("DELETE FROM insight_members")
            db.execute("DELETE FROM insight_sessions")
            db.execute("DELETE FROM grind_details")
        self.app.loot.ledger.revision += 1
        self.app.loot.platform_preferences.clear()
        clear_cache()
        self.app.loot.open()
        self.root.update_idletasks()
        self.center = self.app.loot.command_center

    def tearDown(self):
        try:
            self.app.loot.close()
        finally:
            self.root.destroy()

    def add(self, item, quantity, kind="Drop"):
        ident = self.app.loot.ledger.add(item, quantity, kind=kind)
        self.app.loot.refresh()
        self.center.refresh(force=True)
        return ident

    def test_tab_is_built_beside_home_and_navigation_covers_it(self):
        tabs = self.app.loot.tabs
        self.assertEqual(tabs.index(self.center.frame), 1)
        self.assertIn(str(self.center.frame), self.app.loot.navigation.locations)
        self.assertEqual(self.app.loot.navigation.locations[str(self.center.frame)], "Command Center")
        self.assertIn("Command Center", self.app.loot.navigation.groups)
        self.assertEqual(len(self.app.loot.navigation.groups["Command Center"]), 6)

    def test_today_trend_top_items_and_goals_refresh(self):
        self.add("Milk", 4, "Crafted")
        self.add("Aloe", 3)
        self.center.refresh(force=True)
        self.assertEqual(self.center.kpis["today"].get(), "7")
        self.assertEqual(self.center.kpis["week"].get(), "7")
        self.assertIn("Lifetime recorded units: 7", self.center.lifetime.get())
        self.assertTrue(self.center.items_tree.get_children())
        self.assertIn("Milk", self.center.items_tree.item("0", "values")[0])
        self.center.daily_goal.set("10")
        self.center.weekly_goal.set("50")
        self.center.save_goals()
        self.assertEqual(self.app.loot.platform_preferences["daily_goal"], 10)
        self.assertEqual(self.app.loot.platform_preferences["weekly_goal"], 50)
        self.assertIn("7 / 10", self.center.daily_text.get())
        self.center.daily_goal.set("0")
        self.center.save_goals()
        self.assertIn("Enter daily/weekly", self.center.goal_status.get())

    def test_no_silver_goal_skips_price_book_and_week_scan(self):
        self.center.silver_goal.set("0")
        with patch.object(self.center, "_week_silver", side_effect=AssertionError("must not price")):
            self.center._refresh_goals({"today_units": 0, "week_units": 0, "active_days": 0})
        self.assertIn("Silver goal off", self.center.silver_text.get())

    def test_silver_goal_shows_measured_priced_progress(self):
        self.add("Milk", 4)
        self.center.silver_goal.set("1000")
        self.center.save_goals()
        with patch.object(self.app.loot.insights.prices, "all", return_value={"Milk": {"unit_price": 100, "source": "Test"}}):
            self.center._silver_cache = (None, None)
            self.center.refresh(force=True)
        self.assertIn("400 / 1,000", self.center.silver_text.get())
        self.assertGreater(self.center.silver_bar["value"], 0)

    def test_palette_commands_include_navigation_actions_sessions_and_items(self):
        self.add("Milk", 4)
        self.app.loot.ledger.add("Ancient Relic", 999, recorded_at="2020-01-01T10:00:00-05:00")
        for index in range(65):
            self.app.loot.ledger.add(f"Bulk item {index}", 1, recorded_at="2020-01-02T10:00:00-05:00")
        commands = self.center.tracker.palette_commands()
        titles = {command["title"] for command in commands}
        self.assertIn("Open Command Center", titles)
        self.assertIn("Scan tool + quest", titles)
        self.assertIn("Export weekly recap", titles)
        self.assertIn("Find Milk", titles)
        self.assertIn("Find Ancient Relic", titles)
        self.assertIn("Find Bulk item 64", titles)
        self.assertEqual(len({command["id"] for command in commands}), len(commands))

    def test_palette_is_bound_and_opens(self):
        self.app.palette.open()
        self.root.update_idletasks()
        self.assertIsNotNone(self.app.palette.window)
        self.assertTrue(self.app.palette.window.winfo_exists())
        self.assertIn("Open Command Center", [row["title"] for row in self.app.palette.results])
        self.app.palette.close()

    def test_recent_sessions_table_uses_the_lean_projection(self):
        ident = self.add("Milk", 4)
        db = self.app.loot.ledger.db
        with db:
            db.execute(
                "INSERT INTO insight_sessions(id,created_at,active_seconds,label,activity,ended_at) "
                "VALUES ('lean',100,60,'Lean run','Grinding',200)"
            )
            db.execute("INSERT INTO grind_details VALUES ('lean','Benchmark spot',1)")
            db.execute("INSERT INTO insight_members VALUES ('lean',?)", (ident,))
        self.center._refresh_sessions()
        values = self.center.sessions_tree.item(self.center.sessions_tree.get_children()[0], "values")
        self.assertEqual(values[0], "Benchmark spot")
        self.assertEqual(values[1], "00:01:00")
        self.assertEqual(values[2], "4")

    def test_reader_measurements_and_reset_are_visible(self):
        for value in (0.4, 0.5, 0.6):
            self.app.performance.record_reader(value, saved=1, recognized=1)
            self.app.performance.record_capture_gap(1.5)
        self.center.refresh(force=True)
        self.assertIn("reader p95", self.center.perf_line.get())
        self.assertIn("3 sample", self.center.perf_line.get())
        self.center.reset_performance()
        self.assertIn("insufficient", self.center.perf_state.get().casefold())

    def test_goal_editors_share_one_preference_owner(self):
        self.center.daily_goal.set("11")
        self.center.weekly_goal.set("77")
        self.center.silver_goal.set("5000")
        self.center.save_goals()
        self.assertEqual(self.app.loot.home.goal.get(), "11")
        self.assertEqual(self.app.loot.grind.silver_goal.get(), "5000")
        self.app.loot.home.goal.set("20")
        self.app.loot.home.save_goal()
        self.assertEqual(self.center.daily_goal.get(), "20")
        self.app.loot.grind.silver_goal.set("9000")
        self.app.loot.grind.apply_silver_goal()
        self.assertEqual(self.center.silver_goal.get(), "9000")
        self.assertEqual(self.app.loot.platform_preferences["grind_silver_goal"], 9000)

    def test_top_item_selection_opens_the_matching_history_row(self):
        self.add("Milk", 4)
        self.center.refresh(force=True)
        self.center.items_tree.selection_set("0")
        self.center.items_tree.event_generate("<<TreeviewSelect>>")
        self.root.update_idletasks()
        self.assertEqual(self.app.loot.tabs.select(), str(self.app.loot.tree.master))
        selection = self.app.loot.tree.selection()
        self.assertTrue(selection)
        self.assertIn("Milk", self.app.loot.tree.item(selection[0], "values")[1])

    def test_history_item_command_selects_the_matching_row(self):
        self.add("Milk", 4)
        self.center.show_history_item("Milk")
        self.root.update_idletasks()
        selection = self.app.loot.tree.selection()
        self.assertTrue(selection)
        self.assertIn("Milk", self.app.loot.tree.item(selection[0], "values")[1])

    def test_recap_copy_contains_aggregated_rows_and_no_paths(self):
        self.add("Milk", 4)
        self.center.copy_recap()
        self.root.update_idletasks()
        text = self.root.clipboard_get()
        self.assertIn("# BDO Vision 3.0", text)
        self.assertIn("Milk", text)
        self.assertIn("no captures, paths or uploads", text)
        self.assertNotIn(str(Path.home()), text)
        self.center.refresh(force=True)
        self.assertIn("copied to the clipboard", self.center.status.get())

    def test_finish_feeds_the_existing_reader_monitor(self):
        self.app.performance.reset()
        self.app.loot.enabled.set(True)
        result = {"normal": {"events": [], "empty": True, "recognized": 0, "debug": "", "cache_hit": False}}
        self.app.loot.finish(result, self.app.loot.generation, 0.25)
        snapshot = self.app.performance.snapshot()
        self.assertEqual(snapshot["samples"], 1)
        self.assertAlmostEqual(snapshot["reader"]["last"], 0.25)
        self.assertEqual(snapshot["saved"], 0)

    def test_report_payload_is_local_and_private(self):
        self.add("Milk", 4)
        report = self.center._report()
        self.assertEqual(report["totals"]["units"], 4)
        self.assertEqual(report["privacy"], "Aggregated accepted loot only; no captures, paths or uploads.")


if __name__ == "__main__":
    unittest.main()
