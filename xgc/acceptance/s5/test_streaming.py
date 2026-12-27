"""联合采集不能把不同程序、不同轮次或重复副本拼成一批通过记录。"""

from contextlib import redirect_stdout
import gzip
import io
import json
from pathlib import Path
import re
import subprocess
import tempfile
import unittest
from unittest.mock import patch
import zipfile

import capture_first
import memory
import streaming
from first import HERE, check_log, check_round, load_series, read_payload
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
                          startup="through_traversal_ns=99", profile="device_type: DiscreteGpu",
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
            self.assertEqual(streaming.report(DATA), [])
            check.side_effect = [metrics] * 9 + [dict(metrics, passed=False)] * 6
            self.assertEqual(streaming.report(DATA), [groups[timing[-1]][-1][1]["session"]])
            check.side_effect = None
            inputs[groups["memory"][4][1]["session"]]["inputs"] = inputs[first["session"]]["inputs"]
            with self.assertRaisesRegex(ValueError, "独立文件身份"):
                streaming.report(DATA)


if __name__ == "__main__":
    unittest.main()
