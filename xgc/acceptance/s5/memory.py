"""用同一份 S5 程序另起五个实窗进程观测工作集和 WDDM 专用内存。"""

import argparse
import json
from pathlib import Path
import re
import runpy
import subprocess
import uuid

from capture_first import ASSETS, HERE, ROOT, archive_round, digest, environment, fixture_digest
from first import FIXTURE, check_distinct, check_round, load_series, read_payload
from verify import verify

COMBINED_PEAK = runpy.run_path(str(HERE.parent / "wddm.py"))["combined_peak"]
BUDGET = 2_000_000_000
SHARED = "verified shared fixture"


def capture(exe, output, timed):
    exe = exe.resolve(strict=True)
    fingerprint = digest(exe)
    assert fingerprint == timed[0][1]["exe_sha256"], "计时与内存采样须使用同一份程序"
    output.mkdir()
    prefix = f"session-memory-{uuid.uuid4().hex}"
    # 只测内存。五轮读取同一份已核对的源，保留每轮独立进程和原始帧表。
    env = environment(True)
    assert fixture_digest(ROOT / ASSETS, set()) == FIXTURE
    for i in range(1, 6):
        session = f"{prefix}-{i}"
        print(session, flush=True)
        work = ROOT / session
        work.mkdir()
        assert digest(exe) == fingerprint
        with (work / "memory.json").open("xb") as out:
            subprocess.run(["pwsh", "-NoProfile", "-File", HERE.parent / "measure-memory.ps1",
                            "-Executable", exe, "-Streaming"], env=env, stdout=out, check=True)
        assert digest(exe) == fingerprint
        assert fixture_digest(ROOT / ASSETS, set()) == FIXTURE
        row = json.loads((work / "memory.json").read_bytes())
        log = "\n".join(row["benchmark_log"])
        run = Path(re.search(r"S5 run_dir=(.+)", log)[1])
        assert run.parent.samefile(ROOT)
        dest = output / session
        archive_round(run, log, dest, fingerprint, FIXTURE, SHARED, memory=row)
        print(row["peak_working_set_bytes"], row["peak_sampled_bytes"], row["polls"], flush=True)


def check_samples(row, wall):
    """用每次轮询的时间恢复计数。零值也要保留，不能把两段零散记录拼成完整遍历。"""
    times = row["poll_ms"]
    assert len(times) == row["polls"] and all(type(t) is int for t in times)
    assert 0 <= times[0] and times[-1] <= row["duration_ms"]
    gaps = [end - start for start, end in zip(times, times[1:])]
    assert min(gaps) > 0 and max(times[0], max(gaps)) == row["max_poll_gap_ms"]
    values = {point["elapsed_ms"]: point["dedicated_bytes"] for point in row["changes"]}
    assert times[0] in values and values.keys() <= set(times)
    since = None
    active = longest = 0
    for ms in times:
        if ms in values:
            if values[ms] == 0:
                since = None
            elif since is None:
                since = ms
        if since is not None:
            active += 1
            longest = max(longest, ms - since)
    assert active == row["nonzero_polls"] and longest >= wall


def check_memory(row, record, metrics):
    log = row["benchmark_log"]
    run = record["run"]
    assert run.split("-")[1] == str(row["pid"])
    for line in (f"test streaming ... S5 run_dir={run}", record["surface"], record["profile"],
                 record["final"] + f" frames_tsv={run}\\frames.tsv"):
        assert log.count(line) == 1, line
    assert sum(line.startswith("test result: ok. 1 passed; 0 failed; 0 ignored;") for line in log) == 1
    gpu, = [line for line in log if line.startswith("S5 gpu_pass_sum samples=3600 ")]
    for field in ("p50_ms", "p95_ms", "p99_ms", "max_ms"):
        reported = float(re.search(rf"\b{field}=(\d+\.\d{{3}})\b", gpu)[1])
        assert abs(metrics["gpu_pass_sum_" + field] - reported) <= 0.00051, field
    inner = int(re.search(r"\bpeak_process_ram_bytes=Some\((\d+)\)", record["final"])[1])
    total = COMBINED_PEAK(row, inner, BUDGET, run)
    wall = float(re.search(r"\btraversal_wall_ms=([\d.]+)", record["final"])[1])
    check_samples(row, wall)
    if total > BUDGET:
        raise ValueError(f"{run} 工作集与专用显存的峰值之和 {total} 超出 {BUDGET} B")
    return total


def review(timed, folder):
    if not __debug__:
        raise RuntimeError("验收必须启用 Python 断言")
    measured = load_series(folder, "window")
    records = [r for _, r in timed + measured]
    check_distinct(records, "window")
    assert len({r["exe_sha256"] for r in records}) == 1, "两组必须使用同一份程序"
    reference, _, _ = verify(HERE / "rounds-release/new-window-r1.summary.json", None)
    for path, record in timed:
        assert "memory_sha256" not in record and not (path / "memory.json.gz").exists()
        metrics = check_round(path, record, "window", reference)
        assert metrics["passed"], f"{path.name} 未通过提交预算"
    totals = []
    for path, record in measured:
        # 轮询进程只取内存，不用它的提交耗时替换独立计时。帧、画面和通道仍需逐项复核。
        metrics = check_round(path, record, "window", reference, copy=SHARED)
        row = json.loads(read_payload(path / "memory.json.gz", record["memory_sha256"]))
        total = check_memory(row, record, metrics)
        print(record["run"], f'工作集 {row["peak_working_set_bytes"]} B，'
              f'专用显存 {row["peak_sampled_bytes"]} B，合计 {total} B，'
              f'采样 {row["polls"]} 次，最长间隔 {row["max_poll_gap_ms"]} ms')
        totals.append(total)
    print(f"S5 五轮峰值之和最高 {max(totals)} B，预算 {BUDGET} B")
    return totals


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("timed", type=Path, help="无轮询的五轮实窗首遍目录")
    parser.add_argument("folder", type=Path, help="五轮内存复跑目录")
    parser.add_argument("--capture", type=Path, metavar="EXE", help="用计时程序采样到新目录")
    args = parser.parse_args()
    if not __debug__:
        parser.error("验收必须启用 Python 断言")
    timings = load_series(args.timed, "window")
    if args.capture:
        capture(args.capture, args.folder, timings)
    review(timings, args.folder)
