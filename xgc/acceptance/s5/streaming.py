"""S5 中档联合验收。连续五对实窗与离屏计时，另起五个实窗进程观测内存。"""

import argparse
import json
from pathlib import Path
import re
import uuid

import capture_first
import memory
from first import (HERE, check_distinct, check_log, check_round, load_series, read_payload)
from verify import verify


def order():
    for i in range(1, 6):
        # 两种计时交错运行，避免一整组总是处在相同的磁盘和设备状态。
        modes = ("window", "headless")
        for mode in modes if i % 2 else reversed(modes):
            yield mode, i


def session(batch, mode, i):
    if mode == "memory":
        return f"session-memory-{batch}-{i}"
    return f"session-first-{mode}-{batch}-{i}-head"


def capture(exe, output, *, batch=None):
    if not __debug__:
        raise RuntimeError("验收必须启用 Python 断言")
    exe = exe.resolve(strict=True)
    binary = capture_first.digest(exe)
    batch = batch or uuid.uuid4().hex
    output.mkdir()
    for mode in ("window", "headless"):
        (output / mode).mkdir()
    trials = []
    for mode, i in order():
        name = session(batch, mode, i)
        print(name, flush=True)
        work, log = capture_first.capture(exe, mode == "window", name, binary)
        trials.append((work, log, output / mode, binary))
    # 完成十次计时后才读回副本做指纹。预算统一在末尾判定，进程错误仍立即中止。
    capture_first.archive(trials)
    memory.capture(exe, output / "memory", load_series(output / "window", "window"), batch=batch)


def sequence(groups):
    windows = [r for k in ("window", "memory") for _, r in groups[k]]
    all_runs = windows + [r for _, r in groups["headless"]]
    check_distinct(windows, "window")
    check_distinct(all_runs, "headless")
    assert len({r["exe_sha256"] for r in all_runs}) == 1, "各组须使用同一份程序"
    assert re.search(r"device_type: (Discrete|Integrated)Gpu\b", windows[0]["profile"]), "需要硬件显卡"
    batch = re.fullmatch(r"session-first-window-([a-f0-9]{32})-1-head", windows[0]["session"])
    assert batch, "缺少联合采集批号"
    previous_end = 0
    for mode, i in [*order(), *(("memory", j) for j in range(1, 6))]:
        path, record = groups[mode][i - 1]
        assert record["session"] == session(batch[1], mode, i), "批号、模式或轮次不同"
        _, pid, ns = record["run"].split("-")
        assert int(pid) > 0 and int(ns) > previous_end, "进程乱序或遍历重叠"
        # 启动计时在进程生成运行目录后才开始。下一个进程至少要等到整段遍历结束。
        duration = re.search(r"through_traversal_ns=(\d+)$", record["startup"])
        assert duration
        previous_end = int(ns) + int(duration[1])
        yield mode, path, record


def check_trial(group, path, record, reference):
    """完整批次和故障现场中的已完成进程共用逐帧、日志和显存复核。"""
    polled = group == "memory"
    mode = "window" if polled else group
    metrics = check_round(path, record, mode, reference[mode], polled=polled)
    assert "wait_totals_ns" in metrics and "first_readback_ms" in metrics, "缺少首帧或预取分段"
    key = "memory" if polled else "trace"
    assert (path / "trace.json.gz").exists() != polled
    assert ("trace_sha256" in record) != polled
    row = json.loads(read_payload(path / f"{key}.json.gz", record[key + "_sha256"]))
    if polled:
        metrics = dict(metrics, combined_peak_bytes=memory.check_memory(row, record, metrics))
    else:
        assert set(row) == {"inputs", "source_ids", "benchmark_log"}
        check_log(row["benchmark_log"], record, metrics)
    return metrics, row


def report(root):
    if not __debug__:
        raise RuntimeError("验收必须启用 Python 断言")
    groups = {mode: load_series(root / mode, "headless" if mode == "headless" else "window")
              for mode in ("window", "headless", "memory")}
    runs = list(sequence(groups))
    reference = {mode: verify(HERE / "rounds-release" / f"new-{mode}-r1.summary.json", None)[0]
                 for mode in ("window", "headless")}
    seen = set()
    source_ids = None
    masks = []
    failures = []
    for group, path, record in runs:
        metrics, row = check_trial(group, path, record, reference)
        if source_ids is None:
            source_ids = row["source_ids"]
        memory.check_inputs(row, source_ids, seen)
        if group == "memory":
            masks.append(row["affinity"])
            print(path.name, "工作集与显存峰值之和", metrics["combined_peak_bytes"], "B")
        else:
            print(path.name, json.dumps(metrics, ensure_ascii=False))
            if not metrics["passed"]:
                failures.append(path.name)
    memory.check_affinity(masks)
    assert len(seen) == 16 * 130 and len({key.split(":")[0] for key in seen}) == 1, "夹具跨卷或重复"
    first = runs[0][2]
    return dict(failures=failures, batch=first["session"].split("-")[3],
                adapter=re.search(r"adapter=(AdapterInfo \{ .+ \}) fixture_disk_bytes=", first["profile"])[1],
                observed_ns=[int(record["run"].split("-")[-1]) for _, _, record in runs],
                binaries={"streaming": first["exe_sha256"]})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="联合验收目录")
    parser.add_argument("--capture", type=Path, metavar="EXE", help="在新目录采集 Release streaming 测试")
    args = parser.parse_args()
    if args.capture:
        capture(args.capture, args.directory)
    failures = report(args.directory)["failures"]
    if failures:
        raise SystemExit("S5 未通过预算 " + ", ".join(failures))
    print("S5 两种计时及独立内存采集均通过，15 个进程，54,000 步")


if __name__ == "__main__":
    main()
