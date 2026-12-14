"""Rolling reader-performance measurements for the Vision 3.0 Command Center.

This module is deliberately observational: it stores timings and counters that
the existing reader already produced. It never captures the screen, runs OCR,
polls a window, starts a thread, or writes a profile.

Percentiles use the **nearest-rank** method: for ``n`` values sorted ascending,
the p-th percentile is the value at ``max(1, ceil(p/100 * n)) - 1``. This is
deterministic for equal inputs and needs no interpolation.
"""
from collections import deque
import math


# Local health guards, not an OCR accuracy claim. The reader can legitimately
# take longer on a cold or unusually busy frame; a breach is a prompt to inspect
# the existing diagnostics, not proof that a read was wrong.
DEFAULT_BUDGETS = {
    'reader_p95_seconds': 4.0,
    'capture_gap_p95_seconds': 15.0,
    'minimum_reader_samples': 5,
}


class RollingStats:
    """A bounded, deterministic window of non-negative finite floats."""

    def __init__(self, capacity=240):
        capacity = int(capacity)
        if capacity < 1:
            raise ValueError('capacity must be at least 1')
        self.capacity = capacity
        self._values = deque(maxlen=capacity)

    def add(self, value):
        """Add a measurement. Return True when it was accepted."""
        try:
            number = float(value)
        except (TypeError, ValueError):
            return False
        if not math.isfinite(number) or number < 0:
            return False
        self._values.append(number)
        return True

    def clear(self):
        self._values.clear()

    def snapshot(self):
        values = sorted(self._values)
        count = len(values)
        if not count:
            return {
                'count': 0,
                'p50': None,
                'p95': None,
                'max': None,
                'mean': None,
                'last': None,
            }

        def percentile(percent):
            rank = max(1, math.ceil(percent / 100.0 * count))
            return values[min(count, rank) - 1]

        return {
            'count': count,
            'p50': percentile(50),
            'p95': percentile(95),
            'max': values[-1],
            'mean': sum(values) / count,
            'last': self._values[-1],
        }


class PerformanceMonitor:
    """Collects the existing reader's measured work without doing any itself."""

    def __init__(self, capacity=240):
        self.capacity = int(capacity)
        if self.capacity < 1:
            raise ValueError('capacity must be at least 1')
        self.reader = RollingStats(self.capacity)
        self.capture_gap = RollingStats(self.capacity)
        self.saved = 0
        self.recognized = 0
        self.uncertain = 0
        self.samples = 0

    def record_reader(self, seconds, *, saved=0, recognized=0, uncertain=0):
        """Record one reader pass and its accepted/skipped counters."""
        accepted = self.reader.add(seconds)
        if accepted:
            self.samples += 1
        self.saved += max(0, int(saved))
        self.recognized += max(0, int(recognized))
        self.uncertain += max(0, int(uncertain))
        return accepted

    def record_capture_gap(self, seconds):
        return self.capture_gap.add(seconds)

    def snapshot(self):
        return {
            'reader': self.reader.snapshot(),
            'capture_gap': self.capture_gap.snapshot(),
            'saved': self.saved,
            'recognized': self.recognized,
            'uncertain': self.uncertain,
            'samples': self.samples,
        }

    def health(self):
        minimum = DEFAULT_BUDGETS['minimum_reader_samples']
        if self.samples < minimum:
            return {
                'status': 'insufficient',
                'reasons': [f'insufficient reader samples: {self.samples}/{minimum}'],
            }

        reasons = []
        reader_p95 = self.reader.snapshot()['p95']
        gap_p95 = self.capture_gap.snapshot()['p95']
        if reader_p95 is not None and reader_p95 > DEFAULT_BUDGETS['reader_p95_seconds']:
            reasons.append(
                f"reader p95 {reader_p95:.2f}s exceeds "
                f"{DEFAULT_BUDGETS['reader_p95_seconds']:.2f}s"
            )
        if gap_p95 is not None and gap_p95 > DEFAULT_BUDGETS['capture_gap_p95_seconds']:
            reasons.append(
                f"capture gap p95 {gap_p95:.2f}s exceeds "
                f"{DEFAULT_BUDGETS['capture_gap_p95_seconds']:.2f}s"
            )
        return {'status': 'watch' if reasons else 'ok', 'reasons': reasons}

    def summary(self):
        reader = self.reader.snapshot()
        gap = self.capture_gap.snapshot()

        def seconds(value):
            return '—' if value is None else f'{value:.2f}s'

        return (
            f"reader p95 {seconds(reader['p95'])} · "
            f"gap p95 {seconds(gap['p95'])} · "
            f"{self.samples} sample{'s' if self.samples != 1 else ''} · "
            f"{self.health()['status']}"
        )

    def reset(self):
        self.reader = RollingStats(self.capacity)
        self.capture_gap = RollingStats(self.capacity)
        self.saved = 0
        self.recognized = 0
        self.uncertain = 0
        self.samples = 0
