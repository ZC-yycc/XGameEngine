"""缺帧、错序或同一帧重复通道均不可充当实窗收据。"""

import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import capture_first
from first import FIXTURE, GPU, HERE, check_pairs, check_round, check_series, load_series
from verify import verify


EVIDENCE = HERE / "first-traversal"


class CaptureTests(unittest.TestCase):
    def setUp(self):
        self.gpu = []
        self.present = []
        for i in range(3600):
            scene = "instanced" if i % 2 else "clear-scene"
            for j, label in enumerate([scene, "tone-map", "s5-window"]):
                self.gpu.append({"step": str(i), "pass": f"xgc-{label}-pass",
                                 "begin_ns": str(10 * j), "end_ns": str(10 * j + 5)})
            self.present.append(dict(step=str(i), start_ns=str(20 * i),
                                     end_ns=str(20 * i + 18), present_ns="5",
                                     acquire_ns="4", compose_submit_ns="3"))

    def verify(self):
        return GPU(self.gpu, self.present)

    def test_valid_window(self):
        self.assertEqual(self.verify()["present_frames"], 3600)

    def test_slowest_gap_is_split_at_frame_start(self):
        # 第 119 步结束后 2 ns 才开始下一帧，再额外插入 1 s，两部分相加应保留整段停顿。
        for row in self.present[120:]:
            for key in ("start_ns", "end_ns"):
                row[key] = str(int(row[key]) + 1_000_000_000)
        report = self.verify()
        self.assertEqual(report["present_gap_max_step"], 120)
        self.assertEqual(report["present_gap_max_ms"], 1000.000020)
        self.assertEqual(report["gap_before_start_ms"], 1000.000002)
        self.assertEqual(report["gap_start_to_end_ms"], 0.000018)

    def test_missing_composition_replaced_by_another_tone_map(self):
        self.gpu[2]["pass"] = self.gpu[1]["pass"]
        with self.assertRaises((AssertionError, ValueError)):
            self.verify()

    def test_duplicate_present(self):
        self.present[1]["step"] = "0"
        with self.assertRaises((AssertionError, ValueError)):
            self.verify()

    def test_negative_duration(self):
        self.present[10]["present_ns"] = "-1"
        with self.assertRaises((AssertionError, ValueError)):
            self.verify()

    def test_clear_and_draw_pass_swapped(self):
        self.gpu[0]["pass"], self.gpu[3]["pass"] = self.gpu[3]["pass"], self.gpu[0]["pass"]
        with self.assertRaises(AssertionError):
            GPU(self.gpu, self.present, [dict(draws=i % 2) for i in range(3600)])

    def test_submit_must_fit_in_its_own_present_interval(self):
        # 将一个长提交错配到短帧时，两张表分别看，帧号和耗时仍合法。
        frames = [dict(draws=i % 2, step_to_submit_ns=4, step_to_readback_ns=18)
                  for i in range(3600)]
        frames[8]["step_to_submit_ns"] = 15
        with self.assertRaises(AssertionError):
            GPU(self.gpu, self.present, frames)

    def test_reused_directory_never_reaches_copy(self):
        with tempfile.TemporaryDirectory() as root, patch.object(capture_first, "ROOT", Path(root)):
            (Path(root) / "existing").mkdir()
            with patch.object(capture_first.subprocess, "run") as run:
                with self.assertRaises(FileExistsError):
                    capture_first.capture("streaming.exe", True, "existing")
                run.assert_not_called()


def load(folder):
    return json.loads((folder / "receipt.json").read_text(encoding="utf8"))


