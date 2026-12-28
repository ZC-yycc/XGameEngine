"""从 S5 首遍原始表复算五轮提交预算，逐帧对照相同夹具的预热轨迹。"""

import argparse
import csv
import gzip
import hashlib
import io
import json
import math
from pathlib import Path
import re
import runpy
import statistics

from verify import analyze, verify

HERE = Path(__file__).resolve().parent
TIMING = runpy.run_path(str(HERE / "verify-gpu.py"))
GPU = TIMING["verify_tables"]
# 必须与原始夹具相同。五轮取自同一份错误的目录也会得到彼此一致的摘要。
FIXTURE = "bc77fb4e92ca836b2365a6c2d7e88b573b39c38df170a74c7fa11ac6679762fa"
WINDOW = "XGC S5 refresh_millihertz=Some(60000) window=1280x720 surface=Bgra8Unorm present_mode=Fifo"


def check_distinct(receipts, mode):
    for field in ("session", "run"):
        assert len({r[field] for r in receipts}) == len(receipts), field
    tables = ("frames", "gpu", "present") if mode == "window" else ("frames", "gpu")
    for table in tables:
        assert len({r["sha256"][table] for r in receipts}) == len(receipts), table
    assert len({r["profile"].split(" setup_ms=")[0] for r in receipts}) == 1


def check_series(receipts, mode, *, group=None):
    assert len(receipts) == 5, f"{group or mode} 组需要 5 份完整收据，实际 {len(receipts)} 份"
    assert receipts[0]["fixture_sha256"] == FIXTURE
    check_distinct(receipts, mode)
    for field in ("exe_sha256", "fixture_sha256"):
        assert len({r[field] for r in receipts}) == 1, field
        assert re.fullmatch("[a-f0-9]{64}", receipts[0][field]), field


def read_payload(path, expected):
    raw = gzip.decompress(path.read_bytes())
    # 内存快照没有磁盘路径，直接格式化 zipfile.Path 会盖掉摘要错误。
    assert hashlib.sha256(raw).hexdigest() == expected, f"{path.parent.name}/{path.name} 摘要不符"
    return raw


def check_log(log, record, metrics):
    """将计时与轮询两种原始进程日志绑定到同一轮帧表。"""
    relative = f'{record["session"]}\\{record["run"]}'
    assert not any("S5 decode_failed" in line or "test result: FAILED" in line for line in log)
    for prefix, line in (
        ("test streaming ... S5 run_dir=", f"test streaming ... S5 run_dir={relative}"),
        ("XGC S5 ", record["surface"]),
        ("S5 profile=", record["profile"]),
        ("S5 startup_ns=", record.get("startup")),
        ("S5 first_use_zones=", record["final"] + f" frames_tsv={relative}\\frames.tsv"),
    ):
        assert [s for s in log if s.startswith(prefix)] == ([] if line is None else [line]), prefix
    assert sum(line.startswith("test result: ok. 1 passed; 0 failed; 0 ignored;") for line in log) == 1
    clock, = [s for s in log if s.startswith("S5 gpu_timestamp_period_ns=")]
    period, count = re.fullmatch(r"S5 gpu_timestamp_period_ns=(\S+) passes_per_frame=(\d+)", clock).groups()
    assert 0 < float(period) < math.inf and int(count) == metrics["passes_per_frame"]
    for key, expected in metrics["latency"].items():
        line, = [s for s in log if s.startswith(f"S5 {key} samples=")]
        assert line.startswith(f"S5 {key} samples={expected['samples']} "), key
        for field in ("p50_ms", "p95_ms", "p99_ms", "max_ms"):
            reported = float(re.search(rf"\b{field}=(\d+\.\d{{3}})\b", line)[1])
            assert abs(expected[field] - reported) <= 0.00051, f"{key} {field}"


def host_latencies(rows):
    # Rust 按首次进入、回访等四个阶段分别打印。整段达标不代表分区归因正确。
    phases = {}
    for row in rows:
        phases.setdefault(row["phase"], []).append(row)
    for phase, group in [*phases.items(), ("all", rows)]:
        fields = ("render_to_submit", "step_to_readback")
        if phase != "all":
            fields += ("step_to_submit", "submit_to_readback")
        for field in fields:
            yield f"{phase} {field}", TIMING["distribution"](int(r[field + "_ns"]) for r in group)


