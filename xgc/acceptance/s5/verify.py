"""用原始 S5 帧表复核随仓库提交的摘要与逐帧语义。"""

import argparse
import csv
import gzip
import hashlib
import io
import json
from pathlib import Path
import re


def analyze(raw, final, peak, *, bounded=True):
    if not __debug__:
        raise RuntimeError("验收必须启用 Python 断言")
    assert peak > 0
    rows = list(csv.DictReader(io.StringIO(raw.decode("utf-8")), delimiter="\t"))
    assert len(rows) == 3600

    draw_calls = allocation_calls = allocation_bytes = 0
    seen = set()
    colors = {}
    previous = None
    semantic = []
    for step, row in enumerate(rows):
        assert int(row["step"]) == step
        zone = int(row["zone"]) if row["zone"] else None
        if zone is None:
            phase = "outside"
        elif zone not in seen:
            assert zone == len(seen)
            seen.add(zone)
            phase = "first_use"
        elif zone == previous:
            phase = "resident"
        else:
            phase = "revisit"
        previous = zone
        assert row["phase"] == phase
        assert int(row["cached_models"]) == len(seen)
        assert int(row["draws"]) == int(row["draw_calls"]) == int(zone is not None)
        assert int(row["logical_passes"]) > 0
        draw_calls += int(row["draw_calls"])
        calls, size = int(row["allocation_calls"]), int(row["allocation_bytes"])
        assert calls >= 0 and size >= 0
        allocation_calls += calls
        allocation_bytes += size
        render = int(row["render_to_submit_ns"])
        submit = int(row["step_to_submit_ns"])
        wait = int(row["submit_to_readback_ns"])
        assert 0 <= render <= submit and submit > 0 and 0 <= wait
        assert int(row["step_to_readback_ns"]) == submit + wait
        if zone is not None and float(row["camera_x"]) == zone * 16:
            pixel = row["probe_rgba8"]
            assert pixel != "000000ff" and colors.setdefault(zone, pixel) == pixel
        semantic.append((zone, phase, row["draws"], row["camera_x"], row["probe_rgba8"]))

    assert len(seen) == len(colors) == len(set(colors.values())) == 128
    assert previous == 0
    assert draw_calls == 2830
    state_hash = re.search(r"\bfinal_hash=([a-f0-9]{16})\b", final)[1]
    assert state_hash == "10a0d1abf5619588"
    assert re.search(r"\bfinal_rgba8_hash=b4f069535f7d1645\b", final)

    durations = sorted(int(row["step_to_submit_ns"]) for row in rows)
    p50, p95, p99 = (durations[(len(rows) * rank + 99) // 100 - 1] / 1_000_000
                     for rank in (50, 95, 99))
    slow = sum(ns > 4_000_000 for ns in durations)
    if bounded:
        for key in ("max_resident_models", "max_gpu_meshes"):
            match = re.search(rf"\b{key}=(\d+)", final)
            assert match is not None and 0 < int(match.group(1)) <= 32
    worst = max(rows, key=lambda row: int(row["step_to_submit_ns"]))
    metrics = dict(p50_ms=p50, p95_ms=p95, p99_ms=p99, max_ms=durations[-1] / 1e6,
                   above_4ms=slow, draw_calls=draw_calls, state_hash=state_hash,
                   allocation_calls=allocation_calls, allocation_bytes=allocation_bytes,
                   worst_step=int(worst["step"]), worst_phase=worst["phase"],
                   first_use_above_4ms=sum(row["phase"] == "first_use" and
                                           int(row["step_to_submit_ns"]) > 4_000_000
                                           for row in rows),
                   peak_bytes=peak, passed=p99 <= 4 and slow <= 36 and peak < 2_000_000_000)
    return semantic, rows, metrics


def verify(summary_path, results):
    summary = json.loads(summary_path.read_text(encoding="utf-8"))
    label = summary["label"]
    if results is None:
        raw = gzip.decompress(summary_path.with_name(f"{label}.frames.tsv.gz").read_bytes())
    else:
        path, = (results / label).rglob("frames.tsv")
        raw = path.read_bytes()
    assert hashlib.sha256(raw).hexdigest() == summary["sha256"]["frames"]
    assert summary["exit_code"] == 0
    assert summary["profile"] == "2gib" and summary["analysis_error"] is None
    peak = max(summary["observed_peak_working_set_bytes"], summary["test_printed_peak_working_set_bytes"])
    semantic, _, metrics = analyze(raw, summary["final_line"], peak,
                                   bounded=not label.startswith("old-"))
    p99, slow = metrics["p99_ms"], metrics["above_4ms"]
    assert abs(p99 - summary["analysis"]["step_to_submit"]["p99_ms"]) < 0.0001
    assert slow == summary["analysis"]["frames_above_4ms"]
    assert metrics["allocation_calls"] == summary["analysis"]["allocation_calls"]
    assert metrics["allocation_bytes"] == summary["analysis"]["allocation_bytes"]
    within_budget = metrics["passed"]
    print(f"{label}: raw_sha256={summary['sha256']['frames']} p99={p99:.4f} ms "
          f"above4ms={slow} peak={peak} B; 3600 steps / 2830 draws / 128 colors; "
          f"budget={'PASS' if within_budget else 'FAIL'}")
    return semantic, within_budget, summary["sha256"]["exe"]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("results", type=Path, nargs="?", help="可选的本机原始帧表目录")
    parser.add_argument("--summaries", type=Path, default=Path(__file__).resolve().parent / "rounds")
    args = parser.parse_args()
    summaries = sorted(args.summaries.glob("*.summary.json"))
    reference = None
    new_exes = set()
    old_exes = set()
    new_rounds = 0
    new_passed = 0
    for summary in summaries:
        semantic, within_budget, exe_hash = verify(summary, args.results)
        if reference is None:
            reference = semantic
        assert semantic == reference, summary.name
        if summary.name.startswith("old-"):
            old_exes.add(exe_hash)
        else:
            new_exes.add(exe_hash)
            new_rounds += 1
            new_passed += within_budget
    assert new_rounds >= 5 and len(new_exes) == len(old_exes) == 1
    print(f"PASS: {len(summaries)}/{len(summaries)} frame summaries, probes and replay hashes")
    print(f"{new_passed}/{new_rounds} new rounds within latency and memory budgets")
    raise SystemExit(0 if new_passed == new_rounds else 1)
