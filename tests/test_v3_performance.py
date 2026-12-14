import json
import sys
import time
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'desktop'))
from v3_performance import PerformanceMonitor, RollingStats


class RollingStatsTests(unittest.TestCase):
    def test_empty_and_single_values(self):
        stats = RollingStats()
        self.assertEqual(
            stats.snapshot(),
            {'count': 0, 'p50': None, 'p95': None, 'max': None, 'mean': None, 'last': None},
        )
        self.assertTrue(stats.add(5))
        self.assertEqual(
            stats.snapshot(),
            {'count': 1, 'p50': 5.0, 'p95': 5.0, 'max': 5.0, 'mean': 5.0, 'last': 5.0},
        )

    def test_nearest_rank_percentiles_are_deterministic(self):
        stats = RollingStats()
        for value in (1, 2, 3, 4, 5):
            stats.add(value)
        snapshot = stats.snapshot()
        self.assertEqual(snapshot['p50'], 3.0)
        self.assertEqual(snapshot['p95'], 5.0)
        self.assertEqual(snapshot['max'], 5.0)
        self.assertEqual(snapshot['mean'], 3.0)
        self.assertEqual(snapshot['last'], 5.0)

        two = RollingStats()
        two.add(1)
        two.add(2)
        self.assertEqual(two.snapshot()['p50'], 1.0)
        self.assertEqual(two.snapshot()['p95'], 2.0)

        repeated = RollingStats()
        for value in (7, 7, 7, 7):
            repeated.add(value)
        self.assertEqual(repeated.snapshot()['p50'], 7.0)
        self.assertEqual(repeated.snapshot()['p95'], 7.0)

    def test_invalid_values_are_ignored(self):
        stats = RollingStats()
        self.assertFalse(stats.add(-1))
        self.assertFalse(stats.add(float('nan')))
        self.assertFalse(stats.add(float('inf')))
        self.assertFalse(stats.add(float('-inf')))
        self.assertFalse(stats.add('not a number'))
        self.assertEqual(stats.snapshot()['count'], 0)
        self.assertTrue(stats.add(2.5))
        self.assertEqual(stats.snapshot()['last'], 2.5)
        self.assertEqual(stats.snapshot()['count'], 1)

    def test_window_is_bounded_and_mean_tracks_window(self):
        stats = RollingStats(capacity=3)
        for value in range(1, 6):
            stats.add(value)
        snapshot = stats.snapshot()
        self.assertEqual(snapshot['count'], 3)
        self.assertEqual(snapshot['last'], 5.0)
        self.assertEqual(snapshot['max'], 5.0)
        self.assertEqual(snapshot['mean'], 4.0)
        self.assertEqual(snapshot['p50'], 4.0)
        self.assertEqual(snapshot['p95'], 5.0)
        with self.assertRaises(ValueError):
            RollingStats(capacity=0)


class PerformanceMonitorTests(unittest.TestCase):
    def test_counters_accumulate_and_snapshot_is_json_safe(self):
        monitor = PerformanceMonitor(capacity=10)
        monitor.record_reader(1.0, saved=2, recognized=3, uncertain=1)
        monitor.record_reader(2.0, saved=1, recognized=4, uncertain=2)
        monitor.record_capture_gap(3.5)
        snapshot = monitor.snapshot()
        self.assertEqual(snapshot['saved'], 3)
        self.assertEqual(snapshot['recognized'], 7)
        self.assertEqual(snapshot['uncertain'], 3)
        self.assertEqual(snapshot['samples'], 2)
        self.assertEqual(snapshot['reader']['p95'], 2.0)
        self.assertEqual(snapshot['capture_gap']['p95'], 3.5)
        self.assertEqual(json.loads(json.dumps(snapshot)), snapshot)

    def test_health_needs_five_samples_then_watches_budgets(self):
        monitor = PerformanceMonitor()
        for _ in range(4):
            monitor.record_reader(1.0)
        self.assertEqual(monitor.health()['status'], 'insufficient')
        self.assertIn('4/5', monitor.health()['reasons'][0])

        monitor.record_reader(1.0)
        self.assertEqual(monitor.health(), {'status': 'ok', 'reasons': []})

        monitor.record_reader(5.0)
        health = monitor.health()
        self.assertEqual(health['status'], 'watch')
        self.assertTrue(any('reader p95' in reason for reason in health['reasons']))

        fresh = PerformanceMonitor()
        for _ in range(5):
            fresh.record_reader(1.0)
        fresh.record_capture_gap(20.0)
        health = fresh.health()
        self.assertEqual(health['status'], 'watch')
        self.assertTrue(any('capture gap p95' in reason for reason in health['reasons']))

    def test_invalid_reader_time_does_not_advance_sample_count(self):
        monitor = PerformanceMonitor()
        for _ in range(5):
            self.assertFalse(monitor.record_reader(float('nan')))
        self.assertEqual(monitor.snapshot()['samples'], 0)
        self.assertEqual(monitor.health()['status'], 'insufficient')
        self.assertEqual(monitor.snapshot()['reader']['count'], 0)

    def test_reset_clears_measurements_and_counters(self):
        monitor = PerformanceMonitor(capacity=3)
        monitor.record_reader(2.0, saved=3, recognized=4, uncertain=1)
        monitor.record_capture_gap(7.0)
        monitor.reset()
        self.assertEqual(monitor.capacity, 3)
        snapshot = monitor.snapshot()
        self.assertEqual(snapshot['samples'], 0)
        self.assertEqual(snapshot['saved'], 0)
        self.assertEqual(snapshot['recognized'], 0)
        self.assertEqual(snapshot['uncertain'], 0)
        self.assertEqual(snapshot['reader']['count'], 0)
        self.assertEqual(snapshot['capture_gap']['count'], 0)
        self.assertEqual(monitor.health()['status'], 'insufficient')

    def test_summary_uses_measured_values(self):
        monitor = PerformanceMonitor()
        monitor.record_reader(1.25)
        monitor.record_capture_gap(2.5)
        line = monitor.summary()
        self.assertIn('reader p95 1.25s', line)
        self.assertIn('gap p95 2.50s', line)
        self.assertIn('1 sample', line)
        self.assertIn('insufficient', line)

    def test_one_hundred_thousand_readings_stay_bounded_and_fast(self):
        monitor = PerformanceMonitor(capacity=240)
        started = time.perf_counter()
        for index in range(100_000):
            monitor.record_reader(0.001 + (index % 7) * 0.0001)
        elapsed = time.perf_counter() - started
        self.assertLess(elapsed, 1.0, f'100k readings took {elapsed:.3f}s')
        snapshot = monitor.snapshot()
        self.assertEqual(snapshot['samples'], 100_000)
        self.assertEqual(snapshot['reader']['count'], 240)


if __name__ == '__main__':
    unittest.main()
