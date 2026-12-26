"""核对 S5 GPU pass 时间戳和窗口 present 计量。"""

import argparse
import csv
import json
from pathlib import Path


def percentile(values, rank):
    values = sorted(values)
    return values[(len(values) * rank + 99) // 100 - 1]


def read_rows(path):
    with path.open(encoding="utf8", newline="") as stream:
        return list(csv.DictReader(stream, delimiter="\t"))


def verify(run, window):
    return verify_tables(read_rows(run / "gpu.tsv"),
                         read_rows(run / "present.tsv") if window else None)


def verify_tables(gpu, present, frames=None):
    if not __debug__:
        raise RuntimeError("验收必须启用 Python 断言")
    window = present is not None
    stride = 3 if window else 2
    assert len(gpu) == 3600 * stride
    spans = []
    sums = []
    scenes = set()
    for step in range(3600):
        # 时间戳按命令录制顺序落表。逐步检查通道和帧号，整张表的名字集合无法检出串帧。
        rows = gpu[step * stride:(step + 1) * stride]
        assert all(int(row["step"]) == step for row in rows), step
        scene = rows[0]["pass"]
        scenes.add(scene)
        if frames is not None:
            drawn = int(frames[step]["draws"])
            assert scene == ("xgc-instanced-pass" if drawn else "xgc-clear-scene-pass"), step
        assert rows[1]["pass"] == "xgc-tone-map-pass", step
        if window:
            assert rows[2]["pass"] == "xgc-s5-window-pass", step
        starts = [int(row["begin_ns"]) for row in rows]
        ends = [int(row["end_ns"]) for row in rows]
        durations = [end - start for start, end in zip(starts, ends)]
        assert min(starts) >= 0 and min(durations) >= 0 and sum(durations) > 0, step
        spans.append(max(ends) - min(starts))
        sums.append(sum(durations))
    assert scenes == {"xgc-clear-scene-pass", "xgc-instanced-pass"}
    result = {
        "steps": 3600,
        "passes_per_frame": 3 if window else 2,
        "gpu_pass_sum_p50_ms": percentile(sums, 50) / 1e6,
        "gpu_pass_sum_p95_ms": percentile(sums, 95) / 1e6,
        "gpu_pass_sum_p99_ms": percentile(sums, 99) / 1e6,
        "gpu_span_p99_ms": percentile(spans, 99) / 1e6,
        "gpu_pass_budget_ms": 11.0,
    }
    assert result["gpu_pass_sum_p99_ms"] <= result["gpu_pass_budget_ms"]
    if window:
        assert len(present) == 3600
        last = 0
        for step, row in enumerate(present):
            assert int(row["step"]) == step, step
            start, end = int(row["start_ns"]), int(row["end_ns"])
            assert last <= start < end, step
            costs = [int(row[k]) for k in ("acquire_ns", "compose_submit_ns", "present_ns")]
            assert min(costs) >= 0 and sum(costs) <= end - start, step
            # 这个夹具的取帧在场景提交之后，回读在 present 之后，下一帧等回读结束。
            if frames is not None:
                submit = int(frames[step]["step_to_submit_ns"])
                readback = int(frames[step]["step_to_readback_ns"])
                assert submit + sum(costs) <= min(end - start, readback), step
                if step + 1 < len(present):
                    assert start + readback <= int(present[step + 1]["start_ns"]), step
            last = end
        gaps = [
            int(present[i]["end_ns"]) - int(present[i - 1]["end_ns"])
            for i in range(1, len(present))
        ]
        # 间隔以相邻两次 present 返回为界。前段包含上一帧回读与检查点，
        # 后段才包括本帧场景提交。两段都计入总间隔，平手取时间最早的一帧。
        worst = gaps.index(max(gaps)) + 1
        start = int(present[worst]["start_ns"])
        before = start - int(present[worst - 1]["end_ns"])
        frame = int(present[worst]["end_ns"]) - start
        result.update(
            present_frames=len(present),
            present_gap_max_ms=gaps[worst - 1] / 1e6,
            present_gap_max_step=worst,
            gap_before_start_ms=before / 1e6,
            gap_start_to_end_ms=frame / 1e6,
            present_p99_ms=percentile(
                [int(row["present_ns"]) for row in present], 99
            )
            / 1e6,
            present_gap_p99_ms=percentile(gaps, 99) / 1e6,
            start_to_present_p99_ms=percentile(
                [
                    int(row["end_ns"]) - int(row["start_ns"])
                    for row in present
                ],
                99,
            )
            / 1e6,
        )
    return result


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("run", type=Path)
    parser.add_argument("--window", action="store_true")
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    result = verify(args.run, args.window)
    text = json.dumps(result, ensure_ascii=False, indent=2) + "\n"
    if args.output:
        args.output.write_text(text, encoding="utf8", newline="\n")
    print(text, end="")


if __name__ == "__main__":
    main()