def check_startup(line, rows, present, final, setup_ms):
    match = re.fullmatch(
        r"S5 startup_ns=([1-9]\d*) first_visible_step=(\d+) first_readback_ns=([1-9]\d*) "
        r"through_traversal_ns=([1-9]\d*)", line)
    assert match
    startup, step, first, end = map(int, match.groups())
    assert step == next(i for i, row in enumerate(rows) if row["phase"] == "first_use")
    assert startup + 500 >= setup_ms * 1e6 and startup < first < end
    wall_ms = float(re.search(r"\btraversal_wall_ms=([\d.]+)", final)[1])
    # 总墙钟读数在结束计时和打印之间获取，不能短于启动与整个遍历之和。
    assert end - startup + 501 >= wall_ms * 1e6
    assert first - startup >= sum(int(row["step_to_readback_ns"]) for row in rows[:step + 1])
    if present:
        # 交换链时间原点在第 0 步开启 GPU 计时之后。用同一帧读回时刻求两钟偏移，
        # 反推整个时间轴，拒绝把提前读取的模型从启动计时中扣掉。
        offset = first - int(present[step]["readback_end_ns"])
        assert offset >= startup + int(present[0]["gpu_begin_ns"])
        assert offset + int(present[-1]["checkpoint_end_ns"]) <= end
    # 只按首次进入取样。cached_models 是见过的分区数，不能推算后台到达时刻。
    waits = [int(r["prefetch_wait_ns"]) for r in rows if r["phase"] == "first_use"]
    assert len(waits) == 128
    return dict(launch_wait_ms=[w / 1e6 for w in waits[:4]],
                launch_wait_sum_ms=sum(waits[:4]) / 1e6,
                remaining_waits=sum(w > 0 for w in waits[4:]),
                remaining_wait_max_ms=max(waits[4:]) / 1e6,
                startup_ms=startup / 1e6, through_traversal_ms=end / 1e6,
                first_readback_ms=first / 1e6, first_visible_step=step,
                first_submit_ms=int(rows[step]["step_to_submit_ns"]) / 1e6,
                first_wait_ms=int(rows[step]["prefetch_wait_ns"]) / 1e6,
                later_wait_max_ms=max(int(row["prefetch_wait_ns"]) for row in rows[step + 1:]) / 1e6)


def check_round(folder, receipt, mode, reference, *, polled=False):
    if not __debug__:
        raise RuntimeError("验收必须启用 Python 断言")
    assert folder.name == receipt["session"] and receipt["copy"] == "robocopy /J"
    assert ("memory_sha256" in receipt) == polled
    memory = folder / "memory.json.gz"
    assert (memory.exists() and memory.is_file()) == polled
    assert re.fullmatch(r"2gib-\d+-\d+", receipt["run"])
    assert re.fullmatch(
        r"S5 profile=2gib steps=3600 simulated_seconds=60\.000 zones=128 viewport=1280x720 "
        r"msaa=1 adapter=AdapterInfo \{ .+ \} fixture_disk_bytes=2148041728 "
        r"fixture_rgba8_bytes=2147483648 setup_ms=\d+\.\d+", receipt["profile"])
    assert receipt["surface"] == (WINDOW if mode == "window" else None)
    expected = {"frames", "gpu"}
    if mode == "window":
        expected.add("present")
    assert set(receipt["sha256"]) == expected
    # Python 3.11 的 zipfile.Path 没有 glob。只查看本轮直属表，仍拒绝额外表。
    tables = {p.name for p in folder.iterdir() if p.name.lower().endswith(".tsv.gz")}
    assert tables == {f"{t}.tsv.gz" for t in expected}
    raw = {}
    for name in expected:
        raw[name] = read_payload(folder / f"{name}.tsv.gz", receipt["sha256"][name])
    final = receipt["final"]
    assert final.startswith("S5 first_use_zones=128 visible_zone_colors=128 final_frame=3599 ")
    peak = int(re.search(r"\bpeak_process_ram_bytes=Some\((\d+)\)", final)[1])
    semantic, rows, metrics = analyze(raw["frames"], final, peak)
    assert semantic == reference, folder.name
    metrics["setup_ms"] = float(receipt["profile"].split(" setup_ms=")[1])

    def table(name):
        return list(csv.DictReader(io.StringIO(raw[name].decode()), delimiter="\t"))

    present = table("present") if mode == "window" else None
    metrics.update(GPU(table("gpu"), present, rows))
    metrics["latency"].update(host_latencies(rows))
    if "startup" in receipt:
        metrics.update(check_startup(receipt["startup"], rows, present, final, metrics["setup_ms"]))
    if "writer_total_ms" in metrics:
        reported = float(re.search(r"\bjournal_ms=([\d.]+)", final)[1])
        wall = float(re.search(r"\btraversal_wall_ms=([\d.]+)", final)[1])
        assert abs(metrics["writer_total_ms"] - reported) <= 0.00051
        assert max(metrics["writer_total_ms"], metrics["last_checkpoint_ms"]) <= wall + 0.00051
    return metrics


def load_series(root, mode):
    folders = sorted((p for p in root.iterdir() if p.is_dir()), key=lambda p: p.name)
    records = [json.loads((p / "receipt.json").read_text(encoding="utf8")) for p in folders]
    check_series(records, mode, group=root.name)
    return list(zip(folders, records))


