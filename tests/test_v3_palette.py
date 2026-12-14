"""Regression tests for the Vision 3.0 command palette and its ranking core."""

import sys
import time
import tkinter as tk
import unittest
from pathlib import Path
from types import SimpleNamespace

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "desktop"))
from v3_palette import CommandPalette, PreparedSearch, fuzzy_score, search

COLORS = {
    "bg": "#0c0e16",
    "panel": "#151924",
    "panel2": "#202537",
    "line": "#39394f",
    "muted": "#abb3ca",
    "secondary": "#d0d4e4",
    "text": "#f0effa",
    "violet": "#6943ba",
    "violet2": "#54358f",
    "bright": "#cfbeff",
    "warning": "#f6cd8e",
}


class ScoringTests(unittest.TestCase):
    def test_empty_query_is_neutral_and_no_match_is_none(self):
        self.assertEqual(fuzzy_score("", "Start grind"), 0)
        self.assertIsNone(fuzzy_score("zzzz", "Start grind"))

    def test_match_classes_are_ordered(self):
        exact = fuzzy_score("start grind", "Start grind")
        prefix = fuzzy_score("start", "Start grind session")
        boundary = fuzzy_score("grind", "Start grind session")
        substring = fuzzy_score("grind", "Startgrind session")
        subsequence = fuzzy_score("sgs", "Start grind session")
        self.assertIsNotNone(subsequence)
        self.assertGreater(exact, prefix)
        self.assertGreater(prefix, boundary)
        self.assertGreater(boundary, substring)
        self.assertGreater(substring, subsequence)

    def test_case_whitespace_and_determinism(self):
        first = fuzzy_score("  START   GRIND ", " start grind ")
        second = fuzzy_score("  START   GRIND ", " start grind ")
        self.assertEqual(first, second)
        self.assertEqual(first, 10_000)
        self.assertIsNone(fuzzy_score("xyz", ""))


class SearchTests(unittest.TestCase):
    def setUp(self):
        self.commands = [
            {"id": "start", "title": "Start grind", "subtitle": "Track a new session", "section": "Grind", "keywords": ["begin", "run"]},
            {"id": "open-sessions", "title": "Open sessions", "subtitle": "History and saved runs", "section": "History", "keywords": "records"},
            {"id": "close", "title": "Close workspace", "subtitle": "Hide the live window", "section": "Window"},
            {"id": "start", "title": "Duplicate start", "subtitle": "must not appear", "section": "Grind"},
        ]

    def test_ranks_title_before_subtitle_and_honours_limit(self):
        results = search(self.commands, "start", limit=3)
        self.assertEqual(results[0]["id"], "start")
        self.assertLessEqual(len(results), 3)
        self.assertNotIn("Duplicate start", [row["title"] for row in results])

    def test_keywords_and_sections_are_searchable(self):
        self.assertEqual(search(self.commands, "records")[0]["id"], "open-sessions")
        self.assertEqual(search(self.commands, "window")[0]["id"], "close")

    def test_empty_query_is_stable_and_enriched(self):
        first = search(self.commands, "", limit=10)
        second = search(self.commands, "", limit=10)
        self.assertEqual([row["id"] for row in first], [row["id"] for row in second])
        self.assertTrue(all(isinstance(row["_score"], int) for row in first))
        self.assertNotIn("_score", self.commands[0])

    def test_zero_limit_returns_no_results(self):
        self.assertEqual(search(self.commands, "start", limit=0), [])

    def test_multiword_query_does_not_require_a_literal_space(self):
        commands = [{"id": "x", "title": "yx", "section": "Test"}]
        expected = fuzzy_score("x y", "yx")
        self.assertIsNotNone(expected)
        prepared = PreparedSearch(commands)
        for result in (search(commands, "x y"), prepared.search("x y")):
            self.assertEqual(len(result), 1)
            self.assertEqual(result[0]["id"], "x")
            # A title match carries the title weight (3) in command ranking.
            self.assertEqual(result[0]["_score"], expected * 3)

    def test_large_catalog_prepared_search_stays_interactive(self):
        commands = [
            {
                "id": f"item:{index}",
                "title": f"Find item {index}",
                "subtitle": "All accepted history",
                "section": "Recorded item",
                "keywords": f"{index % 80} units",
            }
            for index in range(5000)
        ]
        prepared = PreparedSearch(commands)
        started = time.perf_counter()
        results = prepared.search("no match", 8)
        elapsed = time.perf_counter() - started
        self.assertEqual(results, [])
        # The pre-index path measured about 93 ms here; 250 ms catches a large
        # regression without failing on a slower CI machine.
        self.assertLess(elapsed, 0.25, f"5k-command search took {elapsed:.3f}s")

    def test_reused_prepared_search_matches_one_shot_search(self):
        prepared = PreparedSearch(self.commands)
        for query in ("", "start", "records", "window", "zzzz", "sgs"):
            self.assertEqual(
                [(row["id"], row["_score"]) for row in prepared.search(query, 3)],
                [(row["id"], row["_score"]) for row in search(self.commands, query, 3)],
            )
        self.assertNotIn("_score", self.commands[0])
        self.assertEqual([row["title"] for row in prepared.search("start", 3)].count("Duplicate start"), 0)


