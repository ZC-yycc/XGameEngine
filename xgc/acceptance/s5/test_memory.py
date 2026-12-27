"""故意混用真实收据、截短轮询或改写峰值，不能靠其余四轮拉低结果。"""

import json
import re
import unittest
from unittest.mock import patch

from first import HERE, check_round, load_series, read_payload
from verify import verify
from memory import BUDGET, SHARED, check_memory, check_samples, review


ROOT = HERE / "first-traversal" / "journal"


class MemoryTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.timed = load_series(ROOT / "head", "window")
        cls.measured = load_series(ROOT / "memory", "window")
        reference, _, _ = verify(HERE / "rounds-release/new-window-r1.summary.json", None)
        cls.reference = reference
        cls.metrics = check_round(*cls.measured[0], "window", reference, copy=SHARED)

    def setUp(self):
        path, self.record = self.measured[0]
        self.row = json.loads(read_payload(path / "memory.json.gz", self.record["memory_sha256"]))

    def test_memory_trace_is_bound_to_the_receipt(self):
        path, _ = self.measured[1]
        with self.assertRaises(AssertionError):
            read_payload(path / "memory.json.gz", self.record["memory_sha256"])

    def test_budget_is_inclusive_without_averaging(self):
        self.row["peak_working_set_bytes"] = BUDGET - self.row["peak_sampled_bytes"]
        self.assertEqual(check_memory(self.row, self.record, self.metrics), BUDGET)
        self.row["peak_working_set_bytes"] += 1
        with self.assertRaisesRegex(ValueError, "超出"):
            check_memory(self.row, self.record, self.metrics)

    def test_shared_input_cannot_count_as_an_independent_first_traversal(self):
        with self.assertRaises(AssertionError):
            check_round(*self.measured[0], "window", self.reference)
        with self.assertRaises(AssertionError):
            check_round(*self.timed[0], "window", self.reference, copy=SHARED)

    def test_cannot_substitute_timing_or_another_process(self):
        with self.assertRaises(AssertionError):
            review(self.timed, ROOT / "head")
        with self.assertRaises(AssertionError):
            review(load_series(ROOT / "base", "window"), ROOT / "memory")
        with self.assertRaises(AssertionError):
            check_memory(self.row, self.measured[1][1], self.metrics)
        with patch.dict(self.row, pid=self.row["pid"] + 1), self.assertRaises(AssertionError):
            check_memory(self.row, self.record, self.metrics)
        other = self.measured[1][1]
        for key in ("profile", "final"):
            with self.subTest(key=key), patch.dict(self.record, {key: other[key]}):
                with self.assertRaises(AssertionError):
                    check_memory(self.row, self.record, self.metrics)

    def test_gpu_log_must_match_its_own_table(self):
        self.row["benchmark_log"] = [
            re.sub(r"p99_ms=[0-9.]+", "p99_ms=999.000", line)
            if line.startswith("S5 gpu_pass_sum ") else line
            for line in self.row["benchmark_log"]]
        with self.assertRaisesRegex(AssertionError, "p99_ms"):
            check_memory(self.row, self.record, self.metrics)

    def test_invalid_peak_or_counter(self):
        for key, value in (("peak_working_set_bytes", 1), ("peak_sampled_bytes", 1),
                           ("budget_bytes", BUDGET + 1), ("counter", "Shared Usage")):
            with self.subTest(key=key), patch.dict(self.row, {key: value}):
                with self.assertRaisesRegex(ValueError, "内存记录无效"):
                    check_memory(self.row, self.record, self.metrics)

    def test_counters_must_replay_from_poll_times(self):
        for key, value in (("poll_ms", self.row["poll_ms"][:-1]),
                           ("nonzero_polls", self.row["nonzero_polls"] - 1),
                           ("max_poll_gap_ms", self.row["max_poll_gap_ms"] + 1)):
            with self.subTest(key=key), patch.dict(self.row, {key: value}):
                with self.assertRaises(AssertionError):
                    check_memory(self.row, self.record, self.metrics)

    def test_two_short_intervals_cannot_cover_traversal(self):
        times = list(range(0, 61_000, 20))
        row = dict(poll_ms=times, polls=len(times), duration_ms=61_000, max_poll_gap_ms=20,
                   nonzero_polls=len(times) - 1, changes=[
                       dict(elapsed_ms=0, dedicated_bytes=300),
                       dict(elapsed_ms=30_000, dedicated_bytes=0),
                       dict(elapsed_ms=30_020, dedicated_bytes=300)])
        with self.assertRaises(AssertionError):
            check_samples(row, 60_000)


if __name__ == "__main__":
    unittest.main()