def check_pairs(base, head, mode, *, expected=None):
    # run 的末尾是进程在遍历前写入的时间。按它核对实际交替顺序，不依赖归档目录排序。
    records = [(int(record["run"].split("-")[-1]), side, record)
               for side, group in (("base", base), ("head", head)) for record in group]
    assert len({t for t, _, _ in records}) == 10
    check_distinct(base + head, mode)
    assert base[0]["exe_sha256"] != head[0]["exe_sha256"]
    records.sort()
    order = [side for _, side, _ in records]
    assert order == ["base", "head", "head", "base"] * 2 + ["base", "head"]
    if expected is None:
        return
    assert mode == "window" and set(expected) == {"base", "head"}
    assert re.search(r"device_type: (Discrete|Integrated)Gpu\b", base[0]["profile"]), "需要硬件显卡"
    batch = re.fullmatch(r"(session-first-window-[0-9a-f]{32})-1-base", records[0][2]["session"])
    assert batch, "缺少首遍实窗批号"
    previous_end = 0
    for i, (start, side, record) in enumerate(records):
        assert record["session"] == f"{batch[1]}-{i // 2 + 1}-{side}", "批号、轮次或程序侧不同"
        assert record["exe_sha256"] == expected[side], "程序摘要与对应侧不符"
        # 两次相邻的同侧启动看不出错序。用进程实际起点和整段耗时排除交叠。
        assert re.fullmatch(r"2gib-[1-9]\d*-[1-9]\d*", record["run"]), "进程号或时间无效"
        duration = re.search(r" through_traversal_ns=([1-9]\d*)$", record.get("startup", ""))
        assert duration and start >= previous_end, "进程乱序或遍历重叠"
        previous_end = start + int(duration[1])


def verify_series(root, mode, paired=False, *, startup=False, expected=None):
    if not __debug__:
        raise RuntimeError("验收必须启用 Python 断言")
    if expected is not None:
        assert paired and startup and mode == "window", "首遍离线验收必须复核五对实窗启动"
        # 两个模块也使用本文件的逐轮检查，等本模块初始化后再导入。
        from memory import check_inputs
        from streaming import check_trial

        source_ids = None
        seen = set()
    if paired:
        groups = {side: load_series(root / side, mode) for side in ("base", "head")}
        check_pairs([r for _, r in groups["base"]], [r for _, r in groups["head"]], mode, expected=expected)
    else:
        groups = {"head": load_series(root, mode)}
    reference, _, _ = verify(HERE / "rounds-release" / f"new-{mode}-r1.summary.json", None)
    samples = {}
    for side, group in groups.items():
        values = []
        for folder, receipt in group:
            if expected is None:
                metrics = check_round(folder, receipt, mode, reference)
            else:
                metrics, row = check_trial(mode, folder, receipt, {mode: reference})
                if source_ids is None:
                    source_ids = row["source_ids"]
                check_inputs(row, source_ids, seen)
            if paired and side == "head" and mode == "window":
                assert "writer_total_ms" in metrics, "候选缺少窗口检查点记录"
            if startup:
                assert "first_wait_ms" in metrics, "缺少从启动开始的实测时间"
            print(folder.name, json.dumps(metrics))
            values.append(metrics)
        samples[side] = values
        passed = sum(row["passed"] for row in values)
        median = statistics.median(row["p99_ms"] for row in values)
        print(f"{mode} {side} {passed}/5 p99 中位 {median:.4f} ms")
        if startup:
            for key in ("startup_ms", "first_readback_ms", "first_submit_ms", "first_wait_ms",
                        "later_wait_max_ms", "through_traversal_ms", "launch_wait_sum_ms",
                        "remaining_waits", "remaining_wait_max_ms"):
                print(side, key, statistics.median(row[key] for row in values))
    if expected is not None:
        assert len(seen) == 11 * 130 and len({key.split(":")[0] for key in seen}) == 1, "夹具跨卷或重复"
    if startup and paired and mode == "window":
        assert all(row["first_wait_ms"] == 0 for row in samples["head"]), "首区仍在等预取"
        for key in ("first_submit_ms", "first_readback_ms"):
            assert statistics.median(row[key] for row in samples["head"]) < statistics.median(
                row[key] for row in samples["base"]), key
    return all(row["passed"] for row in samples["head"])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--mode", choices=["window", "headless"], required=True)
    parser.add_argument("--paired", action="store_true", help="按时间复核 base 和 head 五对交替采样")
    parser.add_argument("--startup", action="store_true", help="要求从设备和场景创建前开始计时")
    args = parser.parse_args()
    raise SystemExit(0 if verify_series(args.root, args.mode, args.paired, startup=args.startup) else 1)