class PaletteTests(unittest.TestCase):
    def setUp(self):
        self.root = tk.Tk()
        self.root.withdraw()
        self.app = SimpleNamespace(root=self.root, colors=COLORS)
        self.calls = []
        self.palette = CommandPalette(self.app, self._provider)
        self.palette.bind(self.root)

    def tearDown(self):
        try:
            self.palette.close()
        finally:
            self.root.destroy()

    def _provider(self):
        return [
            {"id": "one", "title": "Open sessions", "subtitle": "History", "section": "History", "action": lambda: self.calls.append("sessions")},
            {"id": "two", "title": "Start grind", "subtitle": "New run", "section": "Grind", "action": lambda: self.calls.append("grind")},
        ]

    def test_open_filters_and_enter_invokes(self):
        self.palette.open()
        self.root.update()
        self.assertIsNotNone(self.palette.window)
        self.assertTrue(self.palette.window.winfo_exists())
        self.palette.entry.insert(0, "grind")
        self.root.update()
        self.assertEqual(len(self.palette.results), 1)
        self.assertEqual(self.palette.results[0]["id"], "two")
        self.palette._invoke_selected()
        self.assertEqual(self.calls, ["grind"])
        self.assertIsNone(self.palette.window)

    def test_ctrl_k_works_from_a_focused_workspace_child(self):
        child = tk.Toplevel(self.root)
        entry = tk.Entry(child)
        entry.pack()
        self.root.deiconify()
        child.deiconify()
        self.root.update()
        entry.focus_force()
        self.root.update()
        entry.event_generate("<Control-k>")
        self.root.update()
        self.assertIsNotNone(self.palette.window)
        self.assertTrue(self.palette.window.winfo_exists())
        self.palette.close()
        child.destroy()

    def test_escape_closes_without_running(self):
        self.palette.open()
        self.root.update()
        self.palette.entry.event_generate("<Escape>")
        self.root.update()
        self.assertIsNone(self.palette.window)
        self.assertEqual(self.calls, [])

    def test_action_error_keeps_palette_open_and_reports(self):
        def fail():
            raise ValueError("synthetic failure")

        self.palette.provider = lambda: [
            {"id": "bad", "title": "Bad action", "section": "Test", "action": fail}
        ]
        self.palette.open()
        self.root.update()
        self.palette._invoke(0)
        self.root.update()
        self.assertIsNotNone(self.palette.window)
        self.assertTrue(self.palette.window.winfo_exists())
        self.assertIn("synthetic failure", self.palette.error.get())
        self.assertIn("ValueError", self.palette.error.get())

    def test_typing_with_no_match_shows_a_placeholder(self):
        self.palette.open()
        self.root.update()
        self.palette.entry.insert(0, "zzzzzz")
        self.root.update()
        self.assertEqual(self.palette.results, [])
        self.assertEqual(self.palette.listbox.get(0), "No matching commands")

    def test_failing_provider_generator_reports_instead_of_raising(self):
        def broken():
            yield {"id": "one", "title": "One", "section": "Test"}
            raise RuntimeError("synthetic provider failure")

        self.palette.provider = broken
        self.palette.open()
        self.root.update()
        self.assertIn("RuntimeError", self.palette.error.get())
        self.assertIn("synthetic provider failure", self.palette.error.get())
        self.assertEqual(self.palette.results, [])

    def test_non_iterable_provider_reports_instead_of_raising(self):
        self.palette.provider = lambda: 7
        self.palette.open()
        self.root.update()
        self.assertIn("TypeError", self.palette.error.get())
        self.assertEqual(self.palette.results, [])


if __name__ == "__main__":
    unittest.main()
