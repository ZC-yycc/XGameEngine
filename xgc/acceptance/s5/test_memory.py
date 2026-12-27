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
from memory import BUDGET, WDDM, check_affinity, check_batch, check_inputs, check_memory, review


ROOT = HERE / "first-traversal" / "journal"


class ReadFailureTests(unittest.TestCase):
    @staticmethod
    def trajectory(path):
        raw = gzip.decompress((path / "frames.tsv.gz").read_bytes())
        rows = csv.DictReader(io.StringIO(raw.decode()), delimiter="\t")
        return [(int(r["step"]), r["zone"], r["phase"], r["probe_rgba8"]) for r in rows]

    def test_recovered_prefetch_failure_still_invalidates_the_complete_run(self):
        # 对照组只在预取报错后修复第 59 区的一个字节。整段画面与健康组一致，
        # 两次复读也都正常，只有解码原文与进程失败能排除把它计为一次通过。
        root = HERE / "first-traversal/diagnostics/recovered-059"
        injected = root.parent / "first-059"
        log = (root / "failure.log").read_text(encoding="utf8")
        self.assertEqual(log.count("S5 decode_failed model=zone-059.glb worker=xgc-upload"), 1)
        self.assertIn("S5 遍历期间模型解码失败", log)
        self.assertIn("test result: FAILED", log)
        self.assertNotIn("步渲染失败", log)
        self.assertNotIn("S5 first_use_zones=", log)
        trace = self.trajectory(root)
        self.assertEqual(len(trace), 3600)
        control, = root.parent.glob("session-clean-*")
        receipt = json.loads((control / "receipt.json").read_bytes())
        self.assertEqual(receipt["fixture_sha256"], FIXTURE)
        reference, _, _ = verify(HERE / "rounds-release/new-window-r1.summary.json", None)
        check_round(control, receipt, "window", reference)
        self.assertEqual(trace, self.trajectory(control))
        failed = gzip.decompress((injected / "post-failure.glb.gz").read_bytes())
        clean = gzip.decompress((injected / "unbuffered.glb.gz").read_bytes())
        self.assertNotEqual(failed, clean)
        self.assertTrue(gzip.decompress((root / "decode-input.glb.gz").read_bytes()) == failed)
        for name in ("post-failure", "unbuffered"):
            self.assertTrue(gzip.decompress((root / f"{name}.glb.gz").read_bytes()) == clean)

    def test_failed_reads_match_the_logged_crc(self):
        for zone, first, step, saved, changes in [
            (6, 92, 3480, 3480, [(1_762_486, 0x6e, 0x66)]),
            (62, 876, 2696, 2640, [(6_413_748, 0xa9, 0xa1)]),
            (59, 834, 834, 780, [(13_835_700, 0xd8, 0xd0)]),
            (35, 498, 498, 480, [(12_322_293, 0xe3, 0x63), (12_322_301, 0xe7, 0x67)]),
            (124, 1744, 1744, 1740, [(5_150_452, 0xc7, 0xcf)]),
        ]:
            with self.subTest(zone=zone):
                self.check_failure(zone, first, step, saved, changes)

    def check_failure(self, zone, first, step, saved, changes):
        phase = "first" if first == step else "revisit"
        root = HERE / f"first-traversal/diagnostics/{phase}-{zone:03}"
        log = (root / "failure.log").read_text(encoding="utf8")
        self.assertIn(f"第 {step} 步渲染失败", log)
        self.assertIn("test result: FAILED", log)

        # 失败步不一定是检查点，严格比对全部落盘帧，不推断未写出的尾段。
        reference = self.trajectory(load_series(ROOT / "head", "window")[0][0])
        self.assertEqual(self.trajectory(root), reference[:saved])
        self.assertEqual(reference[first][1:3], (str(zone), "first_use"))
        self.assertEqual(reference[step][1:3], (str(zone), "first_use" if first == step else "revisit"))

        # 仅内存轮询组保留整份失败清单，计时组只采集出错模型。
        filename = f"zone-{zone:03}.glb"
        folder, record = load_series(ROOT / "memory", "window")[0]
        files = json.loads(read_payload(folder / "memory.json.gz", record["memory_sha256"]))["inputs"]
        self.assertEqual(fingerprint(files, set()), FIXTURE)
        expected_file, = [f for f in files if f[0] == filename]
        direct = read_payload(root / "unbuffered.glb.gz", expected_file[2])
        cached = gzip.decompress((root / "post-failure.glb.gz").read_bytes())
        if zone == 6:
            failed = json.loads(gzip.decompress((root / "inputs.json.gz").read_bytes()))
            entry, = [f for f in failed if f[0] == filename]
            self.assertEqual(hashlib.sha256(cached).hexdigest(), entry[2])
            self.assertNotEqual(fingerprint(failed, set()), FIXTURE)
            entry[2] = expected_file[2]
            self.assertEqual(fingerprint(failed, set()), FIXTURE)
        elif zone == 35:
            # 显式放入的坏样本是 59，实际先报错的是 35。确认渲染线程报的 CRC
            # 确实来自后台解码器最早拿到的内容，且与进程退出后普通复读逐字节相同。
            self.assertIn("S5 decode_failed model=zone-035.glb worker=xgc-upload", log)
            self.assertTrue(gzip.decompress((root / "decode-input.glb.gz").read_bytes()) == cached)
        elif zone == 124:
            # 采集当时只能留下一份解码原文。第 834 步已成功绘制，第二次
            # 故障的直接证据限于进程退出后的两种读取，不能把前一份归给分区 124。
            self.assertIn("S5 decode_failed model=zone-059.glb worker=xgc-upload", log)
            self.assertEqual(reference[834][1:3], ("59", "first_use"))
            injected = gzip.decompress((root.parent / "first-059/post-failure.glb.gz").read_bytes())
            self.assertTrue(gzip.decompress((root / "decode-059.glb.gz").read_bytes()) == injected)

        # 只复核已知夹具的单个 IDAT。用真实的两份读取结果独立计算报错中的数值。
        start = direct.index(b"IDAT")
        end = start + 4 + int.from_bytes(direct[start-4:start], "big")
        restored = bytearray(cached)
        for offset, actual, reference_byte in changes:
            self.assertLess(start, offset)
            self.assertLess(offset, end)
            self.assertEqual((cached[offset], direct[offset]), (actual, reference_byte))
            self.assertEqual((actual ^ reference_byte).bit_count(), 1)
            restored[offset] = reference_byte
        self.assertTrue(restored == direct, "还有未记入的差异")
        expected = int.from_bytes(direct[end:end+4], "big")
        self.assertEqual(zlib.crc32(direct[start:end]), expected)
        observed = zlib.crc32(cached[start:end])
        self.assertNotEqual(observed, expected)
        crc = f"CRC error: expected {expected:#x} have {observed:#x}"
        self.assertIn(crc, next(line for line in log.splitlines() if f"第 {step} 步渲染失败" in line))
        if zone == 35:
            self.assertIn(crc, next(line for line in log.splitlines() if line.startswith("S5 decode_failed")))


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

    def test_polling_rejects_changed_program_despite_cached_digest(self):
        source = [[*r[:3], key] for r, key in zip(self.row["inputs"], self.row["source_ids"])]
        with tempfile.TemporaryDirectory() as temp:
            work = Path(temp)
            exe = work / "probe"
            exe.write_bytes(b"abc")
            expected = memory.digest(exe)

            def prepare(*_):
                exe.write_bytes(b"abC")
                return work, {}

            with patch.object(memory, "manifest", return_value=source), \
                    patch.object(memory, "prepare", prepare), \
                    patch.dict(self.timed[0][1], exe_sha256=expected), \
                    patch.object(memory, "digest", return_value=expected), \
                    patch("program_image.digest", return_value=expected), \
                    patch.object(memory.subprocess, "run", side_effect=AssertionError("启动了显存采样")), \
                    self.assertRaisesRegex(ValueError, "程序"):
                memory.capture(exe, work / "out", self.timed)
            self.assertTrue((work / "image-check.json").is_file())
            self.assertFalse((work / "memory.json").exists())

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
                    patch("capture_first.manifest", scan), \
                    patch.object(memory, "prepare", return_value=(work, {})), \
                    patch.dict(self.timed[0][1], exe_sha256=memory.digest(Path(__file__))), \
                    patch.object(memory.subprocess, "run", fail), \
                    self.assertRaises(subprocess.CalledProcessError) as error:
                memory.capture(Path(__file__), base / "out", self.timed)
            self.assertEqual(error.exception.returncode, 1)
            self.assertIn("zone-044.glb", error.exception.__notes__[0])
            self.assertEqual(events, ["源", "实窗", "副本"])
            self.assertEqual(json.loads((work / "inputs.json").read_bytes()), damaged)
            self.assertEqual((work / "measure.log").read_bytes(), b"CRC error")
            self.assertFalse(list((base / "out").iterdir()))

    def test_memory_trace_is_bound_to_the_receipt(self):
        path, _ = self.measured[1]
        with self.assertRaises(AssertionError):
            read_payload(path / "memory.json.gz", self.record["memory_sha256"])

    def test_recovered_decode_during_polling_preserves_first_bytes_and_exit(self):
        # 即使进程退出后文件已恢复，实窗轮询也须保留两种复读并让原始错误传到上层。
        original = [[*r[:3], key] for r, key in zip(self.row["inputs"], self.row["source_ids"])]
        with tempfile.TemporaryDirectory() as temp:
            work = Path(temp) / "work"
            assets = work / memory.ASSETS
            assets.mkdir(parents=True)
            name = "zone-059.glb"
            (assets / name).write_bytes(b"ordinary")
            calls = []

            def run(cmd, **kwargs):
                calls.append(cmd[0])
                if cmd[0] == "pwsh":
                    kwargs["stderr"].write(b"S5 decode_failed model=zone-059.glb worker=xgc-upload\n")
                    return subprocess.CompletedProcess(cmd, 101)
                self.assertIn("/J", cmd)
                (cmd[2] / name).write_bytes(b"direct")
                (assets / name).write_bytes(b"changed")
                return subprocess.CompletedProcess(cmd, 1)

            with patch.object(memory, "manifest", return_value=original), \
                    patch.object(memory, "prepare", return_value=(work, {})), \
                    patch.dict(self.timed[0][1], exe_sha256=memory.digest(Path(__file__))), \
                    patch.object(memory.subprocess, "run", run), \
                    self.assertRaises(subprocess.CalledProcessError) as error:
                memory.capture(Path(__file__), Path(temp) / "out", self.timed)
            self.assertEqual(error.exception.returncode, 101)
            self.assertEqual(calls, ["pwsh", "robocopy.exe"])
            inventory, = json.loads((work / "inputs.json").read_bytes())
            self.assertEqual(inventory[2], hashlib.sha256(b"ordinary").hexdigest())
            for directory, value in (("post-failure", b"ordinary"), ("direct", b"direct"),
                                     ("after-direct", b"changed")):
                self.assertEqual(gzip.decompress((work / directory / (name + ".gz")).read_bytes()), value)

    def test_rejects_recovered_error_and_false_gpu_span_even_if_pass_sum_matches(self):
        log = self.row["benchmark_log"]
        for altered in (log + ["S5 decode_failed model=zone-059.glb worker=xgc-upload"],
                        [re.sub(r"p99_ms=[0-9.]+", "p99_ms=999.000", line)
                         if line.startswith("S5 gpu_span ") else line for line in log]):
            with patch.dict(self.row, benchmark_log=altered), self.assertRaises(AssertionError):
                check_memory(self.row, self.record, self.metrics)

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
            WDDM["check_samples"](row, 60_000)


if __name__ == "__main__":
    unittest.main()