class EvidenceTests(unittest.TestCase):
    def test_missing_repeated_or_mixed_capture(self):
        records = [load(folder) for folder in (EVIDENCE / "window").iterdir() if folder.is_dir()]
        check_series(records, "window")
        golden = json.loads(
            (HERE / "rounds-release/new-window-r1.summary.json").read_text(encoding="utf8"))
        self.assertEqual(records[0]["exe_sha256"], golden["sha256"]["exe"])
        self.assertEqual(records[0]["fixture_sha256"],
                         FIXTURE)
        with self.assertRaises(AssertionError):
            check_series(records[:-1], "window")
        for key in ("session", "run", "exe_sha256", "fixture_sha256", "profile"):
            new_value = records[1][key] if key in ("session", "run") else "changed"
            with self.subTest(key=key), patch.dict(records[0], {key: new_value}):
                with self.assertRaises((AssertionError, ValueError)):
                    check_series(records, "window")
        for table in ("frames", "gpu", "present"):
            with self.subTest(table=table), patch.dict(records[0]["sha256"],
                                                       {table: records[1]["sha256"][table]}):
                with self.assertRaises(AssertionError):
                    check_series(records, "window")

    def test_shared_wrong_fixture_cannot_stand_in_for_the_reference(self):
        records = [load(folder) for folder in (EVIDENCE / "window").iterdir() if folder.is_dir()]
        for record in records:
            record["fixture_sha256"] = "0" * 64
        with self.assertRaises(AssertionError):
            check_series(records, "window")

    def test_pairing_detects_shared_artifacts_and_out_of_order_runs(self):
        root = EVIDENCE / "read-ahead" / "nvme"
        base, head = [[load(folder) for folder in sorted((root / side).glob("session-*"))]
                      for side in ("base", "head")]
        check_pairs(base, head, "headless")
        for changed in ({"session": base[0]["session"]}, {"profile": "other"},
                        {"exe_sha256": base[0]["exe_sha256"]}, {"sha256": base[0]["sha256"]},
                        {"run": "2gib-1-1"}, {"run": base[0]["run"]}):
            with self.subTest(field=next(iter(changed))), patch.dict(head[0], changed):
                with self.assertRaises(AssertionError):
                    check_pairs(base, head, "headless")

    def test_long_window_gap_precedes_the_next_submission(self):
        root = EVIDENCE / "read-ahead"
        records = load_series(root / "window", "window")
        stage = load(next((root / "hdd" / "head").glob("session-*")))
        for _, record in records:
            self.assertEqual(record["exe_sha256"], stage["exe_sha256"])
        folder, record = records[1]
        reference, _, _ = verify(HERE / "rounds-release/new-window-r1.summary.json", None)
        metrics = check_round(folder, record, "window", reference)
        self.assertTrue(metrics["passed"])
        self.assertEqual(metrics["present_gap_max_step"], 120)
        self.assertEqual(metrics["present_gap_max_ms"], 1142.2921)
        self.assertEqual(metrics["gap_before_start_ms"], 1141.6959)
        self.assertEqual(metrics["gap_start_to_end_ms"], 0.5962)

    def test_disk_bound_runs_still_fail_the_same_budget(self):
        # 两块盘必须使用同一对程序。机械盘十轮都应报告 CPU 超时，
        # 不能因为逐帧语义和 GPU 时间吻合就让负样本通过。
        root = EVIDENCE / "read-ahead"
        reference, _, _ = verify(HERE / "rounds-release/new-headless-r1.summary.json", None)
        groups = []
        for side in ("base", "head"):
            runs = load_series(root / "hdd" / side, "headless")
            groups.append([record for _, record in runs])
            ssd = load(next((root / "nvme" / side).glob("session-*")))
            for folder, record in runs:
                self.assertEqual(record["exe_sha256"], ssd["exe_sha256"])
                self.assertEqual(record["drive"], "hdd")
                self.assertEqual(ssd["drive"], "nvme")
                metrics = check_round(folder, record, "headless", reference)
                self.assertFalse(metrics["passed"])
                self.assertGreater(metrics["p99_ms"], 4)
                self.assertGreater(metrics["first_use_above_4ms"], 36)
        check_pairs(*groups, "headless")

    def test_diagnostic_samples_are_not_in_the_five(self):
        runs = EVIDENCE / "diagnostics"
        for name, mode in (("probe-headless", "headless"), ("window-2", "window")):
            folder = runs / f"session-cold-1226-{name}"
            record = load(folder)
            reference, _, binary = verify(HERE / "rounds-release" / f"new-{mode}-r1.summary.json", None)
            self.assertEqual(record["exe_sha256"], binary)
            window = load(next((EVIDENCE / "window").glob("session-*")))
            self.assertEqual(record["fixture_sha256"], window["fixture_sha256"])
            metrics = check_round(folder, record, mode, reference)
            if mode == "headless":
                self.assertFalse(metrics["passed"])
                self.assertEqual(metrics["above_4ms"], 130)
                self.assertEqual(metrics["first_use_above_4ms"], 128)
                self.assertEqual(metrics["worst_step"], 8)
            else:
                self.assertEqual(metrics["present_frames"], 3600)
            with patch.dict(record["sha256"], frames="0" * 64):
                with self.assertRaises(AssertionError):
                    check_round(folder, record, mode, reference)


if __name__ == "__main__":
    unittest.main()
