"""故意混用真实收据、截短轮询或改写峰值，不能靠其余四轮拉低结果。"""

import copy
import csv
import gzip
import hashlib
import io
import json
import re
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch
import zlib

import memory
from capture_first import fingerprint
from first import FIXTURE, HERE, check_round, load_series, read_payload
from verify import verify
from memory import BUDGET, check_affinity, check_batch, check_inputs, check_memory, check_samples, review


ROOT = HERE / "first-traversal" / "journal"


class ReadFailureTests(unittest.TestCase):
    def test_failed_revisit_matches_the_first_reread_only(self):
        root = HERE / "first-traversal/diagnostics/revisit-006"
        log = (root / "failure.log").read_text(encoding="utf8")
        self.assertIn("第 3480 步渲染失败", log)
        self.assertIn("test result: FAILED", log)

        # 先核对全部已落盘的画面。首次进入和遍历中途都成功，出错步在折返途中。
        def trajectory(path):
            raw = gzip.decompress((path / "frames.tsv.gz").read_bytes())
            rows = csv.DictReader(io.StringIO(raw.decode()), delimiter="\t")
            return [(int(r["step"]), r["zone"], r["phase"], r["probe_rgba8"]) for r in rows]

        reference = trajectory(load_series(ROOT / "head", "window")[0][0])
        self.assertEqual(trajectory(root), reference[:3480])
        self.assertEqual(reference[92][1:3], ("6", "first_use"))
        self.assertEqual(reference[3480][1:3], ("6", "revisit"))

        files = json.loads(gzip.decompress((root / "inputs.json.gz").read_bytes()))
        entry, = [f for f in files if f[0] == "zone-006.glb"]
        cached = read_payload(root / "post-failure.glb.gz", entry[2])
        self.assertNotEqual(fingerprint(files, set()), FIXTURE)
        direct = gzip.decompress((root / "unbuffered.glb.gz").read_bytes())
        entry[2] = hashlib.sha256(direct).hexdigest()
        self.assertEqual(fingerprint(files, set()), FIXTURE)
        offset = 1_762_486
        self.assertEqual((cached[offset], direct[offset]), (0x6e, 0x66))
        self.assertTrue(cached[:offset] == direct[:offset] and cached[offset+1:] == direct[offset+1:])

        # 只复核已知夹具的单个 IDAT。用真实的两份读取结果独立计算报错中的数值。
        start = direct.index(b"IDAT")
        end = start + 4 + int.from_bytes(direct[start-4:start], "big")
        self.assertLess(start, offset)
        self.assertLess(offset, end)
        expected = int.from_bytes(direct[end:end+4], "big")
        self.assertEqual(zlib.crc32(direct[start:end]), expected)
        observed = zlib.crc32(cached[start:end])
        self.assertNotEqual(observed, expected)
        self.assertIn(f"CRC error: expected {expected:#x} have {observed:#x}", log)


class MemoryTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.timed = load_series(ROOT / "head", "window")
        cls.measured = load_series(ROOT / "memory", "window")
        reference, _, _ = verify(HERE / "rounds-release/new-window-r1.summary.json", None)
        cls.reference = reference
        cls.metrics = check_round(*cls.measured[0], "window", reference, polled=True)

    def setUp(self):
        path, self.record = self.measured[0]
        self.row = json.loads(read_payload(path / "memory.json.gz", self.record["memory_sha256"]))

    def test_memory_review_requires_independent_copies(self):
        path, record = self.measured[0]
        with patch.dict(record, copy="verified shared fixture"), self.assertRaises(AssertionError):
            check_round(path, record, "window", self.reference, polled=True)

    def test_cannot_reuse_one_group_as_its_control(self):
        with self.assertRaises(AssertionError):
            review(self.timed, ROOT / "memory", ROOT / "memory")

    def test_memory_cannot_mix_cpu_masks(self):
        mask = self.row["affinity"]
        check_affinity([mask] * 5)
        for changed in ([mask] * 4 + [mask ^ 3], [0] * 5, [True] * 5):
            with self.assertRaises(AssertionError):
                check_affinity(changed)

    def test_memory_cannot_mix_or_repeat_attempts(self):
        records = [r for _, r in self.measured]
        check_batch(records)
        for value in (records[1]["session"], "session-memory-" + "0" * 32 + "-1"):
            with patch.dict(records[0], session=value), self.assertRaises(AssertionError):
                check_batch(records)
        with patch.dict(records[0], run=records[-1]["run"]), self.assertRaises(AssertionError):
            check_batch(records)

    def test_missing_changed_or_shared_file_is_rejected(self):
        source = self.row["source_ids"]
        seen = set()
        check_inputs(self.row, source, seen)
        for change in ("missing", "wrong_digest", "wrong_size", "source", "sibling",
                       "prior_round", "different_source", "empty_identity"):
            row = copy.deepcopy(self.row)
            files = row["inputs"]
            if change == "missing":
                files.pop()
            elif change == "wrong_digest":
                files[11][2] = "0" * 64
            elif change == "wrong_size":
                files[11][1] += 1
            elif change == "source":
                files[11][3] = source[11]
            elif change == "sibling":
                files[11][3] = files[10][3]
            elif change == "different_source":
                row["source_ids"].reverse()
            elif change == "empty_identity":
                files[11][3] = "1:0"
            with self.subTest(change=change), self.assertRaises((AssertionError, ValueError)):
                check_inputs(row, source, seen.copy() if change == "prior_round" else set())

    def test_polling_process_cannot_be_used_for_timing(self):
        path, record = self.measured[0]
        with self.assertRaises(AssertionError):
            check_round(path, record, "window", self.reference)

    def test_failed_decode_keeps_first_post_run_read_without_retry(self):
        source = [[*item[:3], key] for item, key in zip(self.row["inputs"], self.row["source_ids"])]
        damaged = self.row["inputs"]
        damaged[46][2] = "0" * 64
        events = []
        with tempfile.TemporaryDirectory() as temp:
            base = Path(temp)
            work = base / "trial"
            work.mkdir()

            def scan(path):
                if path == work / memory.ASSETS:
                    events.append("副本")
                    return damaged
                events.append("源")
                return source

            def fail(command, **kwargs):
                events.append("实窗")
                kwargs["stderr"].write(b"CRC error")
                return subprocess.CompletedProcess(command, 1)

            with patch.object(memory, "manifest", scan), \
                    patch.object(memory, "prepare", return_value=(work, {})), \
                    patch.object(memory, "digest", return_value=self.record["exe_sha256"]), \
                    patch.object(memory.subprocess, "run", fail), \
                    self.assertRaisesRegex(ValueError, "zone-044.glb"):
                memory.capture(Path(__file__), base / "out", self.timed)
            self.assertEqual(events, ["源", "实窗", "副本"])
            self.assertEqual(json.loads((work / "inputs.json").read_bytes()), damaged)
            self.assertEqual((work / "measure.log").read_bytes(), b"CRC error")
            self.assertFalse(list((base / "out").iterdir()))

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

    def test_unpolled_timing_cannot_replace_memory(self):
        with self.assertRaises(AssertionError):
            check_round(*self.timed[0], "window", self.reference, polled=True)

    def test_cannot_substitute_timing_or_another_process(self):
        with self.assertRaises(AssertionError):
            review(self.timed, ROOT / "head")
        with self.assertRaises(AssertionError):
            review(load_series(ROOT / "base", "window"), ROOT / "memory")
        with self.assertRaises(AssertionError):
            check_memory(self.row, self.measured[1][1], self.metrics)
        with patch.dict(self.row, pid=self.row["pid"] + 1), self.assertRaises(AssertionError):
            check_memory(self.row, self.record, self.metrics)
        other = dict(self.measured[1][1], profile="S5 profile=smoke")
        for key in ("session", "profile", "final"):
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
