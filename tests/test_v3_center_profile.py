"""Smoke check for the reproducible Tk Command Center profile."""

import json
import subprocess
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


class CommandCenterProfileTests(unittest.TestCase):
    def test_profile_maps_the_page_and_reports_both_sessions(self):
        result = subprocess.run(
            [
                sys.executable,
                str(ROOT / "scripts" / "profile_v3_center.py"),
                "--rows",
                "1200",
                "--items",
                "40",
                "--session-rows",
                "120",
                "--cycles",
                "1",
            ],
            cwd=ROOT,
            capture_output=True,
            text=True,
            encoding="utf-8",
            timeout=90,
        )
        self.assertEqual(result.returncode, 0, result.stderr[-4000:])
        payload = json.JSONDecoder().raw_decode(result.stdout)[0]
        self.assertTrue(payload["window_mapped"])
        self.assertGreaterEqual(payload["canvas"]["width"], 600)
        self.assertGreaterEqual(payload["canvas"]["height"], 100)
        self.assertEqual(payload["rows"], 1200)
        self.assertEqual(payload["realistic"]["session_members"], 122)
        self.assertGreater(
            payload["stress"]["session_members"],
            payload["realistic"]["session_members"],
        )
        for section in ("realistic", "stress"):
            for stage in (
                "overview",
                "recent_sessions_query",
                "recent_sessions",
                "trend_chart",
                "hourly_chart",
                "top_items_tree",
                "full_refresh_with_stage_flush",
            ):
                self.assertIn(stage, payload[section]["stage_medians_ms"])
            self.assertGreater(payload[section]["cold_plain_ms"][0], 0)
            self.assertGreater(payload[section]["warm_plain_ms"][0], 0)


if __name__ == "__main__":
    unittest.main()
