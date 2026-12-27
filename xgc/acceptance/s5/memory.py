"""用同一份 S5 程序另起五个实窗进程观测工作集和 WDDM 专用内存。"""

import argparse
import json
from pathlib import Path
import re
import runpy
import subprocess
import uuid

from capture_first import (ASSETS, HERE, ROOT, archive_round, checked_image, digest, fingerprint, manifest,
                           prepare, preserve_failed_read)
from first import FIXTURE, check_distinct, check_log, check_round, load_series, read_payload
from verify import verify

WDDM = runpy.run_path(str(HERE.parent / "wddm.py"))
BUDGET = 2_000_000_000


def capture(exe, output, timed, *, batch=None):
    exe = exe.resolve(strict=True)
    exe_sha = digest(exe)
    if exe_sha != timed[0][1]["exe_sha256"]:
        raise ValueError("计时与内存采样须使用同一份程序")
    output.mkdir()
    prefix = f"session-memory-{batch or uuid.uuid4().hex}"
    identities = set()
    source = manifest(ROOT / ASSETS)
    assert fingerprint(source, identities) == FIXTURE
    for i in range(1, 6):
        session = f"{prefix}-{i}"
        print(session, flush=True)
        work, env = prepare(True, session)
        try:
            with checked_image(exe, exe_sha, work / "image-check.json"), \
                    (work / "memory.json").open("xb") as out, (work / "measure.log").open("xb") as err:
                result = subprocess.run(["pwsh", "-NoProfile", "-File", HERE.parent / "measure-memory.ps1",
                                         "-Executable", exe, "-Streaming"], env=env, stdout=out, stderr=err)
                result.check_returncode()
        except subprocess.CalledProcessError as failure:
            try:
                log = (work / "measure.log").read_text(encoding="utf8", errors="replace")
                preserve_failed_read(work, log, inventory=True)
                files = json.loads((work / "inputs.json").read_bytes())
                changed = [a[0] for a, b in zip(files, source) if a[:3] != b[:3]]
                if changed:
                    failure.add_note(f"{work} 副本与源文件不符 {changed}")
            except (OSError, ValueError, AssertionError) as error:
                failure.add_note(f"未完成读取取证 {error}")
            raise
        files = manifest(work / ASSETS)
        (work / "inputs.json").write_text(json.dumps(files, indent=2), encoding="utf8")
        different = [a[0] for a, b in zip(files, source) if a[:3] != b[:3]]
        if different:
            raise ValueError(f"{work} 副本与源文件不符 {different}")
        assert fingerprint(files, identities) == FIXTURE
        row = json.loads((work / "memory.json").read_bytes())
        row["inputs"] = files
        row["source_ids"] = [r[3] for r in source]
        log = "\n".join(row["benchmark_log"])
        run = Path(re.search(r"S5 run_dir=(.+)", log)[1])
        assert run.parent.samefile(work)
        # 最后一轮归档意味着目录可供 CI 独立复算，不能把源校验拖到目录完整之后。
        if i == 5:
            assert manifest(ROOT / ASSETS) == source, "采样期间源夹具发生变化"
        archive_round(run, log, output / session, exe_sha, FIXTURE, trace=row, polled=True)
        print(row["peak_working_set_bytes"], row["peak_sampled_bytes"], row["polls"], flush=True)


def check_memory(row, record, metrics):
    run = record["run"]
    assert run.split("-")[1] == str(row["pid"])
    check_log(row["benchmark_log"], record, metrics)
    inner = int(re.search(r"\bpeak_process_ram_bytes=Some\((\d+)\)", record["final"])[1])
    total = WDDM["combined_peak"](row, inner, BUDGET, run)
    wall = float(re.search(r"\btraversal_wall_ms=([\d.]+)", record["final"])[1])
    WDDM["check_samples"](row, wall)
    if total > BUDGET:
        raise ValueError(f"{run} 工作集与专用显存的峰值之和 {total} 超出 {BUDGET} B")
    return total


def check_affinity(masks):
    assert len(masks) == 5 and all(type(m) is int and m > 0 for m in masks)
    assert len(set(masks)) == 1, "五轮采集的处理器掩码不一致"


def check_batch(records):
    # 上次两批各有一部分成功，事后不能将它们拼成「连续五轮」。
    prefix = records[0]["session"].rsplit("-", 1)[0]
    assert re.fullmatch(r"session-memory-[0-9a-f]{32}", prefix)
    assert [r["session"] for r in records] == [f"{prefix}-{i}" for i in range(1, 6)]
    starts = [int(r["run"].split("-")[-1]) for r in records]
    assert all(a < b for a, b in zip(starts, starts[1:]))


def check_inputs(row, source_ids, seen):
    files = row["inputs"]
    assert row["source_ids"] == source_ids
    if not seen:
        # 所有副本按文件名同序对齐，源与五份副本的文件身份必须两两独立。
        assert len(source_ids) == len(files)
        source = [[*f[:3], key] for f, key in zip(files, source_ids)]
        assert fingerprint(source, seen) == FIXTURE
    assert fingerprint(files, seen) == FIXTURE


def review(timed, folder, control=None):
    if not __debug__:
        raise RuntimeError("验收必须启用 Python 断言")
    groups = [load_series(folder, "window")]
    if control is not None:
        groups.append(load_series(control, "window"))
    records = [r for group in [timed, *groups] for _, r in group]
    check_distinct(records, "window")
    assert len({r["exe_sha256"] for r in records}) == 1, "各组必须使用同一份程序"
    reference, _, _ = verify(HERE / "rounds-release/new-window-r1.summary.json", None)
    for path, record in timed:
        metrics = check_round(path, record, "window", reference)
        assert metrics["passed"], f"{path.name} 未通过提交预算"
    source_ids = None
    identities = set()
    peaks = {}
    for measured in groups:
        check_batch([r for _, r in measured])
        totals = []
        masks = []
        for path, record in measured:
            # 轮询进程只取内存，不用它的提交耗时替换独立计时。帧、画面和通道仍需逐项复核。
            metrics = check_round(path, record, "window", reference, polled=True)
            row = json.loads(read_payload(path / "memory.json.gz", record["memory_sha256"]))
            if source_ids is None:
                source_ids = row["source_ids"]
            masks.append(row["affinity"])
            check_inputs(row, source_ids, identities)
            total = check_memory(row, record, metrics)
            print(record["run"], f'工作集 {row["peak_working_set_bytes"]} B，'
                  f'专用显存 {row["peak_sampled_bytes"]} B，合计 {total} B，'
                  f'采样 {row["polls"]} 次，最长间隔 {row["max_poll_gap_ms"]} ms')
            totals.append(total)
        check_affinity(masks)
        mask = masks[0]
        assert mask not in peaks, "对照组必须使用不同的处理器掩码"
        peaks[mask] = max(totals)
        print(f"S5 五轮掩码 {mask:#x}，峰值之和最高 {peaks[mask]} B，预算 {BUDGET} B")
    return peaks


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("timed", type=Path, help="无轮询的五轮实窗首遍目录")
    parser.add_argument("folder", type=Path, help="五轮内存复跑目录")
    parser.add_argument("--control", type=Path, help="同一源夹具、另一组处理器掩码的五轮对照")
    parser.add_argument("--capture", type=Path, metavar="EXE", help="用计时程序采样到新目录")
    args = parser.parse_args()
    if not __debug__:
        parser.error("验收必须启用 Python 断言")
    timings = load_series(args.timed, "window")
    if args.capture:
        capture(args.capture, args.folder, timings)
    review(timings, args.folder, args.control)
