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
    gpu = read_rows(run / "gpu.tsv")
    assert len(gpu) == 3600 * (3 if window else 2)
    assert len({int(row["step"]) for row in gpu}) == 3600
    expected = {"xgc-clear-scene-pass", "xgc-instanced-pass", "xgc-tone-map-pass"}
    if window:
        expected.add("xgc-s5-window-pass")
    assert {row["pass"] for row in gpu} == expected
    spans = []
    sums = []
    for step in range(3600):
        rows = [row for row in gpu if int(row["step"]) == step]
        assert len(rows) == (3 if window else 2)
        durations = [
            int(row["end_ns"]) - int(row["begin_ns"])
            for row in rows
        ]
        assert all(duration >= 0 for duration in durations)
        spans.append(int(rows[-1]["end_ns"]) - int(rows[0]["begin_ns"]))
        sums.append(sum(durations))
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
        present = read_rows(run / "present.tsv")
        assert len(present) == 3600
        gaps = [
            int(present[i]["end_ns"]) - int(present[i - 1]["end_ns"])
            for i in range(1, len(present))
        ]
        result.update(
            present_frames=len(present),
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
