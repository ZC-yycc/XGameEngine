"""联合采集不能把不同程序、不同轮次或重复副本拼成一批通过记录。"""

from contextlib import redirect_stdout
import csv
import gzip
import hashlib
import io
import json
from pathlib import Path
import re
import subprocess
import tempfile
import unittest
from unittest.mock import patch
import zipfile
import zlib

import capture_first
import memory
import streaming
from first import FIXTURE, HERE, check_distinct, check_log, check_round, load_series, read_payload
from verify import verify


DATA = HERE / "first-traversal"
STAGES = DATA / "stages"
OBSERVED = DATA / "diagnostics/session-memory-c5c8d8187cf44f7587eb51facaffed90-1"


def restore_tables(folder, log, temp):
    # 只恢复运行目录与原始三张表，绝不把诊断样本当作一次新采集。
    relative = re.search(r"S5 run_dir=(.+)", log)[1]
    run = temp / "raw" / folder.name / relative.split("\\")[-1]
    run.mkdir(parents=True)
    for table in folder.glob("*.tsv.gz"):
        (run / table.stem).write_bytes(gzip.decompress(table.read_bytes()))
    return run, log.replace(relative, str(run))


class RecordedTrials(unittest.TestCase):
    def test_snapshot_preserves_order_and_over_budget_round(self):
        # 只取五份真实收据和首轮原表。归档故意逆序，不能以文件写入顺序替代采集轮次。
        batch = "4fd07e72770742519ad7df912f09a3dc"
        sessions = [streaming.session(batch, "headless", i) for i in range(1, 6)]
        data = io.BytesIO()
        with zipfile.ZipFile(DATA / "diagnostics/joint-20261228.zip") as source, \
                zipfile.ZipFile(data, "w") as snapshot:
            for name in reversed(source.namelist()):
                if name.startswith(f"headless/{sessions[0]}/") or (
                        name.startswith("headless/") and name.endswith("/receipt.json")):
                    snapshot.writestr(name, source.read(name))
        with zipfile.ZipFile(data) as snapshot:
            root = zipfile.Path(snapshot) / "headless"
            runs = load_series(root, "headless")
            self.assertEqual([folder.name for folder, _ in runs], sessions)
            reference = verify(HERE / "rounds-release/new-headless-r1.summary.json", None)[0]
            metrics, _ = streaming.check_trial("headless", *runs[0], {"headless": reference})
            self.assertFalse(metrics["passed"])
            self.assertEqual(metrics["p99_ms"], 194.8854)
            with self.assertRaises(AssertionError):
                check_round(*runs[1], "headless", reference)
        with zipfile.ZipFile(data, "a") as snapshot:
            snapshot.writestr(f"headless/{sessions[0]}/extra.tsv.gz", b"")
        with zipfile.ZipFile(data) as snapshot:
            folder, record = load_series(zipfile.Path(snapshot) / "headless", "headless")[0]
            with self.assertRaises(AssertionError):
                check_round(folder, record, "headless", reference)

    def test_first_pipeline_pair_and_failed_second_launch(self):
        archive = DATA / "diagnostics/first-pipeline-20261228.zip"
        self.assertEqual(capture_first.digest(archive),
                         "6cca385d6fff2f22994170bf7ca0440319ddcbebbb05078318d9b0c39d114eb1")
        with tempfile.TemporaryDirectory() as tmp, zipfile.ZipFile(archive) as z:
            root = Path(tmp)
            z.extractall(root)
            reference = {"window": verify(HERE / "rounds-release/new-window-r1.summary.json", None)[0]}
            prefix = "session-first-window-208429b416c344feb9e0058d89d18b6a"
            source_ids, seen = None, set()
            records = []
            for side, first_ms, waits, thread in [("base", 95.7392, 0, "streaming"),
                                                  ("head", 1.9322, 7, "xgc-instance")]:
                folder = root / f"{prefix}-1-{side}"
                record = json.loads((folder / "receipt.json").read_bytes())
                records.append(record)
                metrics, row = streaming.check_trial("window", folder, record, reference)
                source_ids = source_ids or row["source_ids"]
                memory.check_inputs(row, source_ids, seen)
                self.assertEqual(record["fixture_sha256"], FIXTURE)
                self.assertEqual(metrics["first_submit_ms"], first_ms)
                self.assertEqual(metrics["first_wait_ms"], 0)
                self.assertEqual(metrics["remaining_waits"], waits)
                smoke = (root / f"smoke-{side}/streaming.log").read_text(encoding="utf8")
                compile_line, = [line for line in smoke.splitlines() if "instance-compile" in line]
                self.assertIn(f'thread=Some("{thread}")', compile_line)
            self.assertNotEqual(records[0]["exe_sha256"], records[1]["exe_sha256"])
            # 两次成功收据只是首对。下一次首次可见时，预取与同步都拿到了同一个坏字节。
            folder = root / "failure"
            log = (folder / "streaming.log").read_text(encoding="utf8")
            self.assertIn(f"S5 run_dir={prefix}-2-head", log)
            self.assertIn("第 1198 步渲染失败", log)
            self.assertIn("test result: FAILED", log)
            self.assertEqual(reference["window"][1198][:2], (85, "first_use"))
            self.check_partial_frames(folder, reference["window"], 1140, 1080)
            expected, = [f[2] for f in row["inputs"] if f[0] == "zone-085.glb"]
            clean = (folder / "direct.glb").read_bytes()
            self.assertEqual(hashlib.sha256(clean).hexdigest(), expected)
            self.assertTrue(clean == (folder / "after-direct.glb").read_bytes())
            changed = bytearray(clean)
            changed[10_163_709] ^= 0x80
            start = clean.index(b"IDAT")
            end = start + 4 + int.from_bytes(clean[start-4:start], "big")
            for stage in ("prefetch", "sync"):
                self.assertTrue(changed == (folder / f"{stage}.glb").read_bytes())
                line, = [s for s in log.splitlines() if f"stage={stage} " in s]
                self.assertIn(f"have {zlib.crc32(changed[start:end]):#x}", line)
            changed[10_163_701] ^= 0x80
            self.assertTrue(changed == (folder / "post-failure.glb").read_bytes())

    def test_joint_failure_is_not_a_complete_batch(self):
        archive = DATA / "diagnostics/joint-20261228.zip"
        self.assertEqual(capture_first.digest(archive),
                         "06912dcc5493dfa8b567662826f7e46d905607fa341cdb22b553c95db78c3c51")
        with tempfile.TemporaryDirectory() as tmp, zipfile.ZipFile(archive) as z:
            root = Path(tmp)
            z.extractall(root)
            with self.assertRaisesRegex(AssertionError, "memory.*5.*4"):
                streaming.report(root)
            self.check_completed_trials(root)

    def check_completed_trials(self, root):
        # 用采集器实际写出的进程次序核对。缺少第 15 份收据，不补造统计值。
        batch = "4fd07e72770742519ad7df912f09a3dc"
        schedule = [*streaming.order(), *(("memory", i) for i in range(1, 6))]
        names = [streaming.session(batch, kind, i) for kind, i in schedule]
        log = (root / "joint.log").read_text(encoding="utf8").splitlines()
        self.assertEqual([line for line in log if re.fullmatch(r"session-\S+", line)], names)
        reference = {mode: verify(HERE / "rounds-release" / f"new-{mode}-r1.summary.json", None)[0]
                     for mode in ("window", "headless")}
        records = []
        seen = set()
        source_ids = None
        end = 0
        peaks, p99 = [], {"window": [], "headless": []}
        for (kind, _), name in zip(schedule[:-1], names[:-1]):
            folder = root / kind / name
            record = json.loads((folder / "receipt.json").read_bytes())
            records.append(record)
            self.assertEqual(record["exe_sha256"],
                             "ea47455e7b24ff1773731ca00fd8467ec60700eda1ccd37973622a2a31047fcf")
            self.assertEqual(record["fixture_sha256"], FIXTURE)
            start = int(record["run"].split("-")[-1])
            self.assertGreater(start, end)
            metrics, row = streaming.check_trial(kind, folder, record, reference)
            end = start + int(record["startup"].split("through_traversal_ns=")[1])
            source_ids = source_ids or row["source_ids"]
            memory.check_inputs(row, source_ids, seen)
            if kind == "memory":
                peaks.append(metrics["combined_peak_bytes"])
            else:
                self.assertEqual(metrics["passed"], kind == "window")
                p99[kind].append(metrics["p99_ms"])
        check_distinct(records, "headless")
        check_distinct([r for r in records if r["surface"]], "window")
        self.assertEqual(sorted(p99["headless"])[2], 171.1561)
        self.assertEqual(sorted(p99["window"])[2], 1.5981)
        self.assertEqual(max(peaks), 1_488_486_400)
        self.assertEqual(len(seen), 15 * 130)
        self.assertIn("non-zero exit status 101", (root / "joint.err").read_text(encoding="utf8"))
        self.check_failed_process(root / "failure", names[-1], end, reference["window"], row["inputs"], seen)

    def check_partial_frames(self, folder, reference, steps, timed):
        # 日志与 GPU 时间戳按不同批次落盘，不推断失败之前尚未写出的画面。
        def table(key):
            return list(csv.DictReader(io.StringIO((folder / f"{key}.tsv").read_text()), delimiter="\t"))

        frames, gpu = table("frames"), table("gpu")
        self.assertEqual((len(frames), len(gpu)), (steps, timed * 3))
        for i, frame in enumerate(frames):
            self.assertEqual(int(frame["step"]), i)
            self.assertEqual((int(frame["zone"]) if frame["zone"] else None, frame["phase"],
                              frame["draws"], frame["camera_x"], frame["probe_rgba8"]), reference[i])
        for i, timing in enumerate(gpu):
            self.assertEqual(int(timing["step"]), i // 3)
            self.assertGreaterEqual(int(timing["end_ns"]), int(timing["begin_ns"]))

    def check_failed_process(self, folder, name, end, reference, healthy, seen):
        log = (folder / "measure.log").read_text(encoding="utf8")
        self.assertIn("test result: FAILED", log)
        self.assertNotIn("S5 first_use_zones=", log)
        run = re.search(r"S5 run_dir=(.+)", log)[1]
        self.assertEqual(run.split("\\")[0], name)
        self.assertGreater(int(run.split("-")[-1]), end)
        self.assertEqual(reference[946][:2], (67, "first_use"))
        self.check_partial_frames(folder, reference, 900, 840)
        files = json.loads((folder / "inputs.json").read_bytes())
        self.assertNotEqual(capture_first.fingerprint(files, seen), FIXTURE)
        self.assertEqual(len(seen), 16 * 130)
        self.assertEqual([a[0] for a, b in zip(files, healthy) if a[:3] != b[:3]], ["zone-067.glb"])
        expected, = [r[2] for r in healthy if r[0] == "zone-067.glb"]
        observed, = [r[2] for r in files if r[0] == "zone-067.glb"]
        clean = (folder / "direct.glb").read_bytes()
        self.assertEqual(hashlib.sha256(clean).hexdigest(), expected)
        self.assertTrue(clean == (folder / "after-direct.glb").read_bytes())
        start = clean.index(b"IDAT")
        stop = start + 4 + int.from_bytes(clean[start-4:start], "big")
        crc = int.from_bytes(clean[stop:stop + 4], "big")
        self.assertEqual(zlib.crc32(clean[start:stop]), crc)
        for key, offset, bit, prefix in [
            ("decode-input", 16_189_364, 8, "S5 decode_failed model=zone-067.glb worker=xgc-upload"),
            ("post-failure", 1_838_908, 16, "第 946 步渲染失败"),
        ]:
            raw = bytearray((folder / (key + ".glb")).read_bytes())
            if key == "post-failure":
                self.assertEqual(hashlib.sha256(raw).hexdigest(), observed)
            # 普通复读的 CRC 与同步错误吻合，但当时只有预取保存了解码原文。
            actual = zlib.crc32(raw[start:stop])
            line, = [s for s in log.splitlines() if s.startswith(prefix)]
            self.assertIn(f"CRC error: expected {crc:#x} have {actual:#x}", line)
            for index, mask in [(1_836_092, 16), (1_836_900, 16), (offset, bit)]:
                raw[index] ^= mask
            self.assertTrue(raw == clean, f"{key} 还有未记录的差异")

    def test_ten_real_logs_match_their_own_tables(self):
        with zipfile.ZipFile(STAGES / "logs.zip") as logs:
            self.assertEqual(len(logs.namelist()), 10)
            for mode in ("window", "headless"):
                reference, _, _ = verify(HERE / "rounds-release" / f"new-{mode}-r1.summary.json", None)
                for folder, record in load_series(STAGES / mode, mode):
                    log = logs.read(folder.name + ".log").decode()
                    metrics = check_round(folder, record, mode, reference)
                    check_log(log.splitlines(), record, metrics)
                    self.assertEqual(metrics["passed"], mode == "window")
                    labels = ["first_use step_to_submit", "revisit render_to_submit", "all step_to_readback"]
                    if mode == "window":
                        labels.extend(("present_gap", "start_to_present"))
                    for label in labels:
                        changed = re.sub(rf"(S5 {label} .*?p99_ms=)\S+", r"\g<1>0.000", log)
                        with self.subTest(label=label), self.assertRaisesRegex(AssertionError, "p99_ms"):
                            check_log(changed.splitlines(), record, metrics)
                    for bad in ("S5 startup_ns=", "S5 gpu_span ", "S5 gpu_pass_sum ", "S5 run_dir="):
                        with self.assertRaises((ValueError, AssertionError)):
                            check_log(log.replace(bad, "missing ").splitlines(), record, metrics)
                    with tempfile.TemporaryDirectory() as tmp:
                        run, raw = restore_tables(folder, log, Path(tmp))
                        out = Path(tmp) / folder.name
                        capture_first.archive_round(run, raw, out, record["exe_sha256"],
                                                    record["fixture_sha256"], trace={})
                        rebuilt = json.loads((out / "receipt.json").read_bytes())
                        trace = json.loads(read_payload(out / "trace.json.gz", rebuilt.pop("trace_sha256")))
                        self.assertEqual(rebuilt, record)
                        self.assertEqual(trace["benchmark_log"], log.splitlines())

    def test_observed_stall_during_polling_is_not_an_unpolled_round(self):
        reference, _, _ = verify(HERE / "rounds-release/new-window-r1.summary.json", None)
        row = json.loads(read_payload(OBSERVED / "memory.json.gz",
                                     "4f86cc8140479fe862f8b07c91d8458a2e1212d9f9b2728b9d21e74d6bf7670d"))
        self.assertNotIn("inputs", row)
        with tempfile.TemporaryDirectory() as tmp:
            run, raw = restore_tables(OBSERVED, "\n".join(row["benchmark_log"]), Path(tmp))
            out = Path(tmp) / OBSERVED.name
            # 该次轮询未保存程序摘要及副本清单，只能作为帧表和日志的诊断回归。
            capture_first.archive_round(run, raw, out, None, None, trace=row, polled=True)
            record = json.loads((out / "receipt.json").read_bytes())
            with self.assertRaises(AssertionError):
                check_round(out, record, "window", reference)
            report = check_round(out, record, "window", reference, polled=True)
            self.assertEqual(memory.check_memory(row, record, report), 1_485_758_464)
            gap, wait = report["later_gap"], report["longest_wait"]
            self.assertEqual((gap["step"], gap["zone"], gap["ns"]), (36, 2, 410_952_900))
            self.assertEqual(wait["step"], gap["step"])
            self.assertEqual(gap["parts_ns"]["prefetch"], wait["wait_ns"])
            self.assertEqual(wait["prefetch_read_ns"], 384_144_600)
            self.assertEqual(wait["prefetch_queue_ns"], 0)

    def test_existing_separate_batches_do_not_constitute_a_joint_run(self):
        groups = {mode: load_series(STAGES / mode, mode) for mode in ("window", "headless")}
        groups["memory"] = load_series(DATA / "journal/memory", "window")
        with self.assertRaisesRegex(AssertionError, "同一份程序"):
            list(streaming.sequence(groups))


class JointTests(unittest.TestCase):
    def test_changed_program_during_asset_copy_never_runs(self):
        # 原路径核对摘要后还要复制 2 GiB。让副本在这段时间里只翻一个比特。
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            exe = root / "probe.exe"
            exe.write_bytes(b"abc")
            work = root / "trial"
            work.mkdir()

            def prepare(*_):
                exe.write_bytes(b"abC")
                return work, {}

            with patch.object(capture_first, "prepare", prepare), \
                    patch.object(subprocess, "run", side_effect=AssertionError("启动了变化的程序")) as run, \
                    self.assertRaisesRegex(ValueError, "程序"):
                streaming.capture(exe, root / "out")
            run.assert_not_called()
            self.assertFalse((work / "streaming.log").exists())
            self.assertFalse(any((root / "out").rglob("receipt.json")))

    def test_first_process_failure_stops_before_memory_and_archive(self):
        error = subprocess.CalledProcessError(101, "streaming")
        with tempfile.TemporaryDirectory() as tmp, \
                patch.object(capture_first, "capture", side_effect=error) as run, \
                patch.object(capture_first, "archive") as archive, patch.object(memory, "capture") as poll:
            output = Path(tmp) / "batch"
            with self.assertRaises(subprocess.CalledProcessError) as result:
                streaming.capture(Path(__file__), output)
            self.assertIs(result.exception, error)
            with self.assertRaises(FileExistsError):
                streaming.capture(Path(__file__), output)
            run.assert_called_once()
            archive.assert_not_called()
            poll.assert_not_called()

    def test_schedule_inputs_and_individual_budgets(self):
        # 仅模拟调度，原始计量的逐帧验证由上面的实录测试覆盖。没有生成性能收据。
        timing = ["window", "headless", "headless", "window"] * 2 + ["window", "headless"]
        batch = "a" * 32
        groups = {mode: [] for mode in ("window", "headless", "memory")}
        inputs = {}
        row = json.loads(gzip.decompress(next((DATA / "journal/memory").glob("*/memory.json.gz")).read_bytes()))
        volume = row["source_ids"][0].split(":")[0]
        for n, mode in enumerate(timing + ["memory"] * 5, 1):
            i = len(groups[mode]) + 1
            name = streaming.session(batch, mode, i)
            record = dict(run=f"2gib-{n}-{n*100}", session=name, exe_sha256="test",
                          startup="through_traversal_ns=99",
                          profile="adapter=AdapterInfo { device_type: DiscreteGpu } fixture_disk_bytes=1",
                          sha256={k: str(n) for k in ("present", "frames", "gpu")})
            key = "memory" if mode == "memory" else "trace"
            record[key + "_sha256"] = name
            groups[mode].append((Path(name), record))
            files = [[*r[:3], f"{volume}:{n*1000+j:x}"] for j, r in enumerate(row["inputs"])]
            inputs[name] = dict(inputs=files, source_ids=row["source_ids"], benchmark_log=[])
            if mode == "memory":
                inputs[name]["affinity"] = 1
        self.assertEqual([m for m, *_ in streaming.sequence(groups)], timing + ["memory"] * 5)
        first = groups["window"][0][1]
        for field, value in (("run", "2gib-1-101"), ("session", first["session"].replace(batch, "b"*32)),
                             ("profile", "device_type: Cpu"), ("sha256", groups["headless"][0][1]["sha256"])):
            with self.subTest(field=field), patch.dict(first, {field: value}), self.assertRaises(AssertionError):
                list(streaming.sequence(groups))
        metrics = dict(wait_totals_ns={}, first_readback_ms=1, passed=True)
        with patch.object(streaming, "load_series", lambda path, mode: groups[path.name]), \
                patch.object(streaming, "verify", return_value=([], True, "")), \
                patch.object(streaming, "check_round", return_value=metrics) as check, \
                patch.object(streaming, "check_log"), patch.object(memory, "check_memory"), \
                patch.object(Path, "exists", lambda path: not path.parent.name.startswith("session-memory-")), \
                patch.object(streaming, "read_payload", lambda path, key: json.dumps(inputs[key])), \
                redirect_stdout(io.StringIO()):
            result = streaming.report(DATA)
            self.assertEqual(result["failures"], [])
            self.assertEqual(result["batch"], batch)
            self.assertEqual(result["adapter"], "AdapterInfo { device_type: DiscreteGpu }")
            self.assertEqual(len(result["observed_ns"]), 15)
            check.side_effect = [metrics] * 9 + [dict(metrics, passed=False)] * 6
            self.assertEqual(streaming.report(DATA)["failures"], [groups[timing[-1]][-1][1]["session"]])
            check.side_effect = None
            inputs[groups["memory"][4][1]["session"]]["inputs"] = inputs[first["session"]]["inputs"]
            with self.assertRaisesRegex(ValueError, "独立文件身份"):
                streaming.report(DATA)


if __name__ == "__main__":
    unittest.main()
