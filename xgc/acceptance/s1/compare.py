"""在独占 GPU 上顺序运行两份 static_city Release 测试，或复核既有对照收据。"""

import argparse
import hashlib
import json
import math
import os
import subprocess
import tempfile
from datetime import date
from pathlib import Path


def protocol():
    for i in range(1, 6):
        for side in (("before", "after") if i % 2 else ("after", "before")):
            yield f"{side}{i}", 200_000, 100, 20, True
    for code, size, gpu in (("50g", 50_000, True), ("50c", 50_000, False), ("200c", 200_000, False)):
        for side in ("before", "after"):
            yield side + code, size, 3, 5 if gpu else 7, gpu


def capture(before, after, commit, folder):
    runs, frames = {}, {}
    for name, count, warmup, samples, gpu in protocol():
        image = folder / f"{name}.raw"
        env = dict(os.environ, XGC_S1_INSTANCES=str(count), XGC_S1_WARMUP=str(warmup),
                   XGC_S1_SAMPLES=str(samples), XGC_S1_RGBA8_OUT=str(image))
        # 测试以变量是否存在为开关，设置为 0 也会启用时间戳。
        env.pop("XGC_S1_GPU_TIMESTAMPS", None)
        if gpu:
            env["XGC_S1_GPU_TIMESTAMPS"] = "1"
        program = before if name.startswith("before") else after
        output = subprocess.check_output(
            [program.resolve(), "static_city", "--exact", "--ignored", "--nocapture", "--test-threads=1"],
            env=env, encoding="utf8")
        line, = [s for s in output.splitlines() if s.startswith("S1_RESULT ")]
        runs[name] = json.loads(line.removeprefix("S1_RESULT "))
        rgba = image.read_bytes()
        if len(rgba) != 1920 * 1080 * 4 or rgba != frames.setdefault(count, rgba):
            raise ValueError(f"{name} 的 RGBA8 与基准不一致")
    comparison = {str(n): {"bytes": len(data), "byteIdentical": True,
                           "sha256": hashlib.sha256(data).hexdigest()} for n, data in frames.items()}
    return {"date": date.today().isoformat(), "beforeCommit": commit, "profile": "Release",
            "runOrder": list(runs), "comparison": comparison, "runs": runs}


def verify(report):
    runs = report["runs"]
    if report["runOrder"] != [p[0] for p in protocol()] or len(runs) != len(report["runOrder"]):
        raise ValueError("采样顺序或轮次不完整")
    for name, count, warmup, samples, gpu in protocol():
        def check(condition, label):
            if not condition:
                raise ValueError(f"{name} 未通过 {label}")

        def series(record, label):
            values = record["samples"]
            check(len(values) == samples and all(math.isfinite(x) and x > 0 for x in values), label)
            p99 = sorted(values)[(samples * 99 + 99) // 100 - 1]
            check(p99 == record["p99"], f"{label} p99")
            return values

        run = runs[name]
        reference = runs["before1" if count == 200_000 else "before50g"]
        check(run["adapter"] == runs["before1"]["adapter"], "设备一致性")
        check(run["warmup"] == warmup and run["samples"] == samples, "预热与采样")
        check(all(run[k] == reference[k] for k in ("workload", "draw_calls", "evidence")), "场景对照")
        work = run["workload"]
        check(work["instances"] == count and work["resolution"] == [1920, 1080] and
              work["msaa"] == 4 and work["csm_cascades"] == 4 and work["csm_resolution"] == 2048
              and work["material_counts"] == [count // 8] * 8, "场景规格")
        check(run["draw_calls"]["directional_shadow"] == 4 and run["draw_calls"]["main_geometry"] == 1,
              "几何与阴影提交")
        check(work["authored_directional"] == 1 and work["authored_points"] == 8
              and run["evidence"]["points_changed_pixels"] > 0
              and run["evidence"]["shadow_changed_pixels"] > 0, "光照对照")
        pixels = report["comparison"][str(count)]
        check(pixels["bytes"] == 1920 * 1080 * 4 and pixels["byteIdentical"], "逐字节对照")
        candidate = name.startswith("after")
        if candidate:
            submitted = run["submitted_instances"]
            check(0 < submitted["main"] <= count and 0 < submitted["directional_total"] < count * 4
                  and (count != 200_000 or submitted["main"] < count), "实例裁剪")
        if not gpu:
            check(run["gpu"] is None, "独立 CPU 采样")
            series(run["ms"]["cpu_renderer_entry_through_submit"], "CPU")
            if candidate:
                check(run["ms"]["cpu_renderer_entry_through_submit"]["p99"] <= 6.7, "CPU 6.7 ms")
            continue
        timing = run["gpu"]
        passes = timing["pass_ms"]
        expected = {"instanced", "msaa_resolve", "tone_map"} | {f"directional_cascade_{i}" for i in range(4)}
        check(timing["passes_per_frame"] == 7 and set(passes) == expected, "七个 GPU 通道")
        rows = [series(record, key) for key, record in passes.items()]
        totals = series(timing["pass_sum_ms"], "总和")
        spans = series(timing["first_begin_to_last_end_ms"], "首尾跨度")
        for parts, total, span in zip(zip(*rows), totals, spans):
            check(math.isclose(sum(parts), total, abs_tol=1e-6) and span + 1e-6 >= total, "逐帧计时")
        if candidate:
            check(max(timing[k]["p99"] for k in ("pass_sum_ms", "first_begin_to_last_end_ms")) <= 11,
                  "GPU 11 ms")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("report", type=Path)
    parser.add_argument("--capture", nargs=3, metavar=("BEFORE_EXE", "AFTER_EXE", "BEFORE_COMMIT"))
    args = parser.parse_args()
    if args.capture:
        if args.report.exists():
            parser.error("请指定新的收据路径，避免覆盖原始采样")
        baseline, candidate, revision = args.capture
        with tempfile.TemporaryDirectory() as tmp:
            result = capture(Path(baseline), Path(candidate), revision, Path(tmp))
        # 保留未达标的计时样本，便于复查。
        with args.report.open("x", encoding="utf8", newline="\n") as receipt:
            receipt.write(json.dumps(result, indent=2) + "\n")
    verify(json.loads(args.report.read_text(encoding="utf8")))
    print("S1 两档离屏对照通过")
