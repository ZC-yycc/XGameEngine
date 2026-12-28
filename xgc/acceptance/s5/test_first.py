"""缺帧、错序或同一帧重复通道均不可充当实窗收据。"""

from contextlib import redirect_stdout
import csv
import gzip
import io
import json
import subprocess
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import zipfile

import capture_first
from first import FIXTURE, GPU, HERE, check_pairs, check_round, check_series, load_series, verify_series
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
        self.assertEqual(report["batch_before_start_max_step"], 120)
        self.assertEqual(report["batch_before_start_max_ms"], 1000.000002)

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

    def test_checkpoints_cannot_outlive_the_next_start(self):
        # 本帧的回读、时间戳回收、投递都要在下一帧前完成。后台写盘可跨帧。
        frames = [dict(draws=i % 2, zone="0" if i % 2 else "", phase="revisit" if i % 2 else "outside",
                       step_to_submit_ns=4, step_to_readback_ns=18,
                       render_to_submit_ns=3, prefetch_wait_ns=2*(i % 2)) for i in range(3600)]
        for step, row in enumerate(self.present):
            row.update(readback_end_ns=step*20+18, checkpoint_end_ns=step*20+19,
                       gpu_finish_ns=int(step % 120 == 119), gpu_begin_ns=int(step % 120 == 0),
                       writer_ns=900 if (step+1) % 60 == 0 or step in (0, 1) else 0)
        report = GPU(self.gpu, self.present, frames)
        self.assertEqual(report["writer_max_ms"], 0.0009)
        self.assertEqual(report["checkpoint_max_ms"], 0.000001)
        # 回读结束比呈现晚 1 ns 时，步进到回读的 16 ns 不可能全部花在呈现前。
        with patch.dict(self.present[118], readback_end_ns=2379), \
                patch.dict(frames[118], step_to_readback_ns=16):
            with self.assertRaises(AssertionError):
                GPU(self.gpu, self.present, frames)
        for row, key, value in [
            (self.present[119], "checkpoint_end_ns", 2401),
            (self.present[119], "readback_end_ns", 2397),
            (self.present[119], "gpu_finish_ns", 2),
            (self.present[120], "gpu_begin_ns", 2),
            (self.present[119], "writer_ns", 0),
            (self.present[118], "writer_ns", 900),
            (frames[119], "prefetch_wait_ns", 4),
        ]:
            with self.subTest(field=key), patch.dict(row, {key: value}):
                with self.assertRaises(AssertionError):
                    GPU(self.gpu, self.present, frames)

    def test_wait_stages_cannot_exceed_or_hide_the_blocked_interval(self):
        frames = [dict(draws=i % 2, render_to_submit_ns=20, prefetch_wait_ns=10*(i % 2),
                       prefetch_queue_ns=i % 2, prefetch_read_ns=4*(i % 2),
                       prefetch_decode_ns=2*(i % 2), prefetch_upload_ns=2*(i % 2),
                       prefetch_other_ns=i % 2) for i in range(3600)]
        gpu = [row for row in self.gpu if row["pass"] != "xgc-s5-window-pass"]
        result = GPU(gpu, None, frames)
        self.assertEqual(result["wait_totals_ns"]["prefetch_read_ns"], 7200)
        self.assertEqual(result["longest_wait"]["step"], 1)
        for fields in ({"prefetch_read_ns": 5}, {"prefetch_queue_ns": 0},
                       {"prefetch_decode_ns": -1, "prefetch_upload_ns": 5}):
            with self.subTest(fields=fields), patch.dict(frames[1], fields):
                with self.assertRaises(AssertionError):
                    GPU(gpu, None, frames)
        del frames[0]["prefetch_other_ns"]
        with self.assertRaises(AssertionError):
            GPU(gpu, None, frames)

    def test_submit_must_fit_in_its_own_present_interval(self):
        # 将一个长提交错配到短帧时，两张表分别看，帧号和耗时仍合法。
        frames = [dict(draws=i % 2, step_to_submit_ns=4, step_to_readback_ns=18)
                  for i in range(3600)]
        frames[8]["step_to_submit_ns"] = 15
        with self.assertRaises(AssertionError):
            GPU(self.gpu, self.present, frames)

    def test_failed_capture_preserves_cached_read_before_direct_copy_and_stops(self):
        with tempfile.TemporaryDirectory() as temp:
            work = Path(temp)
            source = work / capture_first.ASSETS
            source.mkdir()
            file = source / "zone-062.glb"
            file.write_bytes(b"first")
            calls = []

            def run(argv, **kwargs):
                calls.append(argv[0])
                if argv[0] == Path(__file__):
                    kwargs["stdout"].write((
                        "S5 decode_failed model=zone-062.glb worker=xgc-upload error=PNG 解码失败：CRC error\n"
                        "第 2696 步渲染失败：PNG 解码失败：CRC error: expected 0x1 have 0x2"
                    ).encode())
                    raise subprocess.CalledProcessError(101, argv)
                self.assertEqual(argv[0], "robocopy.exe")
                self.assertEqual(argv[1], source)
                self.assertEqual(argv[3], file.name)
                self.assertIn("/J", argv)
                self.assertEqual(gzip.decompress((work / "post-failure" / f"{file.name}.gz").read_bytes()), b"first")
                file.write_bytes(b"after")
                (argv[2] / file.name).write_bytes(b"direct")
                return subprocess.CompletedProcess(argv, 1)

            with patch.object(capture_first, "prepare", return_value=(work, {})), \
                    patch.object(capture_first.subprocess, "run", run), \
                    self.assertRaises(subprocess.CalledProcessError) as failed:
                capture_first.capture(Path(__file__), True, "unused", capture_first.digest(Path(__file__)))
            self.assertEqual(failed.exception.returncode, 101)
            self.assertEqual(calls, [Path(__file__), "robocopy.exe"])
            self.assertEqual(gzip.decompress((work / "direct" / f"{file.name}.gz").read_bytes()), b"direct")
            self.assertFalse((work / "receipt.json").exists())

    def test_failed_prefetch_is_preserved_even_if_visible_read_recovers(self):
        with tempfile.TemporaryDirectory() as temp:
            work = Path(temp)
            source = work / capture_first.ASSETS
            source.mkdir()
            file = source / "zone-059.glb"
            file.write_bytes(b"recovered")
            log = "S5 decode_failed model=zone-059.glb worker=xgc-upload error=PNG 解码失败：CRC error\n"

            def copy(argv, **kwargs):
                self.assertEqual(argv[1], source)
                self.assertEqual(argv[3], file.name)
                self.assertEqual(gzip.decompress((work / "post-failure" / f"{file.name}.gz").read_bytes()), b"recovered")
                (argv[2] / file.name).write_bytes(b"direct")
                return subprocess.CompletedProcess(argv, 1)

            with patch.object(capture_first.subprocess, "run", side_effect=copy) as run:
                capture_first.preserve_failed_read(work, log)
                run.assert_called_once()
            self.assertEqual(gzip.decompress((work / "direct" / f"{file.name}.gz").read_bytes()), b"direct")

    def test_preserve_all_cached_reads_before_any_direct_copy(self):
        with tempfile.TemporaryDirectory() as temp:
            work = Path(temp)
            source = work / capture_first.ASSETS
            source.mkdir()
            files = ["zone-059.glb", "zone-124.glb"]
            for name in files:
                (source / name).write_bytes(name.encode())
            log = "".join(f"S5 decode_failed model={name} worker=xgc-upload error=bad\n"
                          for name in [files[0], files[0], files[1]])
            calls = []

            def copy(argv, **kwargs):
                calls.append(argv[3])
                (source / files[1]).write_bytes(b"changed")
                (argv[2] / argv[3]).write_bytes(b"direct")
                return subprocess.CompletedProcess(argv, 1)

            with patch.object(capture_first.subprocess, "run", side_effect=copy):
                capture_first.preserve_failed_read(work, log)
            self.assertEqual(calls, files)
            for name in files:
                cached = work / "post-failure" / f"{name}.gz"
                self.assertEqual(gzip.decompress(cached.read_bytes()), name.encode())

    def test_only_fixture_models_can_select_a_post_failure_read(self):
        with tempfile.TemporaryDirectory() as temp:
            work = Path(temp)
            with patch.object(capture_first.subprocess, "run") as run:
                for model in ("../outside.glb", "zone-128.glb", "zone-001.glb.extra"):
                    log = f"S5 decode_failed model={model} worker=xgc-upload error=bad"
                    capture_first.preserve_failed_read(work, log)
                run.assert_not_called()

    def test_failed_diagnostic_copy_does_not_replace_the_original_error(self):
        with tempfile.TemporaryDirectory() as temp:
            work = Path(temp)
            failure = subprocess.CalledProcessError(101, "streaming")
            with patch.object(capture_first, "prepare", return_value=(work, {})), \
                    patch.object(capture_first.subprocess, "run", side_effect=failure), \
                    patch.object(capture_first, "preserve_failed_read", side_effect=OSError("磁盘忙")), \
                    self.assertRaises(subprocess.CalledProcessError) as raised:
                capture_first.capture(Path(__file__), False, "unused", capture_first.digest(Path(__file__)))
            self.assertIs(raised.exception, failure)
            self.assertIn("磁盘忙", failure.__notes__[0])

    def test_reused_directory_never_reaches_copy(self):
        with tempfile.TemporaryDirectory() as root, patch.object(capture_first, "ROOT", Path(root)):
            (Path(root) / "existing").mkdir()
            with patch.object(capture_first.subprocess, "run") as run:
                with self.assertRaises(FileExistsError):
                    capture_first.capture(Path(__file__), True, "existing", "unused")
                run.assert_not_called()

    def test_relocated_root_reaches_both_captures_without_inheriting_profile(self):
        with tempfile.TemporaryDirectory(prefix="S5 root ") as root, \
                patch.object(capture_first, "ROOT", Path(root)), \
                patch.dict(capture_first.os.environ, {"XGC_S5_ROOT": "unrelated", "XGC_S5_SESSION": "old",
                                                      "XGC_S5_WINDOW": "1", "XGC_S5_PROFILE": "smoke"}):
            for window in (True, False):
                env = capture_first.environment(window)
                self.assertEqual(env.get("XGC_S5_ROOT"), root)
                self.assertNotIn("XGC_S5_SESSION", env)
                self.assertEqual(env["XGC_S5_PROFILE"], "2gib")
                self.assertEqual("XGC_S5_WINDOW" in env, window)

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

    def test_offline_startup_requires_one_batch_and_non_overlapping_pairs(self):
        root = EVIDENCE / "startup"
        base, head = [[r for _, r in load_series(root / side, "window")] for side in ("base", "head")]
        expected = {"base": base[0]["exe_sha256"], "head": head[0]["exe_sha256"]}
        # 封存的五对可复算原有对照，但不能充当新采集的一批。
        check_pairs(base, head, "window")
        with self.assertRaisesRegex(AssertionError, "批号"):
            verify_series(root, "window", paired=True, startup=True, expected=expected)
        prefix = "session-first-window-" + "a" * 32
        for side, records in (("base", base), ("head", head)):
            for i, record in enumerate(records, 1):
                record["session"] = f"{prefix}-{i}-{side}"
        check_pairs(base, head, "window", expected=expected)
        first = int(base[0]["run"].split("-")[-1])
        end = first + int(base[0]["startup"].split("=")[-1])
        for change in ({"run": f"2gib-1-{end - 1}"}, {"run": "2gib-1-1"},
                       {"exe_sha256": "b" * 64}, {"session": prefix.replace("a", "b") + "-1-head"}):
            with self.subTest(change=change), patch.dict(head[0], change), self.assertRaises(AssertionError):
                check_pairs(base, head, "window", expected=expected)
        # 第 1 对的 B 与第 2 对的 B 交换后，按侧看仍是 ABBA。
        head[0]["session"], head[1]["session"] = head[1]["session"], head[0]["session"]
        with self.assertRaises(AssertionError):
            check_pairs(base, head, "window", expected=expected)
        head[0]["session"], head[1]["session"] = head[1]["session"], head[0]["session"]
        for record in base + head:
            record["profile"] = record["profile"].replace("DiscreteGpu", "Cpu")
        with self.assertRaisesRegex(AssertionError, "硬件"):
            check_pairs(base, head, "window", expected=expected)

    def test_offline_startup_binds_trace_and_rejects_reused_copy(self):
        # 诊断包只有首对。只模拟组装顺序，首轮从只读快照复算，第二轮不得再用同一副本。
        archive = EVIDENCE / "diagnostics/first-pipeline-20261228.zip"
        with zipfile.ZipFile(io.BytesIO(archive.read_bytes())) as snapshot, redirect_stdout(io.StringIO()):
            root = zipfile.Path(snapshot)
            prefix = "session-first-window-208429b416c344feb9e0058d89d18b6a"
            base, head = [root / f"{prefix}-1-{side}" for side in ("base", "head")]
            a, b = load(base), load(head)
            expected = {"base": a["exe_sha256"], "head": b["exe_sha256"]}
            groups = {"base": [(base, a)] * 5, "head": [(head, b)] * 5}
            with patch("first.load_series", lambda p, _: groups[p.name]), patch("first.check_pairs"):
                with patch.dict(a, trace_sha256=b["trace_sha256"]), self.assertRaisesRegex(
                        AssertionError, "trace.json.gz"):
                    verify_series(root, "window", paired=True, startup=True, expected=expected)
                with patch.dict(a, run=b["run"]), self.assertRaisesRegex(AssertionError, "S5 run_dir"):
                    verify_series(root, "window", paired=True, startup=True, expected=expected)
                with self.assertRaisesRegex(ValueError, "独立文件身份"):
                    verify_series(root, "window", paired=True, startup=True, expected=expected)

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

    def test_startup_must_include_wait_for_the_actual_first_visible_frame(self):
        folder, record = load_series(EVIDENCE / "journal" / "head", "window")[0]
        reference, _, _ = verify(HERE / "rounds-release/new-window-r1.summary.json", None)
        # 一纳秒不可能容下八帧空景和首份真模型，不能把准备时间从统计里剔除。
        record["startup"] = ("S5 startup_ns=1000000 first_visible_step=8 "
                             "first_readback_ns=1000001 through_traversal_ns=65000000000")
        with self.assertRaises(AssertionError):
            check_round(folder, record, "window", reference)

    def test_startup_is_bound_to_the_first_zone_and_whole_traversal(self):
        folder, record = load_series(EVIDENCE / "startup" / "head", "window")[0]
        reference, _, _ = verify(HERE / "rounds-release/new-window-r1.summary.json", None)
        result = check_round(folder, record, "window", reference)
        self.assertEqual(result["first_visible_step"], 8)
        self.assertEqual(result["first_wait_ms"], 0)
        self.assertLess(result["startup_ms"], result["first_readback_ms"])
        original = record["startup"]
        for key, new in (("first_visible_step", 9), ("through_traversal_ns", 2000000000),
                         ("first_readback_ns", 5000000000)):
            prior = next(s for s in original.split() if s.startswith(key + "="))
            with self.subTest(key=key), patch.dict(
                    record, startup=original.replace(prior, f"{key}={new}")):
                with self.assertRaises(AssertionError):
                    check_round(folder, record, "window", reference)

    def test_headless_wait_cannot_be_longer_than_render_or_occur_outside(self):
        # 离屏没有呈现表，也必须校验等待确实落在对应模型的提交段内。
        folder = EVIDENCE / "session-startup-1227-unpaced"
        record = load(folder)
        reference, _, _ = verify(HERE / "rounds-release/new-headless-r1.summary.json", None)
        raw = gzip.decompress((folder / "frames.tsv.gz").read_bytes())
        rows = list(csv.DictReader(io.StringIO(raw.decode()), delimiter="\t"))
        with tempfile.TemporaryDirectory() as tmp:
            sample = Path(tmp) / folder.name
            sample.mkdir()
            (sample / "gpu.tsv.gz").write_bytes((folder / "gpu.tsv.gz").read_bytes())
            for step, value in [(36, -1), (36, int(rows[36]["render_to_submit_ns"]) + 1),
                                (0, 1)]:
                with self.subTest(step=step, wait=value), patch.dict(rows[step], prefetch_wait_ns=value):
                    out = io.StringIO()
                    writer = csv.DictWriter(out, fieldnames=rows[0].keys(), delimiter="\t")
                    writer.writeheader()
                    writer.writerows(rows)
                    record["sha256"]["frames"] = capture_first.write_payload(
                        sample / "frames.tsv.gz", out.getvalue().encode())
                    with self.assertRaises(AssertionError):
                        check_round(sample, record, "headless", reference)

    def test_recorded_window_has_all_stages_even_without_a_wait(self):
        root = EVIDENCE / "stages"
        binary = load_series(root / "headless", "headless")[0][1]["exe_sha256"]
        reference, _, _ = verify(HERE / "rounds-release/new-window-r1.summary.json", None)
        for folder, record in load_series(root / "window", "window"):
            self.assertEqual(record["exe_sha256"], binary)
            report = check_round(folder, record, "window", reference)
            self.assertTrue(report["passed"])
            self.assertEqual(len(report["wait_totals_ns"]), 5)
            self.assertEqual(sum(report["wait_totals_ns"].values()), 0)
            self.assertIsNone(report["longest_wait"])

    def test_later_gap_includes_previous_readback_and_current_wait_only_once(self):
        reference, _, _ = verify(HERE / "rounds-release/new-window-r1.summary.json", None)
        for group, zone, step, waited in (("startup/head", 4, 64, True), ("stages/window", 12, 3396, False)):
            folder, record = load_series(EVIDENCE / group, "window")[0]
            report = check_round(folder, record, "window", reference)
            self.assertTrue(report["passed"])
            gap = report["later_gap"]
            self.assertEqual((gap["zone"], gap["step"]), (zone, step))
            self.assertEqual(gap["ns"], sum(gap["parts_ns"].values()))
            self.assertGreaterEqual(min(gap["parts_ns"].values()), 0)
            if waited:
                self.assertGreater(gap["parts_ns"]["prefetch"], 1_600_000_000)
            else:
                self.assertEqual(gap["parts_ns"]["prefetch"], 0)
                self.assertGreater(gap["parts_ns"]["previous_readback"], 0)

    def test_recorded_headless_waits_account_for_the_blocked_time(self):
        trials = load_series(EVIDENCE / "stages/headless", "headless")
        reference, _, _ = verify(HERE / "rounds-release/new-headless-r1.summary.json", None)
        blocked = reading = waits = 0
        for folder, record in trials:
            report = check_round(folder, record, "headless", reference)
            self.assertFalse(report["passed"])
            self.assertGreater(report["p99_ms"], 4)
            totals = report["wait_totals_ns"]
            self.assertEqual(totals["prefetch_queue_ns"], 0)
            self.assertGreater(min(totals[k] for k in totals if k != "prefetch_queue_ns"), 0)
            blocked += sum(totals.values())
            reading += totals["prefetch_read_ns"]
            waits += report["remaining_waits"] + sum(t > 0 for t in report["launch_wait_ms"])
            longest = report["longest_wait"]
            self.assertGreater(longest["prefetch_read_ns"], longest["wait_ns"] * 0.95)
        self.assertEqual(waits, 627)
        self.assertEqual(round(reading / blocked * 100, 2), 94.31)

    def test_extra_staging_did_not_clear_the_mechanical_disk_budget(self):
        groups = []
        reference, _, _ = verify(HERE / "rounds-release/new-headless-r1.summary.json", None)
        for side in ("base", "head"):
            trials = load_series(EVIDENCE / "diagnostics/launch-depth" / side, "headless")
            groups.append([record for _, record in trials])
            for folder, record in trials:
                report = check_round(folder, record, "headless", reference)
                self.assertNotIn("wait_totals_ns", report)
                self.assertFalse(report["passed"])
                self.assertGreater(report["p99_ms"], 4)
                self.assertGreaterEqual(report["remaining_waits"], 123)
        check_pairs(*groups, "headless")
        starting_exe = load_series(EVIDENCE / "startup/head", "window")[0][1]["exe_sha256"]
        self.assertEqual(groups[0][0]["exe_sha256"], starting_exe)

    def test_first_zone_hit_is_not_a_passing_unpaced_traversal(self):
        # 锁住这份失败样本的判定口径。首区命中不能盖掉后面 126 次等盘。
        folder = EVIDENCE / "session-startup-1227-unpaced"
        record = load(folder)
        trial = load_series(EVIDENCE / "startup" / "head", "window")[0][1]
        for field in ("fixture_sha256", "exe_sha256"):
            self.assertEqual(record[field], trial[field])
        reference, _, _ = verify(HERE / "rounds-release/new-headless-r1.summary.json", None)
        report = check_round(folder, record, "headless", reference)
        self.assertEqual(report["first_wait_ms"], 0)
        self.assertEqual(report["launch_wait_ms"][:2], [0, 0])
        self.assertTrue(all(wait > 4 for wait in report["launch_wait_ms"][2:]))
        self.assertEqual(report["remaining_waits"], 124)
        self.assertEqual(report["p99_ms"], 198.3602)
        self.assertEqual(report["above_4ms"], 129)
        self.assertFalse(report["passed"])

    def test_window_report_covers_medium_workload(self):
        folder, record = load_series(EVIDENCE / "journal" / "head", "window")[0]
        reference, _, _ = verify(HERE / "rounds-release/new-window-r1.summary.json", None)
        report = check_round(folder, record, "window", reference)
        self.assertEqual(report["draw_calls"], 2830)
        self.assertLess(report["p50_ms"], report["p95_ms"])
        self.assertLess(report["p95_ms"], report["p99_ms"])
        self.assertGreater(report["allocation_calls"], 0)
        self.assertGreater(report["allocation_bytes"], report["allocation_calls"])
        self.assertEqual(report["state_hash"], "10a0d1abf5619588")
        self.assertEqual(report["setup_ms"], 0.628)
        passes = report["gpu_passes"]
        self.assertEqual(set(passes), {"xgc-clear-scene-pass", "xgc-instanced-pass",
                                       "xgc-tone-map-pass", "xgc-s5-window-pass"})
        self.assertEqual(passes["xgc-instanced-pass"]["samples"], 2830)
        self.assertEqual(passes["xgc-clear-scene-pass"]["samples"], 770)
        for stats in passes.values():
            self.assertLessEqual(stats["p50_ms"], stats["p95_ms"])
            self.assertLessEqual(stats["p95_ms"], stats["p99_ms"])
            self.assertGreater(stats["p99_ms"], 0)

    def test_window_journal_is_bound_to_its_writer_and_traversal(self):
        root = EVIDENCE / "journal"
        prior = load(next((EVIDENCE / "read-ahead/window").glob("session-*")))
        for _, record in load_series(root / "base", "window"):
            self.assertEqual(record["exe_sha256"], prior["exe_sha256"])
        folder, record = load_series(root / "head", "window")[0]
        reference, _, _ = verify(HERE / "rounds-release/new-window-r1.summary.json", None)
        metrics = check_round(folder, record, "window", reference)
        # 这轮实际有一次写盘跨越了多个刷新周期。峰值写盘耗时不能计作主线程停顿。
        self.assertGreater(metrics["writer_max_ms"], metrics["checkpoint_max_ms"])
        self.assertGreater(metrics["gap_prefetch_wait_ms"], 300)
        self.assertLessEqual(metrics["gap_prefetch_wait_ms"], metrics["gap_start_to_end_ms"])
        for key in ("journal_ms", "traversal_wall_ms"):
            final = record["final"]
            field = next(field for field in final.split() if field.startswith(key + "="))
            with self.subTest(field=key), patch.dict(record, final=final.replace(field, key + "=0.001")):
                with self.assertRaises(AssertionError):
                    check_round(folder, record, "window", reference)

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
